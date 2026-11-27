//! Bounded, inert source previews using the reader's native Markdown renderer.
use crate::{State, client::Document, theme::ResolvedTheme};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use rune::{El, TextStyle, el, text};
use rune_kit::{Markdown, MarkdownStyle};

const SCAN_BYTES: usize = 16 * 1024;
const PREVIEW_BYTES: usize = 2048;
const PREVIEW_LINES: usize = 32;

fn prefix(source: &str, maximum: usize) -> &str {
    let mut end = source.len().min(maximum);
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    &source[..end]
}

/// Keep real Markdown structure while omitting image/HTML payloads. Parsing a
/// bounded prefix also prevents a large transcript or README from taxing cards.
pub(super) fn excerpt(source: &str, title: &str) -> String {
    let source = prefix(source, SCAN_BYTES);
    let mut omitted = Vec::new();
    let mut image_start = None;
    for (event, range) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { .. }) => image_start = Some(range.start),
            Event::End(TagEnd::Image) => {
                if let Some(start) = image_start.take() {
                    omitted.push(start..range.end);
                }
            }
            Event::Html(_) | Event::InlineHtml(_) => omitted.push(range),
            _ => {}
        }
    }
    omitted.sort_by_key(|range| range.start);
    let mut cleaned = String::new();
    let mut cursor = 0;
    for range in omitted {
        if range.start > cursor {
            cleaned.push_str(&source[cursor..range.start]);
        }
        cursor = cursor.max(range.end);
    }
    cleaned.push_str(&source[cursor..]);
    let cleaned = super::source::prepare_source(&cleaned, title, None);
    prefix(cleaned.trim(), PREVIEW_BYTES)
        .lines()
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn preview_source<'a>(state: &'a State, document: &Document) -> Option<&'a str> {
    super::x_content::first_thread_post(state, document)
        .or_else(|| state.reader.x_previews.get(document).map(|preview| preview.markdown.as_str()))
        .or_else(|| state.reader.sources.get(&document.id)
            .filter(|(key, _)| key == &document.source_key)
            .map(|(_, source)| source.as_str()))
        .map(|source| prefix(source, SCAN_BYTES))
}

pub(super) fn build(state: &State, document: &Document, width: f32, theme: &ResolvedTheme) -> El {
    if state
        .capture
        .imports
        .get(&document.id)
        .is_some_and(crate::capture::Import::loading)
    {
        return rune::col()
            .key("gallery-document-preview")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(10.0)
            .inert()
            .child(
                crate::effects::loading(
                    theme.colors.accent,
                    theme.colors.muted,
                    theme.colors.surface,
                )
                .size(64.0, 64.0),
            )
            .child(
                text(
                    state
                        .import_feedback
                        .document_receipt(&document.id)
                        .map_or("Extracting link…", |receipt| {
                            receipt.phase.label(receipt.is_link())
                        }),
                )
                .font(theme.type_.caption)
                .color(theme.colors.muted),
            );
    }
    let source = preview_source(state, document);
    let c = theme.colors;
    // Reuse the native subtree until source/version, width or appearance changes.
    // No filesystem, image work or network requests happen in the card builder.
    let version = rune::memo::digest(&(
        "gallery-document-preview-v1",
        &document.source_key,
        &document.title,
        source,
        width.to_bits(),
        [
            c.text,
            c.reader_text,
            c.muted,
            c.accent,
            c.code_bg,
            c.border,
        ],
    ));
    rune::memo::cached(version, || {
        let markdown = source.map(|source| excerpt(source, &document.title));
        let content = match markdown.as_deref().filter(|text| !text.trim().is_empty()) {
            Some(markdown) => {
                let style = MarkdownStyle::from_kit(&theme.kit)
                    .text(c.reader_text)
                    .muted(c.muted)
                    .link(c.accent)
                    .body_font(TextStyle {
                        line_height: 17.0,
                        ..TextStyle::new(12.0, 400.0)
                    })
                    .heading_font(
                        1,
                        TextStyle {
                            line_height: 19.0,
                            ..TextStyle::new(14.0, 600.0)
                        },
                    )
                    .heading_font(
                        2,
                        TextStyle {
                            line_height: 18.0,
                            ..TextStyle::new(13.0, 600.0)
                        },
                    )
                    .heading_font(3, TextStyle::new(12.0, 600.0))
                    .heading_font(4, TextStyle::new(12.0, 600.0))
                    .quote(c.accent.alpha(0.55), 2.0, 8.0, c.reader_text)
                    .list(16.0, 3.0)
                    .list_nested_indent(12.0, 16.0)
                    .code_block(c.code_bg, c.border)
                    .code_block_font(TextStyle::new(11.0, 400.0))
                    .code_block_padding(6.0, 6.0)
                    .code_margin(6.0, 6.0)
                    .text_width((width - 24.0).max(1.0));
                Markdown::new(markdown)
                    .style(style)
                    .selectable(false)
                    .copy_source(false)
                    .tasks_read_only()
                    .scroll_wide(false)
                    .build(&theme.kit)
                    .key("gallery-preview-markdown")
            }
            None => text(if source.is_some() {
                "No text preview available"
            } else {
                "No source text saved yet"
            })
            .font(theme.type_.caption)
            .color(c.muted)
            .wrap()
            .key("gallery-preview-empty"),
        };
        el().key("gallery-document-preview")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_fade(0.0, 0.0, 0.0, 20.0)
            .inert()
            .child(content.w_full())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_markdown_structure_and_omits_duplicate_title_and_media() {
        let raw = "<div>\n<img src='logo.svg'>\n</div>\n\n# My source\n\n![Logo](https://example.com/logo.png)\n\n## The basics\n\n- **Read** the source\n- [ ] Take notes\n\n> Keep the context.\n\nWords with ![inline](pic.png) an image.\n";
        let preview = excerpt(raw, "My source");
        assert!(preview.starts_with("## The basics"), "{preview}");
        assert!(preview.contains("- **Read** the source"));
        assert!(preview.contains("- [ ] Take notes"));
        assert!(preview.contains("> Keep the context."));
        assert!(!preview.contains("!["));
        assert!(!preview.contains("logo.svg"));
        assert!(raw.contains("# My source"), "source remains unchanged");
    }

    #[test]
    fn previews_are_bounded_unicode_safe_and_do_not_remove_code_examples() {
        let code = "```md\n![example](example.png)\n```\n\n";
        assert!(excerpt(code, "Other").contains("![example](example.png)"));
        let preview = excerpt(&"🦀 useful idea\n".repeat(2000), "Other");
        assert!(preview.len() <= PREVIEW_BYTES);
        assert!(preview.lines().count() <= PREVIEW_LINES);
        assert!(preview.starts_with("🦀"));
        assert_eq!(
            excerpt("![only image](https://example.com/a.png)", "Other"),
            ""
        );
    }
}
