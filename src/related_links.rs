//! Source-local link index. Built once per selected source generation, never on hover.
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::{collections::HashSet, ops::Range};

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub url: String,
    pub label: String,
    pub context: String,
    pub highlight: Range<usize>,
}

pub(crate) fn canonical(value: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(&crate::capture::normalized_url(value).ok()?).ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}

pub(crate) fn extract(source: &str, base: Option<&str>) -> Vec<Link> {
    let base = base.and_then(|url| reqwest::Url::parse(url).ok());
    let own = base.as_ref().and_then(|url| canonical(url.as_str()));
    let mut plain = String::new();
    let mut found = Vec::new();
    let mut active = None;
    let mut images = 0;
    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images -= 1,
            Event::Start(Tag::Link { dest_url, .. }) if images == 0 => {
                let raw = dest_url.as_ref();
                if raw.starts_with('#') {
                    continue;
                }
                let resolved = reqwest::Url::parse(raw)
                    .ok()
                    .or_else(|| base.as_ref()?.join(raw).ok());
                active = resolved
                    .and_then(|url| canonical(url.as_str()))
                    .filter(|url| Some(url) != own.as_ref())
                    .map(|url| (url, plain.len()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((url, start)) = active.take() {
                    found.push((url, start..plain.len()));
                }
            }
            Event::Text(text) | Event::Code(text) if images == 0 => plain.push_str(&text),
            Event::SoftBreak | Event::HardBreak => plain.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => plain.push('\n'),
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter_map(|(url, range)| {
            if !seen.insert(url.clone()) {
                return None;
            }
            let label = plain[range.clone()].trim().to_owned();
            // Include neighboring prose, retaining exact UTF-8 byte offsets for the highlight.
            let start = plain[..range.start]
                .char_indices()
                .rev()
                .nth(180)
                .map_or(0, |(i, _)| i);
            let end = plain[range.end..]
                .char_indices()
                .nth(260)
                .map_or(plain.len(), |(i, _)| range.end + i);
            let context = plain[start..end].to_owned();
            Some(Link {
                label: if label.is_empty() { url.clone() } else { label },
                url,
                context,
                highlight: range.start - start..range.end - start,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_links_deduplicates_and_highlights_the_actual_utf8_context() {
        let links = extract(
            "Hello café **[世界](../other#part)**, more context. [again](../other) ![image](https://img.test/a.png) [local](#part) [unsafe](javascript:alert) [mail](mailto:a@b.com)\n\n<https://another.test/>",
            Some("https://example.com/article/page"),
        );
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].url, "https://example.com/other");
        assert_eq!(links[0].label, "世界");
        assert_eq!(&links[0].context[links[0].highlight.clone()], "世界");
        assert!(links[0].context.contains("Hello café"));
        assert_eq!(links[1].url, "https://another.test/");
    }
    #[test]
    fn supports_reference_links_and_ignores_current_page_and_image_links() {
        let links = extract(
            "[Read this][id] and [own](https://a.test/page#part). [![logo](image.png)](https://other.test/)\n\n[id]: /guide \"Guide\"",
            Some("https://a.test/page"),
        );
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].url, "https://a.test/guide");
        assert_eq!(links[1].label, "https://other.test/");
    }
}
