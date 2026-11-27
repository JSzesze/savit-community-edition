//! Native rendered selection to immutable Markdown source bytes.
use super::*;

/// The enclosing UTF-8 source range of a native selection inside the Markdown
/// root keyed `root_key`. Uses the parser's exact source maps (including entities,
/// inline formatting, nested lists/quotes and tables), never a quote search.
/// Default `bN` block keys are required. Unsupported or foreign text is rejected.
pub fn selection_source_range(
    src: &str,
    root_key: &str,
    selection: &rune::TextSelection,
) -> Option<Range<usize>> {
    let (blocks, _, _, _, maps) = doc_cached(src);
    let mut result: Option<Range<usize>> = None;
    let marker = format!("{root_key}/");
    for selected in selection.texts().iter().filter(|text| text.is_selected()) {
        let path = selected.path();
        let at = path.rfind(&marker)?;
        if at > 0 && path.as_bytes().get(at - 1) != Some(&b'/') {
            return None;
        }
        let suffix = &path[at + marker.len()..];
        let parts: Vec<_> = suffix.split('/').filter(|s| !s.starts_with('#')).collect();
        let (map, text, base) = leaf(&blocks, &maps, &parts)?;
        // Rune inserts directional isolate marks while shaping numbers, paths,
        // and code. Source maps describe the authored text before those marks.
        // Keep native ranges for geometry, but map authored ranges to Markdown.
        let r = selected.authored_range();
        let r = (r.start + base)..(r.end + base);
        // Ranges are UTF-8 bytes, not code points or UTF-16 offsets.
        if !text.is_char_boundary(r.start) || !text.is_char_boundary(r.end) || r.end > text.len() {
            return None;
        }
        let mut first = None;
        let mut last = None;
        for (source, output) in &map.0 {
            let start = r.start.max(output.start);
            let end = r.end.min(output.end);
            if start >= end {
                continue;
            }
            let raw = if source.len() == output.len() {
                (source.start + start - output.start)..(source.start + end - output.start)
            } else {
                source.clone()
            };
            if !src.is_char_boundary(raw.start) || !src.is_char_boundary(raw.end) {
                return None;
            }
            first.get_or_insert(raw.start);
            last = Some(raw.end);
        }
        let range = first?..last?;
        result = Some(match result {
            Some(old) => old.start.min(range.start)..old.end.max(range.end),
            None => range,
        });
    }
    result.filter(|range| range.start < range.end && range.end <= src.len())
}

fn number(segment: &str, prefix: char) -> Option<usize> {
    segment.strip_prefix(prefix)?.parse().ok()
}
fn leaf<'a>(
    blocks: &'a [Block],
    maps: &'a [BlockMap],
    parts: &[&str],
) -> Option<(&'a SpanMap, &'a str, usize)> {
    let index = number(parts.first()?, 'b')?;
    let block = blocks.get(index)?;
    let map = maps.get(index)?;
    let rest = &parts[1..];
    match (block, map) {
        (Block::Para(inline) | Block::Heading(_, inline), BlockMap::Inline(map))
            if rest.is_empty() =>
        {
            Some((map, &inline.text, 0))
        }
        (Block::Code(text) | Block::Mermaid(text), BlockMap::Code(map)) => Some((map, text, 0)),
        (Block::Diff(text), BlockMap::Code(map)) => {
            let line = rest.iter().find_map(|part| number(part, 'l'))?;
            let base = text.split_inclusive('\n').take(line).map(str::len).sum();
            Some((map, text, base))
        }
        (Block::List { items, .. }, BlockMap::List(maps)) => {
            let item = number(rest.first()?, 'i')?;
            leaf(items.get(item)?, maps.get(item)?, &rest[1..])
        }
        (Block::Quote(blocks), BlockMap::Quote(maps)) => leaf(blocks, maps, rest),
        (Block::Table(table), BlockMap::Table { head, rows }) => {
            let row_at = rest
                .iter()
                .position(|s| *s == "th" || number(s, 'r').is_some())?;
            let col = rest[row_at + 1..].iter().find_map(|s| number(s, 'c'))?;
            if rest[row_at] == "th" {
                Some((head.get(col)?, &table.head.get(col)?.text, 0))
            } else {
                let row = number(rest[row_at], 'r')?;
                Some((
                    rows.get(row)?.get(col)?,
                    &table.rows.get(row)?.get(col)?.text,
                    0,
                ))
            }
        }
        _ => None,
    }
}
