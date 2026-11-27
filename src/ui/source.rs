pub(super) fn title(document: &crate::client::Document) -> &str {
    if document.title.trim().is_empty() {
        "Untitled source"
    } else {
        &document.title
    }
}

pub(super) fn display_title<'a>(
    state: &'a crate::State,
    document: &'a crate::client::Document,
) -> &'a str {
    if document.title == "X bookmark"
        && !state.library.trash
        && let Some(preview) = state.reader.x_previews.get(document)
    {
        return &preview.post.title;
    }
    title(document)
}

pub(crate) fn http_host(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(url.host_str()?.trim_start_matches("www.").to_owned())
}

pub(super) fn metadata(
    document: &crate::client::Document,
    document_type: crate::document_type::DocumentType,
) -> String {
    let kind = document_type.label();
    let details = date_and_source(document);
    if details.is_empty() { kind.to_owned() } else { format!("{kind} · {details}") }
}

pub(super) fn date_and_source(document: &crate::client::Document) -> String {
    [display_date(document.created_at), document.source_url.as_deref().and_then(http_host)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Stable UTC date, matching the web library's account-independent date labels.
pub(super) fn display_date(timestamp_ms: i64) -> Option<String> {
    if timestamp_ms <= 0 {
        return None;
    }
    let days = timestamp_ms.div_euclid(86_400_000);
    // Gregorian civil date from days since Unix epoch (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + i64::from(month <= 2);
    let names = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    Some(format!("{} {day}, {year}", names[(month - 1) as usize]))
}

/// Prepare the source once when it changes, rather than allocating/parsing it in
/// every view. `rendered_cover` is supplied only after a separate hero is ready.
/// These display-only changes never alter the cached source Markdown.
#[derive(Clone, Debug)]
pub(crate) struct PreparedSource {
    pub text: String,
    segments: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
}
impl PreparedSource {
    pub(crate) fn hide_source_prefix(&mut self, until: usize) {
        let mut display_end = 0;
        for (display, source) in &mut self.segments {
            let count = until.saturating_sub(source.start).min(source.len());
            if count > 0 {
                display.start += count;
                source.start += count;
                display_end = display.start;
            }
        }
        self.text.drain(..display_end);
        self.segments.retain(|(_, source)| !source.is_empty());
        for (display, _) in &mut self.segments {
            display.start -= display_end;
            display.end -= display_end;
        }
    }

    /// Insert display-only markers at sorted byte offsets without mapping them to source text.
    pub(crate) fn insert_prefixes(&mut self, offsets: &[usize], prefix: &str) {
        if offsets.is_empty() {
            return;
        }
        let mut text = String::with_capacity(self.text.len() + offsets.len() * prefix.len());
        let mut segments = Vec::with_capacity(self.segments.len() + offsets.len());
        let mut offsets = offsets.iter().copied().peekable();
        for (display, source) in &self.segments {
            let mut start = display.start;
            let mut append = |start: usize, end: usize, text: &mut String| {
                if start < end {
                    let next = text.len();
                    text.push_str(&self.text[start..end]);
                    let raw = source.start + start - display.start;
                    segments.push((next..text.len(), raw..raw + end - start));
                }
            };
            while let Some(offset) = offsets.next_if(|at| *at < display.end) {
                append(start, offset, &mut text);
                text.push_str(prefix);
                start = offset;
            }
            append(start, display.end, &mut text);
        }
        debug_assert!(offsets.next().is_none());
        self.text = text;
        self.segments = segments;
    }

    pub fn source_range(&self, range: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        if range.start >= range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return None;
        }
        let mut result: Option<std::ops::Range<usize>> = None;
        for (display, source) in &self.segments {
            let start = range.start.max(display.start);
            let end = range.end.min(display.end);
            if start < end {
                let mapped =
                    (source.start + start - display.start)..(source.start + end - display.start);
                match &mut result {
                    Some(value) => value.end = mapped.end,
                    None => result = Some(mapped),
                }
            }
        }
        result
    }
    pub fn display_range(&self, range: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        if range.start >= range.end {
            return None;
        }
        let mut result: Option<std::ops::Range<usize>> = None;
        for (display, source) in &self.segments {
            let start = range.start.max(source.start);
            let end = range.end.min(source.end);
            if start < end {
                let mapped =
                    (display.start + start - source.start)..(display.start + end - source.start);
                match &mut result {
                    Some(value) => value.end = mapped.end,
                    None => result = Some(mapped),
                }
            }
        }
        result.filter(|r| self.text.is_char_boundary(r.start) && self.text.is_char_boundary(r.end))
    }
}
pub fn prepare_source(markdown: &str, title: &str, rendered_cover: Option<&str>) -> String {
    prepare_source_mapped(markdown, title, rendered_cover).text
}
/// Display cleanup only removes source spans. Preserve the exact byte mapping
/// so heading edits, image loading, and typography never move an annotation.
pub(crate) fn prepare_source_mapped(
    markdown: &str,
    title: &str,
    rendered_cover: Option<&str>,
) -> PreparedSource {
    let removed = rendered_cover
        .and_then(comparable_image_url)
        .and_then(|cover| cover_range(markdown, &cover));
    let ranges = match removed {
        Some(r) => vec![0..r.start, r.end..markdown.len()],
        None => vec![0..markdown.len()],
    };
    let without_cover: String = ranges.iter().map(|r| &markdown[r.clone()]).collect();
    let text = strip_duplicate_title(&without_cover, title);
    let mut skip = without_cover.len() - text.len();
    debug_assert!(without_cover.ends_with(&text));
    let mut display = 0;
    let mut segments = Vec::new();
    for mut source in ranges {
        let drop = skip.min(source.len());
        source.start += drop;
        skip -= drop;
        if !source.is_empty() {
            let end = display + source.len();
            segments.push((display..end, source));
            display = end;
        }
    }
    debug_assert_eq!(display, text.len());
    PreparedSource { text, segments }
}

fn strip_duplicate_title(markdown: &str, title: &str) -> String {
    let source = markdown.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return String::new();
    };
    let first_line = first.trim_end();
    let hashes = first_line.bytes().take_while(|c| *c == b'#').count();
    let heading = if (1..=6).contains(&hashes)
        && first_line
            .as_bytes()
            .get(hashes)
            .is_some_and(u8::is_ascii_whitespace)
    {
        Some((
            first_line[hashes..].trim().trim_end_matches('#').trim(),
            first.len(),
        ))
    } else if let Some(second) = lines.next() {
        let underline = second.trim();
        if !underline.is_empty()
            && (underline.bytes().all(|c| c == b'=') || underline.bytes().all(|c| c == b'-'))
        {
            Some((first_line, first.len() + second.len()))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((heading, length)) = heading
        && normalized_heading(heading) == normalized_heading(title)
    {
        source[length..].trim_start_matches(['\r', '\n']).to_owned()
    } else {
        markdown.to_owned()
    }
}

fn normalized_heading(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn comparable_image_url(raw: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(&raw.replace("&amp;", "&")).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if url.host_str() == Some("pbs.twimg.com") {
        let mut path = url.path().to_owned();
        if let Some((base, size)) = path.rsplit_once(':')
            && ["small", "medium", "large", "orig"].contains(&size)
        {
            path = base.to_owned();
        }
        if let Some((base, extension)) = path.rsplit_once('.')
            && ["jpg", "jpeg", "png", "webp"].contains(&extension.to_lowercase().as_str())
        {
            path = base.to_owned();
        }
        return Some(format!("pbs.twimg.com{path}"));
    }
    const TRANSFORM: &[&str] = &[
        "auto", "crop", "dpr", "fit", "fm", "format", "h", "height", "q", "quality", "resize", "w",
        "width",
    ];
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !TRANSFORM.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    pairs.sort();
    url.set_query(None);
    url.set_fragment(None);
    if !pairs.is_empty() {
        url.query_pairs_mut().extend_pairs(pairs);
    }
    Some(url.to_string())
}

fn cover_range(markdown: &str, cover: &str) -> Option<std::ops::Range<usize>> {
    let mut fence: Option<(u8, usize)> = None;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let range = offset..offset + line.len();
        offset += line.len();
        let trimmed = line.trim_start_matches(' ');
        let indentation = line.len() - trimmed.len();
        if indentation > 3 {
            continue;
        }
        let marker = trimmed.as_bytes().first().copied().unwrap_or_default();
        if matches!(marker, b'`' | b'~') {
            let count = trimmed.bytes().take_while(|c| *c == marker).count();
            if count >= 3 {
                match fence {
                    None => fence = Some((marker, count)),
                    Some((active, minimum))
                        if active == marker
                            && count >= minimum
                            && trimmed[count..].trim().is_empty() =>
                    {
                        fence = None
                    }
                    _ => {}
                }
                continue;
            }
        }
        if fence.is_some() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("![")
            && let Some((_, destination)) = rest.split_once("](")
            && let Some(destination) = destination.trim_end().strip_suffix(')')
        {
            let url = destination
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_matches(['<', '>']);
            if comparable_image_url(url).as_deref() == Some(cover) {
                return Some(range);
            }
        }
    }
    None
}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    #[test]
    fn annotation_offsets_round_trip_across_hidden_title_cover_and_unicode() {
        let raw = "\u{feff}# **Café**\n\nBefore **bold**.\n\n![Cover](https://example.com/cover.jpg)\n\nAfter — 日本語.\n";
        let prepared = prepare_source_mapped(raw, "Café", Some("https://example.com/cover.jpg"));
        assert!(!prepared.text.contains("![Cover]"));
        for quote in ["Before", "bold", "日本語"] {
            let display = prepared.text.find(quote).unwrap();
            let range = prepared
                .source_range(display..display + quote.len())
                .unwrap();
            assert_eq!(&raw[range.clone()], quote);
            assert_eq!(
                prepared.display_range(range),
                Some(display..display + quote.len())
            );
        }
        let end = prepared.text.find("日本語").unwrap() + "日本語".len();
        let source = prepared.source_range(0..end).unwrap();
        assert!(raw[source.clone()].contains("![Cover]"));
        assert_eq!(prepared.display_range(source), Some(0..end));
        assert!(prepared.source_range(end - 1..end).is_none());
        assert!(
            prepared
                .display_range(0.."\u{feff}# **Café**".len())
                .is_none()
        );
    }

    #[test]
    fn image_loading_and_renaming_change_presentation_without_moving_raw_anchors() {
        let raw = "# Title\n\n![Cover](https://example.com/cover.jpg)\n\nThe highlighted words.";
        let start = raw.find("highlighted").unwrap();
        let source = start..start + "highlighted".len();
        for (title, cover) in [
            ("Title", None),
            ("Title", Some("https://example.com/cover.jpg")),
            ("Renamed", None),
        ] {
            let prepared = prepare_source_mapped(raw, title, cover);
            let display = prepared.display_range(source.clone()).unwrap();
            assert_eq!(&prepared.text[display.clone()], "highlighted");
            assert_eq!(prepared.source_range(display), Some(source.clone()));
        }
    }

    #[test]
    fn duplicate_source_title_is_display_only_and_handles_common_markdown_headings() {
        let raw = "# **A good article**\n\nThe source.\n";
        assert_eq!(prepare_source(raw, "A good article", None), "The source.\n");
        assert_eq!(raw, "# **A good article**\n\nThe source.\n");
        assert_eq!(
            prepare_source("A good article\n===\n\nBody", "A good article", None),
            "Body"
        );
        assert_eq!(
            prepare_source("# Different heading\n\nBody", "A good article", None),
            "# Different heading\n\nBody"
        );
    }

    #[test]
    fn only_remove_the_first_matching_cover_when_a_hero_is_actually_rendered() {
        let raw = "![Cover](https://example.com/pic.jpg?w=300)\n\n# Title\n\n![Inline](https://example.com/other.jpg)\n\n![Again](https://example.com/pic.jpg)";
        assert!(prepare_source(raw, "Title", None).contains("![Cover]"));
        let rendered = prepare_source(raw, "Title", Some("https://example.com/pic.jpg?w=1200"));
        assert!(!rendered.contains("![Cover]"));
        assert!(!rendered.contains("# Title"));
        assert!(rendered.contains("![Inline]"));
        assert!(rendered.contains("![Again]"));
    }

    #[test]
    fn images_inside_code_fences_remain_source_examples() {
        let raw = "```md\n![Example](https://example.com/pic.jpg)\n```\n\n![Cover](https://example.com/pic.jpg)";
        let prepared = prepare_source(raw, "Title", Some("https://example.com/pic.jpg"));
        assert!(prepared.contains("![Example]"));
        assert!(!prepared.contains("![Cover]"));
    }

    #[test]
    fn metadata_uses_safe_hosts_and_stable_dates() {
        assert_eq!(
            display_date(1_704_067_200_000).as_deref(),
            Some("Jan 1, 2024")
        );
        assert_eq!(
            display_date(1_709_251_200_000).as_deref(),
            Some("Mar 1, 2024")
        );
        assert_eq!(display_date(0), None);
        assert_eq!(
            http_host("https://www.example.com/article").as_deref(),
            Some("example.com")
        );
        assert_eq!(http_host("file:///etc/passwd"), None);
    }
}
