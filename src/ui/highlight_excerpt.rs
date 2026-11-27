//! Turn immutable source bytes into the same readable context used by links.
use pulldown_cmark::{Event, Parser, TagEnd};
use std::ops::Range;

pub(super) fn window(source: &str, selected: Range<usize>) -> Option<(String, Range<usize>)> {
    if selected.start >= selected.end || source.get(selected.clone()).is_none() {
        return None;
    }
    let start = source[..selected.start]
        .char_indices()
        .rev()
        .nth(180)
        .map_or(0, |(i, _)| i);
    let end = source[selected.end..]
        .char_indices()
        .nth(260)
        .map_or(source.len(), |(i, _)| selected.end + i);
    let selected = selected.start - start..selected.end - start;
    let slice = &source[start..end];
    let mut plain = String::new();
    let mut marked: Option<Range<usize>> = None;
    for (event, raw) in Parser::new(slice).into_offset_iter() {
        match event {
            Event::Text(value) | Event::Code(value) => {
                if raw.start < selected.end && selected.start < raw.end {
                    let local = slice.get(raw.clone()).and_then(|s| s.find(value.as_ref()));
                    let range = if let Some(local) = local {
                        let origin = raw.start + local;
                        let a = selected.start.saturating_sub(origin).min(value.len());
                        let b = selected.end.saturating_sub(origin).min(value.len());
                        (plain.len() + a)..(plain.len() + b)
                    } else {
                        plain.len()..plain.len() + value.len()
                    };
                    if range.start < range.end {
                        if let Some(mark) = &mut marked {
                            mark.end = range.end;
                        } else {
                            marked = Some(range);
                        }
                    }
                }
                plain.push_str(&value);
            }
            Event::SoftBreak | Event::HardBreak => plain.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => plain.push('\n'),
            _ => {}
        }
    }
    let marked = marked.filter(|r| plain.get(r.clone()).is_some_and(|s| !s.trim().is_empty()))?;
    Some((plain, marked))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlight_excerpt_preserves_unicode_and_strips_source_markup_from_the_passage() {
        let source = "A quiet beginning.\n\nKeep **café Ελληνικά** and the [original](https://example.test) beside `small code`.\n\nThe surrounding thought remains available.";
        let start = source.find("**café").unwrap();
        let end = source.find(" beside").unwrap();
        let (text, marked) = window(source, start..end).unwrap();
        assert_eq!(&text[marked], "café Ελληνικά and the original");
        assert!(text.contains("quiet beginning"));
        assert!(text.contains("small code"));
        assert!(!text.contains("https://"));
        let code = source.find("`small code`").unwrap();
        let (text, marked) = window(source, code..code + "`small code`".len()).unwrap();
        assert_eq!(&text[marked], "small code");
    }
}
