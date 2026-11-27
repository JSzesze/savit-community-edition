use super::*;
use crate::ai::AiView;
use rune::{Env, Key, KeyEvent, Mods, Runtime};
fn scene(dark: bool, size: (f32, f32)) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt
}
fn click(rt: &mut Runtime<State>, key: &str) {
    rt.frame(0.3);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
#[test]
fn document_notes_from_mobile_are_visible_without_highlights_and_survive_notebook_toggles() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1600.0, 900.0)] {
            let mut rt = scene(dark, size);
            let source = rt.state.reader.sources.clone();
            rt.update(|state, _| {
                state.annotations.items.clear();
                state.annotations.document_notes = Some(crate::annotations::DocumentNotes::new(
                    "\u{fffc}\nPage 43",
                    Some("<p><img src=\"file:///phone/tmp/image.jpg\"></p><p>Page 43</p>"),
                ));
                state.sync.offline = true;
            });
            rt.frame(0.3);
            rt.frame(0.0);
            assert!(rt.find("document-notes-text").is_some());
            assert!(rt.find("document-note-image-unavailable-0").is_some());
            assert!(rt.find("notes-empty").is_none());
            click(&mut rt, "notes-close");
            click(&mut rt, "notes-toggle");
            assert!(rt.find("document-notes-text").is_some());
            assert_eq!(rt.state.reader.sources, source);
            assert!(rt.find("sources-pane").is_some());
        }
    }
}

