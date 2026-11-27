//! Cross-mode recording behavior: clocks, browsing ownership and reachable transport.
use super::*;
use rune::{App, AppSpec, ElementInfo, Env, Runtime, WheelEvent};

const STEP: f64 = 1.0 / 60.0;

fn app_state() -> crate::State {
    let mut state = crate::State::default();
    crate::scenes::library_scene(&mut state);
    state
}

fn advance<S: 'static>(rt: &mut Runtime<S>, seconds: f64) {
    for _ in 0..(seconds / STEP).ceil() as usize {
        rt.frame(STEP);
    }
}

fn element<S: 'static>(rt: &Runtime<S>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|node| !node.exiting && node.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let path = element(rt, key).path;
    rt.update(move |_, tx| tx.scroll_into_view(path));
    rt.frame(0.0);
    advance(rt, 0.4);
    let [x, y, w, h] = element(rt, key).rect;
    rt.pointer_move(x + w * 0.5, y + h * 0.5);
    rt.pointer_down(x + w * 0.5, y + h * 0.5);
    rt.pointer_up(x + w * 0.5, y + h * 0.5);
    rt.frame(0.0);
    rt.frame(STEP);
}

fn registered() -> Runtime<crate::State> {
    registered_at((1440.0, 960.0))
}

fn registered_at(size: (f32, f32)) -> Runtime<crate::State> {
    let mut rt = App::new(AppSpec::new(
        "Recording lifecycle acceptance",
        size,
        app_state,
        crate::ui::view,
    ))
    .playground(crate::playground::build())
    .headless_runtime(size, Env::new(false, 1.0));
    rt.frame(0.0);
    rt.open_playground(INVENTORY[0].0, Some("Listening"));
    rt
}

fn fixture(rt: &Runtime<crate::State>) -> &Fixture {
    rt.playground_state::<Fixture>().unwrap()
}

fn boundary(index: usize) -> f64 {
    TRANSCRIPT[SECTIONS[index].first_line].start_ms as f64 / MS_PER_SECOND
}

#[test]
fn capture_clock_advances_through_transcript_silence_and_freezes_on_stop() {
    let mut state = Fixture::from_app(&app_state());
    state.clock_ms = 10_000;
    state.capture_ms = 17_000;
    state.capture_anchor = Some((10.0, 17_000, 1_000.0));
    let transcript = (state.line, state.words, state.clock_ms);
    assert!(state.tick_capture(12.5));
    assert_eq!(state.capture_position_ms(), 19_500);
    assert_eq!((state.line, state.words, state.clock_ms), transcript);
    state.finish();
    let stopped = state.capture_position_ms();
    assert!(!state.tick_capture(20.0));
    assert_eq!(state.capture_position_ms(), stopped);
    assert!(!state.recording);
}

#[test]
fn new_live_sections_leave_an_older_target_in_view_until_following_is_resumed() {
    let mut rt = registered();
    rt.playground_trigger('p');
    advance(&mut rt, boundary(1) + 0.2);
    assert_eq!(fixture(&rt).index, 1);
    click(&mut rt, "section-title-0");
    assert_eq!(fixture(&rt).note_target(), 0);
    assert!(!fixture(&rt).follows_live());
    rt.update(|_, tx| tx.scroll_to_instant("recording-section-scroll", 0.0, 100.0));
    rt.frame(0.0);
    advance(&mut rt, 0.4);
    let before = element(&rt, "recording-section-row-0").scrolled[1];
    // The next boundary adds a section below the old target, but must not reveal it.
    advance(&mut rt, boundary(2) - boundary(1) + 0.2);
    assert_eq!(fixture(&rt).index, 2);
    assert_eq!(fixture(&rt).note_target(), 0);
    assert_eq!(fixture(&rt).unseen_sections, 1);
    let after = element(&rt, "recording-section-row-0").scrolled[1];
    assert!(
        (after - before).abs() < 1.0,
        "browsing was moved: {before} -> {after}"
    );
    click(&mut rt, "recording-note-follow-live");
    assert!(fixture(&rt).follows_live());
    assert_eq!(fixture(&rt).unseen_sections, 0);
    advance(&mut rt, 0.4);
    assert!(element(&rt, "recording-section-2").visible[3] > 20.0);
}

