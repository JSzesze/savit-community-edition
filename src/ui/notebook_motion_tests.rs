//! Notebook uses native presence without taking the source's layout space.
use super::*;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

const STEP: f64 = 1.0 / 120.0;
fn scene(dark: bool, width: f32, reduced: bool, open: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = open;
    state.annotations.attached_open = false;
    state.annotations.composing = false;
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
fn any(rt: &Runtime<State>, key: &str) -> Option<ElementInfo> {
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
fn stable_reader(rt: &Runtime<State>, source: [f32; 4], sources: [f32; 4]) {
    assert_eq!(
        element(rt, "source-article").rect,
        source,
        "Notebook must not reflow the published source"
    );
    assert_eq!(
        element(rt, "sources-pane").rect,
        sources,
        "Notebook must not replace the source list"
    );
}
#[test]
fn notebook_pointer_open_close_and_reversal_keep_one_native_panel_and_stable_source() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width, false, false);
            let cached = rt.state.reader.sources.clone();
            let source = element(&rt, "source-article").rect;
            let sources = element(&rt, "sources-pane").rect;
            click(&mut rt, "notes-toggle");
            rt.frame(STEP);
            let opening = element(&rt, "annotations-sidebar");
            assert!(
                opening.opacity > 0.0 && opening.opacity < 1.0,
                "pointer opening has native presence"
            );
            assert!(opening.visible[2] > 0.0 && opening.visible[3] > 0.0);
            let path = opening.path;
            for _ in 0..40 {
                rt.frame(STEP);
                stable_reader(&rt, source, sources);
            }
            assert!((element(&rt, "annotations-sidebar").opacity - 1.0).abs() < 0.002);
            if width == 1600.0 {
                assert!(
                    element(&rt, "annotation-margin").opacity < 0.002,
                    "Notebook replaces the margin presentation without changing its layout slot"
                );
            }
            click(&mut rt, "notes-close");
            rt.frame(STEP);
            let leaving =
                any(&rt, "annotations-sidebar").expect("native panel exit is retained briefly");
            assert!(leaving.exiting && leaving.opacity > 0.0 && leaving.opacity < 1.0);
            assert!(
                rt.find("notes-close").is_none(),
                "outgoing panel never intercepts input"
            );
            stable_reader(&rt, source, sources);
            click(&mut rt, "notes-toggle");
            rt.frame(STEP);
            assert_eq!(
                element(&rt, "annotations-sidebar").path,
                path,
                "rapid reversal revives the same native identity"
            );
            assert_eq!(
                rt.elements()
                    .iter()
                    .filter(|e| e.key.as_deref() == Some("annotations-sidebar") && !e.exiting)
                    .count(),
                1
            );
            for _ in 0..40 {
                rt.frame(STEP);
                stable_reader(&rt, source, sources);
            }
            assert!((element(&rt, "annotations-sidebar").opacity - 1.0).abs() < 0.002);
            assert_eq!(rt.state.reader.sources, cached);
            assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
            assert_eq!(
                rt.state.annotations.items[0].notes[0].text,
                "This connects capture with review. Keep the original passage available."
            );
        }
    }
}
#[test]
fn notebook_keyboard_and_reduce_motion_are_immediate_and_escape_restores_toolbar_focus() {
    for reduced in [false, true] {
        let mut rt = scene(false, 1280.0, reduced, false);
        let source = element(&rt, "source-article").rect;
        let sources = element(&rt, "sources-pane").rect;
        if reduced {
            click(&mut rt, "notes-toggle");
        } else {
            rt.update(|_, tx| tx.focus("notes-toggle", true));
            rt.frame(0.0);
            rt.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::default(),
            });
            rt.frame(0.0);
        }
        assert!(rt.state.annotations.open);
        let panel = element(&rt, "annotations-sidebar");
        assert_eq!(panel.rect, panel.target);
        if !reduced {
            assert_eq!(
                panel.opacity, 1.0,
                "keyboard does not wait for a pointer transition"
            );
        }
        stable_reader(&rt, source, sources);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert!(!rt.state.annotations.open);
        assert!(
            any(&rt, "annotations-sidebar").is_none(),
            "Escape dismisses immediately"
        );
        assert!(element(&rt, "notes-toggle").focused);
        stable_reader(&rt, source, sources);
    }
}
#[test]
fn notebook_first_paint_is_still_and_its_reading_cards_use_the_shared_surface() {
    for dark in [false, true] {
        let mut rt = scene(dark, 1280.0, false, true);
        let initial = element(&rt, "annotations-sidebar");
        let card = element(&rt, "annotation-card-mark-one");
        assert_eq!(initial.opacity, 1.0);
        assert_eq!(initial.rect, initial.target);
        assert!(
            card.fill.a > 0.0,
            "saved entries have a distinct inset surface"
        );
        assert!(card.radius > 0.0);
        for _ in 0..24 {
            rt.frame(STEP);
            assert_eq!(element(&rt, "annotations-sidebar").rect, initial.rect);
        }
        assert!(rt.find("annotation-open-mark-one").is_some());
    }
}