#[test]
fn notes_sidebar_preserves_the_reader_and_source_list() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut rt = scene(dark, size);
            let source = rt.state.reader.sources.clone();
            assert!(rt.find("annotations-sidebar").is_some());
            assert!(rt.find("sources-pane").is_some());
            assert!(rt.find("annotation-note-input").is_none());
            for key in ["annotations-sidebar", "source-reader"] {
                let e = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap();
                assert!(
                    e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= size.0 + 0.5,
                    "{key}: {:?}",
                    e.rect
                );
            }
            assert!(rt.find("annotation-mark-one").is_some());
            assert!(rt.find("annotation-mark-two").is_some());
            click(&mut rt, "notes-close");
            assert!(rt.find("annotations-sidebar").is_none());
            assert!(rt.find("sources-pane").is_some());
            click(&mut rt, "notes-toggle");
            assert!(rt.find("annotations-sidebar").is_some());
            assert_eq!(rt.state.reader.sources, source);
        }
    }
}
#[test]
fn clicking_a_highlight_opens_its_note_actions_without_opening_notebook() {
    let mut rt = scene(false, (1120.0, 760.0));
    rt.update(|s, _| {
        s.annotations.open = false;
        s.annotations.selected = None;
    });
    rt.frame(0.0);
    click(&mut rt, "annotation-mark-one");
    assert!(!rt.state.annotations.attached_open);
    assert!(!rt.state.annotations.open);
    assert_eq!(rt.state.annotations.selected.as_deref(), Some("mark-one"));
    assert!(rt.find("selection-note-preview").is_some());
    assert!(rt.find("annotation-selection-toolbar").is_some());
    assert_eq!(
        rt.state.annotations.lens_highlight.as_deref(),
        Some("mark-one")
    );
    assert!(rt.find("annotation-note-input").is_none());
    rt.update(|_, tx| tx.scroll_into_view("annotation-mark-two"));
    rt.frame(0.3);
    click(&mut rt, "annotation-mark-two");
    assert_eq!(rt.state.annotations.selected.as_deref(), Some("mark-two"));
    assert!(!rt.state.annotations.attached_open);
    assert!(!rt.state.annotations.open);
    assert!(rt.find("annotation-mark-two").is_some());
}
#[test]
fn moving_to_another_highlight_keeps_the_edited_note_without_changing_source() {
    let mut rt = scene(false, (1120.0, 760.0));
    let source = rt.state.reader.sources.clone();
    click(&mut rt, "annotation-quote-mark-one");
    assert!(rt.find("annotation-note-input").is_some());
    assert_eq!(
        rt.state.annotations.editing_note.as_deref(),
        Some("note-one"),
        "open the existing note for this edit, rather than the Add another note action"
    );
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    });
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Text("My thought on the original passage.".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    click(&mut rt, "annotation-quote-mark-two");
    assert_eq!(
        rt.state
            .annotations
            .items
            .iter()
            .find(|a| a.id == "mark-one")
            .unwrap()
            .notes[0]
            .text,
        "My thought on the original passage.",
        "clicking away commits the note before opening another passage"
    );
    click(&mut rt, "annotation-quote-mark-one");
    assert!(rt.find("annotation-note-input").is_some());
    assert_eq!(
        rt.state.annotations.draft.text,
        "My thought on the original passage."
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert!(rt.find("annotation-note-input").is_none());
    assert_eq!(rt.state.reader.sources, source);
}
#[test]
fn cleaned_transcript_is_read_only_and_never_replaces_or_receipts_original() {
    let mut rt = scene(false, (1120.0, 760.0));
    rt.state.library.documents.iter_mut().find(|d| d.id == "three").unwrap().kind = "youtube".into();
    rt.state.select("three".into());
    rt.state.open_transcript(&mut rune::Tx::default());
    let source = rt.state.reader.source.clone();
    let sources = rt.state.reader.sources.clone();
    let offset = rt.state.reader.scroll.get();
    rt.state.ai.cleaned_transcript = Some("The cleaned derivative is separate.".into());
    rt.state.ai.cleanup_status = Some("ready".into());
    rt.frame(0.0);
    click(&mut rt, "transcript-view-toggle");
    assert!(rt.state.ai.show_cleaned);
    assert!(rt.find("source-scroll-three").is_some());
    assert!(rt.find("notes-toggle").is_none());
    assert!(rt.find("annotations-sidebar").is_none());
    assert_eq!(rt.state.reader.source, source);
    assert_eq!(rt.state.reader.sources, sources);
    assert_eq!(rt.state.reader.scroll.get(), offset);
    click(&mut rt, "transcript-view-toggle");
    assert!(!rt.state.ai.show_cleaned);
    assert!(rt.find("source-scroll-three").is_some());
    assert!(rt.find("notes-toggle").is_some());
    rt.update(|s, tx| s.set_ai_view(AiView::Summary, tx));
    rt.frame(0.0);
    assert_eq!(rt.state.ai.view, AiView::Summary);
    assert!(rt.find("annotations-sidebar").is_none());
}
#[test]
fn offline_notes_remain_readable_and_actions_are_disabled() {
    let mut rt = scene(true, (780.0, 560.0));
    rt.update(|s, tx| {
        s.begin_annotation_note("mark-one".into(), tx);
        s.annotations.offline = true;
        s.annotations.draft = rune::TextEdit::new("Offline thought");
    });
    rt.frame(0.0);
    assert!(rt.find("notes-offline").is_some());
    assert!(rt.find("annotation-quote-mark-one").is_some());
    click(&mut rt, "annotation-note-save");
    assert!(!rt.state.annotations.busy);
    assert_eq!(rt.state.annotations.draft.text, "Offline thought");
}

#[test]
fn attached_notes_offer_summary_inclusion_without_waiting_for_background_refresh() {
    let mut rt = scene(false, (1120.0, 760.0));
    rt.state.ai.has_notes = false;
    rt.update(|s, tx| s.set_ai_view(AiView::Summary, tx));
    rt.frame(0.0);
    assert!(rt.find("summary-include-notes").is_some());
}

fn select_passage(rt: &mut Runtime<State>) {
    rt.update(|_, tx| tx.select_text("source-markdown/b0", 6..12));
    rt.frame(0.0);
    rt.frame(0.0);
}

#[test]
fn notebook_only_opens_the_contextual_composer_after_add_note() {
    for dark in [false, true] {
        let mut rt = scene(dark, (780.0, 560.0));
        let source = rt.state.reader.sources.clone();
        assert!(rt.find("annotation-note-input").is_none());
        click(&mut rt, "annotation-open-mark-one");
        assert!(rt.find("annotation-note-input").is_some());
        assert_eq!(
            rt.elements()
                .iter()
                .filter(|e| e.key.as_deref() == Some("annotation-note-input") && !e.exiting)
                .count(),
            1
        );
        assert!(
            rt.find("annotation-note-cancel").is_none(),
            "the compact lens uses Escape, not an inline Cancel form"
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert!(rt.find("annotation-note-input").is_none());
        assert_eq!(rt.state.reader.sources, source);
    }
}
#[test]
fn contextual_toolbar_follows_native_selection_and_stays_inside_reader() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut rt = scene(dark, size);
            rt.update(|s, _| s.annotations.open = false);
            rt.frame(0.3);
            let source = rt.state.reader.sources.clone();
            assert!(rt.find("annotation-selection-toolbar").is_none());
            assert!(rt.find("annotation-actions").is_none());
            select_passage(&mut rt);
            assert!(rt.state.annotations.selection.is_some());
            let selected = rt
                .selected_text()
                .expect("native text selection remains copyable");
            let selection = rt.selection().unwrap();
            let piece = selection.texts().iter().find(|t| t.is_selected()).unwrap();
            let selected_rect = rt
                .text_range_anchor(piece.path(), piece.range())
                .unwrap()
                .rects[0];
            let toolbar = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("annotation-selection-toolbar"))
                .expect("selection has a contextual toolbar");
            let viewport = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("source-scroll-one"))
                .unwrap()
                .rect;
            let [x, y, w, h] = toolbar.rect;
            assert!(
                x >= viewport[0] - 0.5 && x + w <= viewport[0] + viewport[2] + 0.5,
                "toolbar {:?} within reader {:?}",
                toolbar.rect,
                viewport
            );
            assert!(y >= viewport[1] - 0.5 && y + h <= viewport[1] + viewport[3] + 0.5);
            assert!(
                (y + h - selected_rect[1]).abs() <= 75.0
                    || (y - selected_rect[1] - selected_rect[3]).abs() <= 75.0,
                "toolbar {:?} must follow passage {:?}",
                toolbar.rect,
                selected_rect
            );
            let (hx, hy) = rt.find("create-highlight").unwrap();
            rt.pointer_move(hx, hy);
            rt.frame(0.0);
            assert_eq!(rt.selected_text(), Some(selected.clone()));
            rt.pointer_down(hx, hy);
            assert_eq!(
                rt.selected_text(),
                Some(selected.clone()),
                "pressing the action must preserve native selection before acknowledgement"
            );
            rt.pointer_up(hx, hy);
            rt.frame(0.0);
            assert!(
                rt.selected_text().is_none(),
                "the successful demo acknowledgement finishes the selection"
            );
            assert!(
                rt.state
                    .annotations
                    .items
                    .iter()
                    .any(|item| item.anchor.quote == selected),
                "the saved highlight retains the selected passage"
            );
            assert_eq!(rt.state.reader.sources, source);
            rt.update(|_, tx| tx.clear_text_selection());
            rt.frame(0.0);
            rt.frame(0.0);
            assert!(rt.find("annotation-selection-toolbar").is_none());
        }
    }
}

