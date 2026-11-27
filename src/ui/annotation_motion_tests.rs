//! Native presentation tests for the shared passage actions/note lens.
use super::*;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

const STEP: f64 = 1.0 / 120.0;

fn scene(dark: bool, width: f32, reduced: bool, empty: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.selected = None;
    if empty {
        state.annotations.items.clear();
    }
    let mut rt = Runtime::new(state, view, (width, 900.0), Env::new(dark, 1.0));
    rt.set_system_reduced_motion(reduced);
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    frames(&mut rt, 40);
    rt
}
fn frames(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(STEP);
    }
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing active {key}"))
}
fn any_element(rt: &Runtime<State>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing interactive {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(0.0);
}
fn max_delta(a: [f32; 4], b: [f32; 4]) -> f32 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}
fn stable_source(rt: &Runtime<State>, article: [f32; 4], sources: [f32; 4]) {
    let current = element(rt, "source-article").rect;
    assert!((current[0] - article[0]).abs() <= 0.5);
    assert!((current[2] - article[2]).abs() <= 0.5);
    assert_eq!(element(rt, "sources-pane").rect, sources);
    assert!(
        !rt.state.annotations.open,
        "the contextual lens does not own Notebook"
    );
}
fn select_passage(rt: &mut Runtime<State>) {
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
    rt.update(|_, tx| tx.select_text(&paragraph.path, 0..10));
    rt.frame(0.0);
    rt.frame(0.0);
    assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
}
fn assert_one_lens(rt: &Runtime<State>) {
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| { e.key.as_deref() == Some("passage-lens") && !e.exiting })
            .count(),
        1,
        "rapid changes must not duplicate the active lens"
    );
}

#[test]
fn passage_actions_morph_into_focused_note_without_a_first_frame_size_jump() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width, false, false);
            let source = rt.state.reader.sources.clone();
            let article = element(&rt, "source-article").rect;
            let sources = element(&rt, "sources-pane").rect;
            click(&mut rt, "annotation-mark-one");
            frames(&mut rt, 36);
            let actions = element(&rt, "passage-lens");
            assert!(max_delta(actions.rect, actions.target) <= 0.5);
            click(&mut rt, "selection-add-note");
            let first = element(&rt, "passage-lens");
            assert_eq!(
                first.path, actions.path,
                "actions and note share native identity"
            );
            assert!(
                (first.rect[2] - actions.rect[2]).abs() <= 0.5,
                "width cannot jump on the commit frame"
            );
            assert!(
                (first.rect[3] - actions.rect[3]).abs() <= 0.5,
                "height cannot jump on the commit frame"
            );
            assert!(
                max_delta(first.target, actions.rect) > 1.0,
                "fixture must exercise a real size change"
            );
            assert!(
                element(&rt, "annotation-note-input").focused,
                "focus must not wait for the spring"
            );
            let old_draft = rt.state.annotations.draft.text.clone();
            key(&mut rt, Key::Text(" Immediate.".into()), Mods::default());
            assert_eq!(
                rt.state.annotations.draft.text,
                format!("{old_draft} Immediate.")
            );
            let mut previous = element(&rt, "passage-lens").rect;
            let mut intermediate = false;
            for _ in 0..36 {
                rt.frame(STEP);
                let lens = element(&rt, "passage-lens");
                assert_eq!(lens.path, actions.path);
                assert!(
                    max_delta(lens.rect, previous) < 50.0,
                    "120fps lens motion must not teleport: {previous:?} -> {:?}",
                    lens.rect
                );
                intermediate |= max_delta(lens.rect, first.rect) > 0.5
                    && max_delta(lens.rect, lens.target) > 0.5;
                previous = lens.rect;
                stable_source(&rt, article, sources);
            }
            assert!(intermediate, "native geometry must actually interpolate");
            let settled = element(&rt, "passage-lens");
            assert!(
                max_delta(settled.rect, settled.target) <= 0.5,
                "lens should settle within300ms: {:?} -> {:?}",
                settled.rect,
                settled.target
            );
            assert_one_lens(&rt);
            assert_eq!(rt.state.reader.sources, source);
        }
    }
}

