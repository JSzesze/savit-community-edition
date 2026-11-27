//! Gloss-style note editing stays in the contextual lens; the margin holds saved text.
use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.3);
    rt.frame(0.0);
}
fn configured_scene(
    dark: bool,
    size: (f32, f32),
    configure: impl FnOnce(&mut State),
) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.selected = None;
    configure(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    settle(&mut rt);
    rt
}
fn scene(dark: bool, size: (f32, f32)) -> Runtime<State> {
    configured_scene(dark, size, |_| {})
}
fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| (e.key.as_deref() == Some(key) || e.path.ends_with(key)) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}
fn key_with(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}
fn key(rt: &mut Runtime<State>, value: Key) {
    key_with(rt, value, Mods::default());
}
fn select_passage(rt: &mut Runtime<State>) {
    let path = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("source-markdown/")
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("Good ideas"))
        })
        .unwrap()
        .path;
    rt.update(|_, tx| tx.select_text(&path, 0..10));
    settle(rt);
    assert_eq!(
        rt.selected_text().as_deref(),
        Some("Good ideas"),
        "native Copy must retain the source selection"
    );
    assert!(rt.find("selection-add-note").is_some());
}
fn assert_reading_geometry(rt: &Runtime<State>, article: [f32; 4], sources: [f32; 4]) {
    let current = rect(rt, "source-article");
    assert!(
        (current[0] - article[0]).abs() <= 0.5,
        "opening notes must not move the article horizontally"
    );
    assert!(
        (current[2] - article[2]).abs() <= 0.5,
        "opening notes must not resize the article"
    );
    assert_eq!(
        rect(rt, "sources-pane"),
        sources,
        "notes must leave the source list in place"
    );
    assert!(
        !rt.state.annotations.open,
        "contextual notes must not open Notebook"
    );
}
fn assert_composer_in_viewport(rt: &Runtime<State>) {
    let card = rect(rt, "attached-note-card");
    let viewport = rect(rt, "source-scroll-one");
    assert!(
        card[0] >= viewport[0] - 0.5 && card[0] + card[2] <= viewport[0] + viewport[2] + 0.5,
        "composer {card:?} must fit reader {viewport:?}"
    );
    assert!(
        card[1] >= viewport[1] - 0.5 && card[1] + card[3] <= viewport[1] + viewport[3] + 0.5,
        "composer {card:?} must fit reader {viewport:?}"
    );
    let editor = rect(rt, "attached-note-editor");
    assert!(
        editor[3] <= 168.5,
        "the textarea viewport must stop growing at168px: {editor:?}"
    );
    let input = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("annotation-note-input") && !e.exiting)
        .unwrap();
    assert!(
        input.visible[2] >= input.rect[2] - 1.0
            && input.visible[3] > 0.0
            && input.visible[3] <= 168.5,
        "the note input must be visible inside its scrolling textarea viewport"
    );
    let check = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("annotation-note-save") && !e.exiting)
        .unwrap();
    assert!(
        check.visible[2] >= check.rect[2] - 1.0 && check.visible[3] >= check.rect[3] - 1.0,
        "the Keep check must remain reachable: {:?} vs {:?}",
        check.rect,
        check.visible
    );
}
fn new_saved_note(rt: &Runtime<State>) -> &crate::client::Annotation {
    rt.state
        .annotations
        .items
        .iter()
        .find(|a| a.anchor.quote == "Good ideas")
        .expect("saved selection note")
}

#[test]
fn selection_to_note_uses_a_contextual_editor_then_commits_and_closes() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1120.0, 760.0), (1600.0, 900.0)] {
            let mut rt = configured_scene(dark, size, |s| s.annotations.items.clear());
            let source = rt.state.reader.sources.clone();
            let article = rect(&rt, "source-article");
            let sources = rect(&rt, "sources-pane");
            select_passage(&mut rt);
            let actions = rect(&rt, "annotation-selection-toolbar");
            assert!(actions[2] <= 280.0 && actions[3] <= 38.5);
            click(&mut rt, "selection-add-note");
            assert!(rt.state.annotations.composing);
            assert!(
                rt.state.annotations.items.is_empty(),
                "opening Note must not persist an empty highlight"
            );
            assert!(rt.find("annotation-selection-toolbar").is_none());
            assert_composer_in_viewport(&rt);
            let composer = rect(&rt, "attached-note-card");
            assert!(
                (composer[0] - actions[0]).abs() <= 80.0,
                "the editor must stay with the selection lens, not move into the margin"
            );
            assert_reading_geometry(&rt, article, sources);
            key(
                &mut rt,
                Key::Text("A thought attached to this passage.".into()),
            );
            assert_eq!(
                rt.state.annotations.draft.text, "A thought attached to this passage.",
                "Note must focus its editor immediately"
            );
            assert!(
                rt.state.annotations.items.is_empty(),
                "typing is still an uncommitted draft"
            );
            key(&mut rt, Key::Enter);
            assert!(
                rt.find("annotation-note-input").is_none(),
                "Enter keeps the note and closes the lens"
            );
            assert!(!rt.state.annotations.attached_open);
            let item = new_saved_note(&rt);
            assert_eq!(item.notes[0].text, "A thought attached to this passage.");
            let id = item.id.clone();
            assert_reading_geometry(&rt, article, sources);
            click(&mut rt, &format!("annotation-{id}"));
            assert!(
                rt.find("annotation-selection-toolbar").is_some(),
                "a source highlight first opens its actions"
            );
            assert!(rt.find("annotation-note-input").is_none());
            click(&mut rt, "selection-add-note");
            assert_eq!(
                rt.state.annotations.draft.text,
                "A thought attached to this passage."
            );
            assert!(rt.find("annotation-note-input").is_some());
            assert_reading_geometry(&rt, article, sources);
            assert_eq!(rt.state.reader.sources, source);
        }
    }
}

