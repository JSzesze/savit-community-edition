//! Chapter starts are authored against the canonical Reader text in UTF-16.
use crate::{client::BookSection, ui::PreparedSource};
use rune_kit::markdown::block_starts;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Presentation {
    pub sections: Vec<BookSection>,
    pub cover_start: Option<usize>,
    pub pdf: Option<crate::pdf_import::Metadata>,
}

impl Presentation {
    pub(crate) fn available(&self) -> bool {
        !self.sections.is_empty() || self.cover_start.is_some() || self.pdf.is_some()
    }
}

pub(crate) fn utf16_to_byte(text: &str, target: usize) -> Option<usize> {
    let mut offset = 0;
    for (byte, ch) in text.char_indices() {
        if offset >= target {
            return (offset == target).then_some(byte);
        }
        offset += ch.len_utf16();
    }
    (offset == target).then_some(text.len())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Anchor {
    pub block: usize,
    pub title: String,
    pub page: usize,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Front,
    Chapter,
    Back,
}

pub(crate) fn prepare(
    raw: &str,
    display: &mut PreparedSource,
    sections: &[BookSection],
) -> Vec<Anchor> {
    let Some(first) = sections.iter().position(|section| section.outline) else {
        return Vec::new();
    };
    let last = sections
        .iter()
        .rposition(|section| section.outline)
        .unwrap_or(first);
    let mut chars = raw.char_indices().peekable();
    let mut utf16 = 0;
    let mut sections_at = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        let (kind, title) = match index {
            0 if first > 0 => (Kind::Front, "Front Matter"),
            i if i == last + 1 => (Kind::Back, "Back Matter"),
            _ if section.outline => (Kind::Chapter, section.title.as_str()),
            _ => continue,
        };
        if section.page == 0 {
            continue;
        }
        while utf16 < section.start {
            let Some((_, ch)) = chars.next() else {
                break;
            };
            utf16 += ch.len_utf16();
        }
        let Some(&(byte, ch)) = chars.peek() else {
            break;
        };
        if utf16 != section.start {
            continue;
        }
        if kind == Kind::Chapter && raw[byte..].lines().next() != Some(title) {
            continue;
        }
        let offset = display
            .display_range(byte..byte + ch.len_utf8())
            .map(|range| range.start)
            .or((kind == Kind::Front).then_some(0));
        let Some(offset) = offset else {
            continue;
        };
        sections_at.push((offset, title, section.page, kind));
    }

    // The formatter recognizes numbered chapter titles as ordered lists.
    // Give verified standalone titles real heading markup in the display copy.
    const HEADING: &str = "## ";
    let starts = block_starts(&display.text);
    let mut prefixes: Vec<_> = sections_at
        .iter()
        .filter(|(offset, title, _, kind)| {
            if *kind != Kind::Chapter
                || title.starts_with('#')
                || starts.binary_search(offset).is_err()
            {
                return false;
            }
            let mut lines = display.text[*offset..].lines();
            lines.next() == Some(title) && lines.next().is_none_or(|line| line.trim().is_empty())
        })
        .map(|(offset, _, _, _)| *offset)
        .collect();
    prefixes.dedup();
    display.insert_prefixes(&prefixes, HEADING);
    let starts = if prefixes.is_empty() {
        starts
    } else {
        block_starts(&display.text)
    };

    let mut anchors = Vec::new();
    for (offset, title, page, kind) in sections_at {
        let offset = offset + prefixes.partition_point(|at| *at < offset) * HEADING.len();
        let Some(block) = starts
            .partition_point(|start| *start <= offset)
            .checked_sub(1)
        else {
            continue;
        };
        if anchors
            .last()
            .is_some_and(|previous: &Anchor| previous.block >= block)
        {
            continue;
        }
        anchors.push(Anchor {
            block,
            title: title.to_owned(),
            page,
            kind,
        });
    }
    anchors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_verified_chapters_and_preserves_source_offsets() {
        let raw = "🐳 Opening\n\n1. First\n\nText.\n\n2. Second\n\nText.\n\nNotes\n\nMore.";
        let section = |title: &str, page, outline| BookSection {
            title: title.into(),
            start: raw[..raw.find(title).unwrap()].encode_utf16().count(),
            page,
            outline,
        };
        let mut display = crate::ui::prepare_source_mapped(raw, "Book", None);
        let outline = [
            section("🐳 Opening", 1, false),
            section("1. First", 3, true),
            section("2. Second", 8, true),
            section("Notes", 12, false),
        ];
        let marks = prepare(raw, &mut display, &outline);
        assert_eq!(
            marks
                .iter()
                .map(|m| (&*m.title, m.page, m.kind))
                .collect::<Vec<_>>(),
            vec![
                ("Front Matter", 1, Kind::Front),
                ("1. First", 3, Kind::Chapter),
                ("2. Second", 8, Kind::Chapter),
                ("Back Matter", 12, Kind::Back)
            ]
        );
        let starts = block_starts(&display.text);
        for anchor in &marks[1..=2] {
            let heading = starts[anchor.block];
            let visible = heading + 3..heading + 3 + anchor.title.len();
            assert!(display.text[heading..].starts_with("## "));
            assert_eq!(&display.text[visible.clone()], anchor.title);
            let source = display.source_range(heading..visible.end).unwrap();
            assert_eq!(&raw[source.clone()], anchor.title);
            assert_eq!(display.display_range(source), Some(visible));
        }
    }
}