#[test]
fn reduce_motion_snaps_the_shared_lens_while_note_input_remains_immediate() {
    for width in [780.0, 1600.0] {
        let mut rt = scene(false, width, true, false);
        click(&mut rt, "annotation-mark-one");
        frames(&mut rt, 24);
        let path = element(&rt, "passage-lens").path;
        click(&mut rt, "selection-add-note");
        let lens = element(&rt, "passage-lens");
        assert_eq!(lens.path, path);
        assert!(
            max_delta(lens.rect, lens.target) < 0.01,
            "Reduce Motion snaps layout: {:?} -> {:?}",
            lens.rect,
            lens.target,
        );
        assert!(element(&rt, "annotation-note-input").focused);
        key(
            &mut rt,
            Key::Enter,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert!(rt.state.annotations.draft.text.ends_with('\n'));
        let lens = element(&rt, "passage-lens");
        assert!(max_delta(lens.rect, lens.target) < 0.01);
    }
}

#[test]
fn multiline_editing_is_immediate_while_the_lens_height_glides() {
    let mut rt = scene(true, 1600.0, false, true);
    select_passage(&mut rt);
    frames(&mut rt, 36);
    click(&mut rt, "selection-add-note");
    frames(&mut rt, 36);
    key(&mut rt, Key::Text("First line".into()), Mods::default());
    frames(&mut rt, 36);
    let before = element(&rt, "passage-lens");
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    key(
        &mut rt,
        Key::Text("Second line\nThird line\nFourth line".into()),
        Mods::default(),
    );
    assert_eq!(
        rt.state.annotations.draft.text,
        "First line\nSecond line\nThird line\nFourth line"
    );
    let first = element(&rt, "passage-lens");
    assert_eq!(first.path, before.path);
    assert!(
        (first.rect[3] - before.rect[3]).abs() <= 0.5,
        "textarea updates must not jump the outer surface"
    );
    assert!(first.target[3] > before.rect[3] + 20.0);
    rt.frame(STEP);
    let middle = element(&rt, "passage-lens");
    assert!(middle.rect[3] > first.rect[3] && middle.rect[3] < middle.target[3]);
    frames(&mut rt, 35);
    let settled = element(&rt, "passage-lens");
    assert!(max_delta(settled.rect, settled.target) <= 0.5);
    assert!(element(&rt, "annotation-note-input").focused);
    assert!(element(&rt, "attached-note-editor").rect[3] <= 168.5);
}

#[test]
fn pointer_keep_fades_the_lens_and_enters_a_native_margin_note_but_escape_dismisses() {
    let mut rt = scene(false, 1600.0, false, true);
    let source = rt.state.reader.sources.clone();
    select_passage(&mut rt);
    frames(&mut rt, 36);
    click(&mut rt, "selection-add-note");
    frames(&mut rt, 36);
    key(
        &mut rt,
        Key::Text("A saved margin thought.".into()),
        Mods::default(),
    );
    frames(&mut rt, 36);
    click(&mut rt, "annotation-note-save");
    let id = rt
        .state
        .annotations
        .items
        .iter()
        .find(|a| a.anchor.quote == "Good ideas")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        rt.state
            .annotations
            .items
            .iter()
            .find(|a| a.id == id)
            .unwrap()
            .notes[0]
            .text,
        "A saved margin thought."
    );
    assert!(
        rt.find("passage-lens").is_none(),
        "a departing lens must not intercept input"
    );
    rt.frame(STEP);
    let leaving = any_element(&rt, "passage-lens").expect("Save retains a short native exit");
    assert!(leaving.exiting && leaving.opacity > 0.0 && leaving.opacity < 1.0);
    let margin = element(&rt, &format!("margin-note-{id}"));
    assert!(
        margin.opacity > 0.0 && margin.opacity < 1.0,
        "saved notes should enter with native presence"
    );
    frames(&mut rt, 24);
    assert!(
        any_element(&rt, "passage-lens").is_none(),
        "the short exit finishes within200ms"
    );
    assert!((element(&rt, &format!("margin-note-{id}")).opacity - 1.0).abs() < 0.002);
    click(&mut rt, &format!("annotation-{id}"));
    frames(&mut rt, 36);
    click(&mut rt, "selection-add-note");
    frames(&mut rt, 36);
    key(&mut rt, Key::Text(" Draft only.".into()), Mods::default());
    let draft = rt.state.annotations.draft.text.clone();
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        any_element(&rt, "passage-lens").is_none(),
        "Escape is an immediate dismissal"
    );
    assert_eq!(rt.state.annotations.draft.text, draft);
    assert_eq!(
        rt.state
            .annotations
            .items
            .iter()
            .find(|a| a.id == id)
            .unwrap()
            .notes[0]
            .text,
        "A saved margin thought."
    );
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn rapid_reopening_keeps_one_lens_and_preserves_native_source_copy() {
    let mut rt = scene(true, 1600.0, false, true);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    select_passage(&mut rt);
    rt.frame(STEP);
    assert_one_lens(&rt);
    click(&mut rt, "selection-add-note");
    rt.frame(STEP);
    key(&mut rt, Key::Escape, Mods::default());
    select_passage(&mut rt);
    rt.frame(STEP);
    assert_one_lens(&rt);
    let actions_path = element(&rt, "passage-lens").path;
    key(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("Good ideas")
    );
    click(&mut rt, "selection-add-note");
    rt.frame(STEP);
    assert_one_lens(&rt);
    assert_eq!(element(&rt, "passage-lens").path, actions_path);
    key(&mut rt, Key::Escape, Mods::default());
    select_passage(&mut rt);
    frames(&mut rt, 36);
    assert_one_lens(&rt);
    assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
    assert!(rt.state.annotations.items.is_empty());
}