#[test]
fn margin_note_is_plain_saved_text_and_click_opens_a_focused_prefilled_lens() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1600.0, 900.0));
        let source = rt.state.reader.sources.clone();
        let article = rect(&rt, "source-article");
        let sources = rect(&rt, "sources-pane");
        let note = rt.state.annotations.items[0].notes[0].text.clone();
        let margin = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("margin-note-mark-one"))
            .unwrap();
        let texts: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.path.starts_with(&margin.path))
            .filter_map(|e| e.text)
            .collect();
        assert!(texts.iter().any(|text| text == &note));
        assert!(
            !texts.iter().any(|text| text == "Note"
                || text == "1 note"
                || text.contains("a sentence in an article")),
            "saved margin notes contain the thought, without a card header or repeated quote"
        );
        click(&mut rt, "margin-note-mark-one");
        assert_eq!(rt.state.annotations.draft.text, note);
        assert!(rt.find("annotation-note-input").is_some());
        assert_composer_in_viewport(&rt);
        key(&mut rt, Key::Text(" Revisited.".into()));
        assert_eq!(
            rt.state.annotations.draft.text,
            format!("{note} Revisited.")
        );
        click(&mut rt, "annotation-note-save");
        assert!(
            rt.find("annotation-note-input").is_none(),
            "the check action keeps the edit and closes"
        );
        assert_eq!(
            rt.state.annotations.items[0].notes[0].text,
            format!("{note} Revisited.")
        );
        assert_reading_geometry(&rt, article, sources);
        assert_eq!(rt.state.reader.sources, source);
    }
}

