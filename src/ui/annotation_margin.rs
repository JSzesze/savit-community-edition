//! A stable reading margin: opening a note never resizes its source.
use crate::{State, ai::AiView, theme::ResolvedTheme};
use rune::{El, Transition, col, el, row, text};

const WIDTH: f32 = 248.0;
const GAP: f32 = 24.0;
const MIN_READER: f32 = 880.0;

fn source_visible(state: &State) -> bool {
    state.ai.view == AiView::Source
        && !state.ai.show_cleaned
        && !state.library.documents.iter().any(|d| {
            Some(&d.id) == state.reader.selected.as_ref()
                && d.is_transcript()
                && !state.reader.transcript_open
        })
        && !state.library.trash
        && state.reader.selected.is_some()
        && state.page == crate::state::Page::Library
        && !state.is_gallery()
}
pub(super) fn wide(state: &State, theme: &ResolvedTheme) -> bool {
    // This boolean read settles against the actual reader viewport in the
    // first layout commit, including constrained Playground stages. Neither
    // the shell's saved window width nor note anchors determine the column.
    if !state.shell.sources.is_open() {
        let minimum = state.appearance.reader.width.points()
            + 2.0 * (WIDTH + GAP)
            + super::reader::left_inset(theme)
            + theme.space.reader_x;
        rune::memo::layout_with("source-flow", move |rect| rect[2] >= minimum).unwrap_or(false)
    } else {
        rune::memo::layout_with("source-reader", |rect| rect[2] >= MIN_READER).unwrap_or(false)
    }
}

/// The active card stays beside its passage; neighbouring notes stack away from it.
fn place(desired: &[f32], heights: &[f32], active: Option<usize>) -> Vec<f32> {
    let mut tops = desired.to_vec();
    if tops.is_empty() {
        return tops;
    }
    if let Some(active) = active {
        for i in (0..active).rev() {
            tops[i] = tops[i].min(tops[i + 1] - heights[i] - 16.0);
        }
        if tops[0] >= 0.0 {
            for i in active + 1..tops.len() {
                tops[i] = tops[i].max(tops[i - 1] + heights[i - 1] + 16.0);
            }
            return tops;
        }
    }
    tops[0] = tops[0].max(0.0);
    for i in 1..tops.len() {
        tops[i] = tops[i].max(tops[i - 1] + heights[i - 1] + 16.0);
    }
    tops
}

/// Content anchored in the document's shared note gutter. Providers supply
/// content and an anchor; this module owns all positioning and sizing.
pub(super) struct Entry {
    pub key: String,
    pub anchor: String,
    pub active: bool,
    pub body: El,
}

/// The same main column and note placement for every document and footer.
/// Geometry depends on the viewport and reading preference, never note count.
pub(super) fn frame(state: &State, main: El, margin: El, theme: &ResolvedTheme) -> El {
    let wide = wide(state, theme);
    let centered = wide && !state.shell.sources.is_open();
    let article_width = state.appearance.reader.width.points();
    let side_width = if wide { WIDTH + GAP } else { 0.0 };
    let frame = row()
        .key("annotated-reading-flow")
        .w_full()
        .max_w(article_width + side_width + if centered { side_width } else { 0.0 })
        .gap(if wide { GAP } else { 0.0 })
        .items_start()
        // With the list closed, notes use the space beside the centered article.
        .children(centered.then(|| el().w(WIDTH).min_w(WIDTH).a11y_hidden()))
        .child(main.grow(1.0).min_w(0.0).max_w(article_width));
    if wide {
        frame.child(margin.w(WIDTH).min_w(WIDTH))
    } else {
        frame
    }
}