#[test]
fn reopening_during_save_exit_revives_the_same_native_lens_without_duplicates() {
    let mut rt = scene(true, 1600.0, false, false);
    click(&mut rt, "annotation-mark-one");
    frames(&mut rt, 36);
    click(&mut rt, "selection-add-note");
    frames(&mut rt, 36);
    let path = element(&rt, "passage-lens").path;
    key(&mut rt, Key::Text(" Kept.".into()), Mods::default());
    click(&mut rt, "annotation-note-save");
    rt.frame(STEP);
    let leaving = any_element(&rt, "passage-lens").unwrap();
    assert!(leaving.exiting && leaving.opacity > 0.0 && leaving.opacity < 1.0);
    click(&mut rt, "annotation-mark-one");
    let revived = element(&rt, "passage-lens");
    assert_eq!(revived.path, path);
    assert!(
        (revived.opacity - leaving.opacity).abs() < 0.001,
        "reversing an exit starts at the presented opacity"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("passage-lens"))
            .count(),
        1,
        "revival replaces the exit rather than stacking another surface"
    );
    frames(&mut rt, 36);
    assert_one_lens(&rt);
    assert!((element(&rt, "passage-lens").opacity - 1.0).abs() < 0.002);
    assert!(rt.find("annotation-selection-toolbar").is_some());
    assert!(rt.find("annotation-note-input").is_none());
}

#[test]
fn keyboard_return_keeps_the_note_and_dismisses_without_waiting_for_motion() {
    let mut rt = scene(false, 1600.0, false, true);
    let source = rt.state.reader.sources.clone();
    select_passage(&mut rt);
    frames(&mut rt, 36);
    click(&mut rt, "selection-add-note");
    frames(&mut rt, 36);
    key(
        &mut rt,
        Key::Text("Kept with Return.".into()),
        Mods::default(),
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(!rt.state.annotations.attached_open);
    assert!(
        any_element(&rt, "passage-lens").is_none(),
        "keyboard Return dismisses immediately rather than waiting for a pointer exit fade"
    );
    let saved = rt
        .state
        .annotations
        .items
        .iter()
        .find(|a| a.anchor.quote == "Good ideas")
        .unwrap();
    assert_eq!(saved.notes[0].text, "Kept with Return.");
    assert_eq!(rt.state.reader.sources, source);
}