#[test]
fn native_wheel_browsing_suspends_live_follow_without_consuming_the_scroll() {
    // The real Story poll publishes a non-consuming wheel observer's state
    // change while Rune retains ownership of native scrolling.
    let mut rt = registered_at((1440.0, 700.0));
    rt.open_playground(INVENTORY[0].0, Some("Several notes"));
    advance(&mut rt, 0.5);
    assert!(fixture(&rt).follows_live());
    let before = element(&rt, "recording-section-row-0").scrolled[1];
    let viewport = element(&rt, "recording-section-scroll").rect;
    let point = [
        viewport[0] + viewport[2] * 0.5,
        viewport[1] + viewport[3] * 0.5,
    ];
    assert!(
        element(&rt, "recording-card-column").rect[3] > viewport[3] + 100.0,
        "the fixture needs enough overflow to exercise native scrolling"
    );
    rt.wheel_event(
        WheelEvent::new(0.0, -180.0)
            .precise(true)
            .at(point[0], point[1]),
    );
    advance(&mut rt, 0.6);
    assert!(fixture(&rt).browsing_history);
    assert!(!fixture(&rt).follows_live());
    assert!(
        element(&rt, "recording-section-row-0").scrolled[1] > before + 20.0,
        "native scroll did not advance: before {before}, after {:?}, viewport {viewport:?}",
        element(&rt, "recording-section-row-0").scrolled
    );
    assert!(element(&rt, "recording-note-follow-live").visible[2] > 0.0);
}

#[test]
fn recording_stop_stays_visible_after_the_hero_heading_scrolls_away() {
    for (size, dark) in [((1100.0, 650.0), false), ((360.0, 640.0), true)] {
        let mut state = Fixture::from_app(&app_state());
        state.seek_topic(3, 7);
        let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
        rt.frame(0.0);
        advance(&mut rt, 0.5);
        rt.update(|_, tx| tx.scroll_to_bottom("recording-section-scroll"));
        advance(&mut rt, 0.7);
        let stop = element(&rt, "recording-card-stop");
        assert!(
            stop.visible[2] >= 30.0 && stop.visible[3] >= 30.0,
            "Stop is not reachable at {size:?}: {:?}",
            stop.visible
        );
        assert!(
            element(&rt, "recording-card-title").visible[3] < 1.0,
            "the fixture must actually scroll the heading out of view"
        );
        let [x, y, w, h] = stop.visible;
        rt.pointer_down(x + w * 0.5, y + h * 0.5);
        rt.pointer_up(x + w * 0.5, y + h * 0.5);
        rt.frame(0.0);
        assert!(
            !rt.state.recording,
            "the visible Stop must remain hit-testable"
        );
    }
}

#[test]
fn a_saved_note_reveal_expires_after_two_completions_without_changing_manual_pins() {
    let mut state = Fixture::from_app(&app_state());
    state.seek_topic(2, 1);
    state.transient_reveals.insert(0, state.completed_count());
    state.seek_topic(3, 1);
    assert!(
        state.section_expanded(0),
        "one newer completion keeps the reveal open"
    );
    state.phase = Phase::Ready;
    assert!(
        !state.section_expanded(0),
        "two newer completions restore automatic folding"
    );
    state.expanded_sections.insert(0);
    assert!(
        state.section_expanded(0),
        "an explicit pin outlives the temporary reveal"
    );
    state.collapsed_sections.insert(0);
    assert!(
        !state.section_expanded(0),
        "manual collapse wins over both kinds of expansion"
    );
}
