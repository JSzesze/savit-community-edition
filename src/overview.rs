//! A bounded, display-only excerpt of a saved summary, without another AI request.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

const INPUT_BYTES: usize = 64 * 1024;
const GIST_CHARS: usize = 280;
const POINT_CHARS: usize = 140;
const POINTS: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverviewPreview {
    pub gist: String,
    pub points: Vec<String>,
}

impl OverviewPreview {
    pub fn from_markdown(markdown: &str) -> Self {
        let mut end = markdown.len().min(INPUT_BYTES);
        while !markdown.is_char_boundary(end) {
            end -= 1;
        }
        let options = Options::ENABLE_TABLES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_FOOTNOTES;
        let mut preview = Self::default();
        let mut ignored_depth = 0;
        let mut list_depth = 0;
        let mut paragraph = None::<String>;
        let mut item = None::<String>;

        for event in Parser::new_ext(&markdown[..end], options) {
            // An ignored block may itself contain inline tags. Track its whole
            // subtree so none of its labels accidentally become the overview.
            if ignored_depth > 0 {
                match event {
                    Event::Start(_) => ignored_depth += 1,
                    Event::End(_) => ignored_depth -= 1,
                    _ => {}
                }
                continue;
            }
            match event {
                Event::Start(
                    Tag::Heading { .. }
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::Table(_)
                    | Tag::Image { .. }
                    | Tag::FootnoteDefinition(_),
                ) => ignored_depth = 1,
                Event::Start(Tag::List(_)) => list_depth += 1,
                Event::End(TagEnd::List(_)) => list_depth -= 1,
                Event::Start(Tag::Item) if list_depth == 1 => item = Some(String::new()),
                Event::End(TagEnd::Item) if list_depth == 1 => {
                    if let Some(value) = item.take() {
                        let value = display_text(&value, POINT_CHARS);
                        if substantive(&value)
                            && preview.points.len() < POINTS
                            && !preview.points.contains(&value)
                        {
                            preview.points.push(value);
                        }
                    }
                }
                Event::Start(Tag::Paragraph) if list_depth == 0 && preview.gist.is_empty() => {
                    paragraph = Some(String::new());
                }
                Event::End(TagEnd::Paragraph) => {
                    if list_depth == 0 {
                        if let Some(value) = paragraph.take() {
                            let value = display_text(&value, GIST_CHARS);
                            if substantive(&value) {
                                preview.gist = value;
                            }
                        }
                    } else if list_depth == 1 {
                        // Loose list items can contain more than one paragraph.
                        if let Some(value) = &mut item {
                            value.push(' ');
                        }
                    }
                }
                Event::Text(value) | Event::Code(value) => {
                    if list_depth == 1 {
                        if let Some(item) = &mut item {
                            item.push_str(&value);
                        }
                    } else if list_depth == 0 {
                        if let Some(paragraph) = &mut paragraph {
                            paragraph.push_str(&value);
                        }
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if list_depth == 1 {
                        if let Some(item) = &mut item {
                            item.push(' ');
                        }
                    } else if list_depth == 0 {
                        if let Some(paragraph) = &mut paragraph {
                            paragraph.push(' ');
                        }
                    }
                }
                _ => {}
            }
            if !preview.gist.is_empty() && preview.points.len() == POINTS {
                break;
            }
        }
        preview
    }
}

fn substantive(value: &str) -> bool {
    value.chars().any(char::is_alphanumeric)
}

fn display_text(value: &str, limit: usize) -> String {
    let text = value
        .split_whitespace()
        .filter(|word| {
            let word = word.trim_start_matches(['(', '[', '{', '“', '"', '\'']);
            !word.starts_with("https://")
                && !word.starts_with("http://")
                && !word.starts_with("www.")
                && !word.starts_with("mailto:")
        })
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let mut excerpt: String = text.chars().take(limit - 1).collect();
    if let Some(at) = excerpt.rfind(char::is_whitespace)
        && excerpt[..at].chars().count() >= limit / 2
    {
        excerpt.truncate(at);
    }
    let mut excerpt = excerpt.trim_end().to_owned();
    excerpt.push('…');
    excerpt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_summary_formats_keep_prose_and_first_three_points() {
        for heading in [
            "Notes",
            "TL;DR",
            "Meeting summary",
            "Teaching",
            "Academic summary",
        ] {
            let markdown = format!(
                "# {heading}\n\nThe source explains how careful review makes saved ideas useful.\n\n## Key points\n\n- Capture ideas.\n- Return to the original.\n- Connect ideas.\n- Revisit later."
            );
            let preview = OverviewPreview::from_markdown(&markdown);
            assert_eq!(
                preview.gist,
                "The source explains how careful review makes saved ideas useful."
            );
            assert_eq!(
                preview.points,
                [
                    "Capture ideas.",
                    "Return to the original.",
                    "Connect ideas."
                ]
            );
        }
    }

    #[test]
    fn inline_formatting_entities_links_and_breaks_become_readable_text() {
        let preview = OverviewPreview::from_markdown(
            "Café **ideas** &amp; _context_ use `sourceRevision` and [named evidence](https://example.com).\nA second line.  \nA hard break.\n\n- **Keep** [the original](https://example.com/original).",
        );
        assert_eq!(
            preview.gist,
            "Café ideas & context use sourceRevision and named evidence. A second line. A hard break."
        );
        assert_eq!(preview.points, ["Keep the original."]);
    }

    #[test]
    fn bullet_only_summaries_do_not_duplicate_the_first_point_as_a_gist() {
        let preview = OverviewPreview::from_markdown("- First finding.\n- Second finding.");
        assert!(preview.gist.is_empty());
        assert_eq!(preview.points, ["First finding.", "Second finding."]);
    }

    #[test]
    fn nested_lists_stay_out_of_the_parent_point() {
        let preview = OverviewPreview::from_markdown(
            "1. The main finding.\n   - A supporting detail.\n   - Another detail.\n2. A separate finding.\n\nFinal prose.",
        );
        assert_eq!(preview.points, ["The main finding.", "A separate finding."]);
        assert_eq!(preview.gist, "Final prose.");
    }

    #[test]
    fn unsupported_content_never_becomes_an_invented_preview() {
        for markdown in [
            "# A heading\n\n```rs\nlet claim = true;\n```",
            "| Claim | Value |\n| --- | --- |\n| First | Unsupported |",
            "![An image with a long description](https://example.com/image.jpg)",
            "<div>HTML-only summary</div>",
            "<https://example.com/summary>",
        ] {
            assert_eq!(
                OverviewPreview::from_markdown(markdown),
                OverviewPreview::default(),
                "{markdown}"
            );
        }
    }

    #[test]
    fn images_and_urls_are_omitted_without_removing_named_link_evidence() {
        let preview = OverviewPreview::from_markdown(
            "A useful claim ![decorative alt](https://example.com/image) is explained at https://example.com and [the source](https://example.com/source).",
        );
        assert_eq!(
            preview.gist,
            "A useful claim is explained at and the source."
        );
    }

    #[test]
    fn long_unicode_prose_is_bounded_without_broken_characters_or_partial_words() {
        let markdown = format!(
            "{}\n\n- {}",
            "Café résumé 世界 useful idea. ".repeat(40),
            "重要な考え café. ".repeat(30)
        );
        let preview = OverviewPreview::from_markdown(&markdown);
        assert!(preview.gist.chars().count() <= GIST_CHARS);
        assert!(preview.gist.ends_with('…'));
        assert!(preview.points[0].chars().count() <= POINT_CHARS);
        assert!(preview.points[0].ends_with('…'));
        assert!(!preview.gist.contains('\u{fffd}'));
        assert!(!preview.points[0].contains('\u{fffd}'));
    }

    #[test]
    fn input_limit_is_utf8_safe_and_does_not_read_later_claims() {
        let markdown = format!(
            "```\n{}\n```\n\nA claim beyond the preview input limit.",
            "世".repeat(INPUT_BYTES / 3 + 20)
        );
        assert_eq!(
            OverviewPreview::from_markdown(&markdown),
            OverviewPreview::default()
        );
    }
}