#[test]
fn contextual_toolbar_waits_until_native_drag_finishes() {
    let mut rt = scene(false, (1120.0, 760.0));
    rt.update(|s, _| s.annotations.open = false);
    rt.frame(0.3);
    let path = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.text
                .as_deref()
                .is_some_and(|t| t.starts_with("Good ideas"))
        })
        .expect("first source paragraph text")
        .path;
    let first = rt.text_range_anchor(&path, 0..1).unwrap().rects[0];
    let last = rt.text_range_anchor(&path, 10..11).unwrap().rects[0];
    let (x, y) = (first[0] + 1.0, first[1] + first[3] * 0.5);
    let (end_x, end_y) = (last[0] + last[2] - 1.0, last[1] + last[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(end_x, end_y);
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.state.annotations.selection_dragging);
    assert!(rt.find("annotation-selection-toolbar").is_none());
    rt.pointer_up(end_x, end_y);
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(!rt.state.annotations.selection_dragging);
    assert!(rt.find("annotation-selection-toolbar").is_some());
    assert!(rt.selected_text().is_some());
}

#[test]
fn contextual_toolbar_never_appears_over_summary_or_cleaned_transcript() {
    let mut rt = scene(false, (1120.0, 760.0));
    rt.update(|s, _| s.annotations.open = false);
    rt.frame(0.3);
    select_passage(&mut rt);
    assert!(rt.find("annotation-selection-toolbar").is_some());
    rt.update(|s, _| s.ai.view = AiView::Summary);
    rt.frame(0.0);
    assert!(rt.find("annotation-selection-toolbar").is_none());
    rt.update(|s, _| {
        s.ai.view = AiView::Source;
        s.ai.show_cleaned = true;
        s.ai.cleaned_transcript = Some("A separate derivative".into());
    });
    rt.frame(0.0);
    assert!(rt.find("annotation-selection-toolbar").is_none());
}