#[test]
fn shift_enter_inserts_a_newline_while_clicking_away_keeps_the_draft() {
    let mut rt = configured_scene(false, (1120.0, 760.0), |s| s.annotations.items.clear());
    let source = rt.state.reader.sources.clone();
    select_passage(&mut rt);
    click(&mut rt, "selection-add-note");
    key(&mut rt, Key::Text("First line".into()));
    key_with(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    assert!(rt.find("annotation-note-input").is_some());
    assert_eq!(rt.state.annotations.draft.text, "First line\n");
    key(&mut rt, Key::Text("Second line".into()));
    assert!(rt.state.annotations.items.is_empty());
    click(&mut rt, "source-metadata");
    assert!(rt.find("annotation-note-input").is_none());
    assert_eq!(new_saved_note(&rt).notes[0].text, "First line\nSecond line");
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn empty_new_notes_do_not_create_annotations_and_empty_existing_notes_leave_the_highlight() {
    let mut rt = configured_scene(false, (1120.0, 760.0), |s| s.annotations.items.clear());
    select_passage(&mut rt);
    click(&mut rt, "selection-add-note");
    key(&mut rt, Key::Enter);
    assert!(rt.state.annotations.items.is_empty());
    assert!(rt.find("annotation-note-input").is_none());
    select_passage(&mut rt);
    click(&mut rt, "selection-add-note");
    click(&mut rt, "source-metadata");
    assert!(
        rt.state.annotations.items.is_empty(),
        "click-away from an empty draft must not create an empty highlight"
    );

    let mut rt = scene(true, (1600.0, 900.0));
    let source = rt.state.reader.sources.clone();
    let count = rt.state.annotations.items.len();
    click(&mut rt, "margin-note-mark-one");
    key_with(
        &mut rt,
        Key::Command('a'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    key(&mut rt, Key::Backspace);
    assert!(rt.state.annotations.draft.text.is_empty());
    key(&mut rt, Key::Enter);
    let item = rt
        .state
        .annotations
        .items
        .iter()
        .find(|a| a.id == "mark-one")
        .unwrap();
    assert!(
        item.notes.is_empty(),
        "an empty existing note deletes only the note"
    );
    assert_eq!(
        rt.state.annotations.items.len(),
        count,
        "the original highlight must remain"
    );
    assert!(rt.find("annotation-mark-one").is_some());
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn escape_dismisses_without_committing_and_preserves_the_internal_draft() {
    for dark in [false, true] {
        let mut rt = scene(dark, (780.0, 560.0));
        let source = rt.state.reader.sources.clone();
        let saved = rt.state.annotations.items[0].notes[0].text.clone();
        click(&mut rt, "annotation-mark-one");
        assert!(rt.find("annotation-selection-toolbar").is_some());
        click(&mut rt, "selection-add-note");
        key(&mut rt, Key::Text(" Keep this unsaved thought.".into()));
        let draft = rt.state.annotations.draft.text.clone();
        key(&mut rt, Key::Escape);
        assert!(rt.find("annotation-note-input").is_none());
        assert_eq!(rt.state.annotations.draft.text, draft);
        assert_eq!(rt.state.annotations.items[0].notes[0].text, saved);
        assert!(!rt.state.annotations.open);
        assert_eq!(rt.state.reader.sources, source);
    }
}

#[test]
fn an_offline_note_keeps_an_editable_draft_but_cannot_save() {
    let mut rt = scene(true, (1120.0, 760.0));
    let source = rt.state.reader.sources.clone();
    let saved = rt.state.annotations.items[0].notes[0].text.clone();
    rt.update(|s, _| s.annotations.offline = true);
    settle(&mut rt);
    click(&mut rt, "annotation-mark-one");
    click(&mut rt, "selection-add-note");
    assert!(rt.find("annotation-note-input").is_some());
    key(&mut rt, Key::Text(" Must not change offline.".into()));
    click(&mut rt, "annotation-note-save");
    assert_eq!(rt.state.annotations.items[0].notes[0].text, saved);
    assert_eq!(
        rt.state.annotations.draft.text,
        format!("{saved} Must not change offline.")
    );
    assert!(
        rt.find("annotation-note-input").is_some(),
        "a failed/offline save must retain the draft lens"
    );
    assert!(!rt.state.annotations.busy);
    assert!(!rt.state.annotations.open);
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn a_note_lens_near_the_viewport_bottom_is_reachable_without_scrolling_the_source() {
    const PHRASE: &str = "A passage worth remembering near the bottom.";
    for size in [(780.0, 560.0), (1600.0, 760.0)] {
        let mut rt = configured_scene(false, size, |state| {
            state.annotations.items.clear();
            let raw = format!(
                "{}\n\n{PHRASE}\n\n{}",
                "A longer paragraph keeps the original source scrollable.\n\n".repeat(80),
                "More source remains below this selected passage.\n\n".repeat(12)
            );
            state.reader.sources.get_mut("one").unwrap().1 = raw;
            state.update_source();
        });
        let passage = rt
            .elements()
            .into_iter()
            .find(|e| e.path.contains("source-markdown/") && e.text.as_deref() == Some(PHRASE))
            .unwrap();
        let viewport = rect(&rt, "source-scroll-one");
        let desired_offset = passage.rect[1] - viewport[1] - viewport[3] + 90.0;
        rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, desired_offset));
        settle(&mut rt);
        rt.update(|_, tx| tx.select_all_text(&passage.path));
        settle(&mut rt);
        let before = rt
            .text_range_anchor(&passage.path, 0..PHRASE.len())
            .unwrap()
            .rects[0];
        let offset = rt.state.reader.scroll.get();
        click(&mut rt, "selection-add-note");
        assert_composer_in_viewport(&rt);
        let after = rt
            .text_range_anchor(&passage.path, 0..PHRASE.len())
            .unwrap()
            .rects[0];
        assert!((after[1] - before[1]).abs() <= 1.0);
        assert!((rt.state.reader.scroll.get()[1] - offset[1]).abs() <= 1.0);
    }
}

#[test]
fn dragging_a_new_source_selection_keeps_the_old_note_without_consuming_the_drag() {
    let mut rt = scene(false, (1600.0, 900.0));
    let source = rt.state.reader.sources.clone();
    let old = rt.state.annotations.items[0].notes[0].text.clone();
    click(&mut rt, "margin-note-note-one");
    key(&mut rt, Key::Text(" Revised.".into()));
    assert_eq!(rt.state.annotations.draft.text, format!("{old} Revised."));
    let paragraph = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("source-markdown/")
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("Good ideas"))
        })
        .unwrap();
    let first = rt.text_range_anchor(&paragraph.path, 0..1).unwrap().rects[0];
    let last = rt.text_range_anchor(&paragraph.path, 20..21).unwrap().rects[0];
    let a = (first[0] + 0.1, first[1] + first[3] * 0.5);
    let b = (last[0] + last[2] - 0.1, last[1] + last[3] * 0.5);
    rt.pointer_move(a.0, a.1);
    rt.pointer_down(a.0, a.1);
    rt.pointer_move(b.0, b.1);
    rt.frame(0.0);
    rt.pointer_up(b.0, b.1);
    settle(&mut rt);
    assert_eq!(
        rt.state.annotations.items[0].notes[0].text,
        format!("{old} Revised.")
    );
    assert!(!rt.state.annotations.attached_open);
    assert_eq!(
        rt.selected_text().as_deref(),
        Some(&paragraph.text.as_ref().unwrap()[..21]),
        "the outside-click observer must not consume or clear the new native drag"
    );
    assert!(rt.state.annotations.selection.is_some());
    assert!(rt.find("annotation-selection-toolbar").is_some());
    assert!(!rt.state.annotations.open);
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn growing_a_note_lens_near_the_reader_top_never_covers_the_app_toolbar() {
    const PHRASE: &str = "A passage near the reader top.";
    let mut rt = configured_scene(false, (1120.0, 760.0), |state| {
        state.annotations.items.clear();
        state.reader.sources.get_mut("one").unwrap().1 = format!(
            "{}\n\n{PHRASE}\n\n{}",
            "Scrollable source before the selected passage.\n\n".repeat(50),
            "The rest of the original remains below.\n\n".repeat(20)
        );
        state.update_source();
    });
    let passage = rt
        .elements()
        .into_iter()
        .find(|e| e.path.contains("source-markdown/") && e.text.as_deref() == Some(PHRASE))
        .unwrap();
    let viewport = rect(&rt, "source-scroll-one");
    let offset = passage.rect[1] - viewport[1] - 100.0;
    rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, offset));
    settle(&mut rt);
    rt.update(|_, tx| tx.select_all_text(&passage.path));
    settle(&mut rt);
    click(&mut rt, "selection-add-note");
    assert_composer_in_viewport(&rt);
    key(
        &mut rt,
        Key::Text("First line\nSecond line\nThird line".into()),
    );
    assert_composer_in_viewport(&rt);
    let source_offset = rt.state.reader.scroll.get();
    key(&mut rt, Key::Text("\nAdditional note detail".repeat(30)));
    assert_composer_in_viewport(&rt);
    assert!(
        rect(&rt, "attached-note-editor")[3] >= 150.0,
        "fixture must exercise the textarea height cap"
    );
    assert!(
        (rt.state.reader.scroll.get()[1] - source_offset[1]).abs() <= 1.0,
        "growing the note must not scroll the original source"
    );
}