fn passage_entries(state: &State, theme: &ResolvedTheme) -> Vec<Entry> {
    let document = state
        .reader
        .selected
        .as_ref()
        .and_then(|id| state.library.documents.iter().find(|d| &d.id == id));
    let raw = document.and_then(|doc| state.reader.sources.get(&doc.id).map(|(_, raw)| raw));
    let mut items: Vec<_> = state
        .annotations
        .items
        .iter()
        .filter(|item| {
            !item.notes.is_empty()
                && document.is_some_and(|doc| item.source_key == doc.source_key)
                && raw.is_some_and(|raw| {
                    raw.get(item.anchor.start..item.anchor.end) == Some(item.anchor.exact.as_str())
                })
        })
        .collect();
    items.sort_by_key(|item| item.anchor.start);
    items
        .into_iter()
        .map(|item| Entry {
            key: format!("margin-note-{}", item.id),
            anchor: format!("annotation-{}", item.id),
            active: state.annotations.selected.as_ref() == Some(&item.id)
                && (state.annotations.attached_open || state.annotations.lens_highlight.is_some()),
            body: preview(state, item, theme),
        })
        .collect()
}

/// One reading frame across document types and representations. Only the note
/// content provider changes; both use the same gutter placement and motion.
pub(super) fn flow(state: &State, article: El, theme: &ResolvedTheme) -> El {
    let wide = wide(state, theme);
    let entries = if wide
        && state.recording_document_selected()
        && state.ai.view == AiView::Source
        && !state.ai.show_cleaned
        && !state.library.trash
        && state.page == crate::state::Page::Library
        && !state.is_gallery()
    {
        super::meeting_attached_notes::margin_entries(state, theme)
    } else if wide && source_visible(state) {
        passage_entries(state, theme)
    } else {
        Vec::new()
    };
    let origin = rune::memo::layout("annotation-margin").map_or(0.0, |r| r[1]);
    let mut notes = Vec::new();
    for entry in entries {
        let Some(anchor) = rune::memo::layout(&entry.anchor) else {
            continue;
        };
        let height = rune::memo::layout_size(&entry.key).map_or(48.0, |r| r[1]);
        notes.push((entry, (anchor[1] - origin).max(0.0), height));
    }
    let desired: Vec<_> = notes.iter().map(|c| c.1).collect();
    let heights: Vec<_> = notes.iter().map(|c| c.2).collect();
    let active = notes.iter().position(|c| c.0.active);
    let tops = place(&desired, &heights, active);
    let mut margin = col()
        .key("annotation-margin")
        .opacity(if state.annotations.open { 0.0 } else { 1.0 })
        .opacity_motion(theme.kit.motion.overlay)
        .motion(crate::theme::pane_spring());
    let mut bottom = 0.0_f32;
    for ((entry, _, height), top) in notes.into_iter().zip(tops) {
        bottom = bottom.max(top + height + 16.0);
        margin = margin.child(
            col()
                .key(entry.key)
                .absolute(0.0, top)
                .w_full()
                .motion(crate::theme::pane_spring())
                .transition(Transition::opacity().springs(super::passage_lens::presence()))
                .child(entry.body),
        );
    }
    frame(state, article, margin.min_h(bottom), theme)
}

fn preview(state: &State, item: &crate::client::Annotation, theme: &ResolvedTheme) -> El {
    let color = super::annotations::ink(&item.color);
    let mut notes = col().w_full().min_w(0.0).gap(8.0);
    for note in &item.notes {
        let id = item.id.clone();
        let note_id = note.id.clone();
        notes = notes.child(
            super::surfaces::interactive_reading_note(
                col().w_full().min_w(0.0).px(14.0).py(6.0).child(
                    text(&note.text)
                        .font(theme.type_.body_large.lh(22.0))
                        .color(theme.colors.muted)
                        .wrap()
                        .max_lines(4),
                ),
                color,
                theme,
                state.annotations.margin_lift(&note.id),
                true,
            )
            .key(format!("margin-note-{}", note.id))
            .w_full()
            .min_w(0.0)
            .role("button")
            .label("Edit attached note")
            .cursor(rune::Cursor::Text)
            .focusable(true)
            .on_press_tx(move |s: &mut State, tx| {
                s.open_attached_annotation(id.clone(), tx);
                s.edit_annotation_note(note_id.clone(), tx);
            }),
        );
    }
    notes
}
