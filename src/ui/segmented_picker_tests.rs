use super::*;
use crate::reader_settings::ReadingWidth;
use rune::{Cx, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

fn picker(state: &State, cx: &mut Cx<State>) -> El {
    let theme = ResolvedTheme::get(state.appearance.settings, cx.system_dark());
    rune::col()
        .w_full()
        .h_full()
        .padding(16.0)
        .child(super::segmented_picker::build(
            "picker",
            "Reading width",
            &["Narrow", "Default", "Wide"],
            ReadingWidth::ALL
                .iter()
                .position(|v| *v == state.appearance.reader.width),
            theme,
            |s, index, _| s.appearance.reader.width = ReadingWidth::ALL[index],
        ))
}
fn scene(dark: bool) -> Runtime<State> {
    let mut state = State::default();
    state.appearance.reader.width = ReadingWidth::Narrow;
    let mut rt = Runtime::new(state, picker, (320.0, 120.0), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap()
}
fn click(rt: &mut Runtime<State>, index: usize) {
    let (x, y) = rt.find(&format!("picker-seg-{index}")).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn smooth_picker_glides_and_reverses_the_same_thumb_without_bounce() {
    for dark in [false, true] {
        let mut rt = scene(dark);
        let before = element(&rt, "picker-thumb");
        let target = element(&rt, "picker-seg-2").rect[0];
        click(&mut rt, 2);
        assert_eq!(rt.state.appearance.reader.width, ReadingWidth::Wide);
        assert!((element(&rt, "picker-thumb").rect[0] - before.rect[0]).abs() < 0.5);
        for _ in 0..8 {
            rt.frame(1.0 / 120.0);
        }
        let middle = element(&rt, "picker-thumb");
        assert_eq!(middle.path, before.path);
        assert!(middle.rect[0] > before.rect[0] + 0.5 && middle.rect[0] < target - 0.5);
        click(&mut rt, 0);
        assert!((element(&rt, "picker-thumb").rect[0] - middle.rect[0]).abs() < 0.5);
        for _ in 0..72 {
            rt.frame(1.0 / 120.0);
            assert!(element(&rt, "picker-thumb").rect[0] >= before.rect[0] - 0.5);
        }
        assert!((element(&rt, "picker-thumb").rect[0] - before.rect[0]).abs() < 0.5);
    }
}

#[test]
fn picker_arrows_keep_selection_and_native_focus_together() {
    let mut rt = scene(false);
    rt.update(|_, tx| tx.focus("picker-seg-0", true));
    rt.frame(0.0);
    for (key, width, index) in [
        (Key::Right, ReadingWidth::Standard, 1),
        (Key::End, ReadingWidth::Wide, 2),
        (Key::Home, ReadingWidth::Narrow, 0),
    ] {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.appearance.reader.width, width);
        assert!(element(&rt, &format!("picker-seg-{index}")).focused);
    }
}

#[test]
fn reduced_motion_updates_the_picker_without_thumb_travel() {
    let mut rt = scene(false);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    click(&mut rt, 2);
    assert_eq!(rt.state.appearance.reader.width, ReadingWidth::Wide);
    assert!(
        (element(&rt, "picker-thumb").rect[0] - element(&rt, "picker-seg-2").rect[0]).abs() < 0.5
    );
}
