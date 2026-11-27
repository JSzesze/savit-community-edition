//! Notebook navigation reveals distant passages before opening attached editors.
use super::*;
use rune::{Env, Runtime};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.3);
    rt.frame(0.0);
}

fn scene(dark: bool, size: (f32, f32)) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    let quote = "A distant passage worth returning to";
    let raw = format!(
        "A paragraph at the beginning.\n\n{}\n\n{quote}.\n\nThe ending stays in view after navigation.",
        "A paragraph of context that keeps the passage far below the initial viewport.\n\n"
            .repeat(80)
    );
    let start = raw.find(quote).unwrap();
    state.reader.sources.get_mut("one").unwrap().1 = raw;
    state.annotations.items.truncate(1);
    let item = &mut state.annotations.items[0];
    item.anchor.start = start;
    item.anchor.end = start + quote.len();
    item.anchor.order = start;
    item.anchor.exact = quote.into();
    item.anchor.quote = quote.into();
    state.annotations.open = true;
    state.annotations.attached_open = false;
    state.annotations.composing = false;
    state.update_source();
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    settle(&mut rt);
    rt
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let e = element(rt, key);
    assert!(
        e.visible[2] > 0.0 && e.visible[3] > 0.0,
        "Notebook action is visible"
    );
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn notebook_add_and_edit_reveal_the_highlight_before_opening_its_editor() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1600.0, 900.0)] {
            for edit in [false, true] {
                let mut rt = scene(dark, size);
                let original = rt.state.reader.sources.clone();
                let width = element(&rt, "source-article").rect[2];
                let mark = element(&rt, "annotation-mark-one");
                assert!(
                    mark.visible[2] <= 0.0 || mark.visible[3] <= 0.0,
                    "fixture passage must begin offscreen"
                );
                if edit {
                    click(&mut rt, "note-menu-note-one");
                    rt.resolve_popup(Some("edit")).unwrap();
                    settle(&mut rt);
                    assert_eq!(
                        rt.state.annotations.editing_note.as_deref(),
                        Some("note-one")
                    );
                } else {
                    click(&mut rt, "annotation-open-mark-one");
                }
                let mark = element(&rt, "annotation-mark-one");
                assert!(
                    mark.visible[2] > 0.0 && mark.visible[3] > 0.0,
                    "Notebook action must reveal the passage, got {:?}",
                    mark.visible
                );
                let editor = element(&rt, "annotation-note-input");
                assert!(
                    editor.visible[2] > 0.0 && editor.visible[3] > 0.0,
                    "attached editor must be visible after Notebook navigation"
                );
                assert!(rt.state.annotations.attached_open && rt.state.annotations.open);
                assert!((element(&rt, "source-article").rect[2] - width).abs() < 0.5);
                assert_eq!(rt.state.reader.sources, original);
            }
        }
    }
}