#[test]
fn dragging_from_an_empty_new_note_creates_nothing_and_keeps_the_new_selection() {
    let mut rt = configured_scene(false, (1120.0, 760.0), |state| {
        state.annotations.items.clear();
    });
    let source = rt.state.reader.sources.clone();
    select_passage(&mut rt);
    click(&mut rt, "selection-add-note");
    assert!(rt.find("annotation-note-input").is_some());
    assert!(rt.state.annotations.draft.text.is_empty());
    assert!(rt.state.annotations.items.is_empty());
    let paragraph = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("source-markdown/")
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("Good ideas"))
        })
        .unwrap();
    let first = rt.text_range_anchor(&paragraph.path, 0..1).unwrap().rects[0];
    let last = rt.text_range_anchor(&paragraph.path, 20..21).unwrap().rects[0];
    let a = (first[0] + 0.1, first[1] + first[3] * 0.5);
    let b = (last[0] + last[2] - 0.1, last[1] + last[3] * 0.5);
    rt.pointer_move(a.0, a.1);
    rt.pointer_down(a.0, a.1);
    rt.pointer_move(b.0, b.1);
    rt.frame(0.0);
    rt.pointer_up(b.0, b.1);
    settle(&mut rt);
    assert!(
        rt.state.annotations.items.is_empty(),
        "click-away from an empty new note must not persist a highlight or note"
    );
    assert!(!rt.state.annotations.busy);
    assert!(!rt.state.annotations.attached_open);
    assert_eq!(
        rt.selected_text().as_deref(),
        Some(&paragraph.text.as_ref().unwrap()[..21]),
        "discarding the empty draft must not clear the new native drag"
    );
    assert!(rt.state.annotations.selection.is_some());
    assert!(rt.find("annotation-selection-toolbar").is_some());
    assert!(!rt.state.annotations.open);
    assert_eq!(rt.state.reader.sources, source);
}
