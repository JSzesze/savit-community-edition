//! Native presentation acceptance for the overview's disclosure and saved-result feedback.
use super::*;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

const STEP: f64 = 1.0 / 120.0;
const SUMMARY: &str = "## Overview\n\nKeep worthwhile ideas close, with their original context intact.\n\n### Key points\n\n- Capture without interrupting your day.\n- Return to the original when details matter.\n- Keep your own thoughts alongside it.";

fn frames(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(STEP);
    }
}

fn scene(dark: bool, width: f32, reduced: bool, ready: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.items.clear();
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    state.ai.status = Some(if ready { "ready" } else { "idle" }.into());
    state.ai.summary = ready.then(|| SUMMARY.into());
    // These motion scenarios begin after an explicit disclosure.
    state.ai.overview_expanded = ready;
    let title = state
        .library
        .documents
        .iter()
        .find(|d| d.id == "one")
        .unwrap()
        .title
        .clone();
    let mut source = format!("# {title}\n\n");
    for i in 0..120 {
        source.push_str(&format!("Paragraph {i} keeps its own context as the reader moves through a longer saved source.\n\n"));
    }
    state.reader.sources.get_mut("one").unwrap().1 = source;
    state.update_source();
    let mut rt = Runtime::new(state, view, (width, 900.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| (e.key.as_deref() == Some(key) || e.path.ends_with(key)) && !e.exiting)
        .unwrap_or_else(|| panic!("missing active {key}"))
}

fn click(rt: &mut Runtime<State>) {
    let (x, y) = rt.find("overview-toggle").expect("visible overview toggle");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

fn angle(rt: &Runtime<State>) -> f32 {
    rt.presented_pose("overview-chevron").unwrap().rotation()
}

fn stable_geometry(rt: &Runtime<State>, article: [f32; 4], sources: [f32; 4]) {
    let current = element(rt, "source-article").rect;
    assert!((current[0] - article[0]).abs() < 0.5);
    assert!((current[2] - article[2]).abs() < 0.5);
    assert_eq!(element(rt, "sources-pane").rect, sources);
}

#[test]
fn overview_disclosure_interpolates_and_reverses_the_same_body_and_chevron() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width, false, true);
            frames(&mut rt, 40);
            let source = rt.state.reader.sources.clone();
            let article = element(&rt, "source-article").rect;
            let sources = element(&rt, "sources-pane").rect;
            let header = element(&rt, "overview-header").rect;
            let initial = element(&rt, "overview-body");
            let arrow_path = element(&rt, "overview-chevron").path;
            let open_angle = angle(&rt);
            click(&mut rt);
            let first = element(&rt, "overview-body");
            assert_eq!(first.path, initial.path);
            assert!(
                (first.rect[3] - initial.rect[3]).abs() < 0.5,
                "collapse must start from presented height"
            );
            let mut intermediate = false;
            let mut previous = first.rect[3];
            for _ in 0..7 {
                rt.frame(STEP);
                let body = element(&rt, "overview-body");
                intermediate |= body.rect[3] > 0.5 && body.rect[3] < initial.rect[3] - 0.5;
                assert!(
                    (body.rect[3] - previous).abs() < 60.0,
                    "120fps height must not teleport"
                );
                previous = body.rect[3];
                assert!((element(&rt, "overview-header").rect[1] - header[1]).abs() < 0.5);
                let actions = element(&rt, "overview-actions").rect;
                assert!(
                    actions[1] >= body.rect[1] + body.rect[3] - 1.0,
                    "footer must follow the presented disclosure edge"
                );
                for child in rt.elements().iter().filter(|e| {
                    e.exiting && e.path.contains("overview-body/") && e.visible[3] > 0.0
                }) {
                    assert!(child.visible[1] >= body.rect[1] - 0.5);
                    assert!(
                        child.visible[1] + child.visible[3] <= body.rect[1] + body.rect[3] + 0.5
                    );
                }
                stable_geometry(&rt, article, sources);
            }
            assert!(intermediate, "native disclosure must actually interpolate");
            assert!(
                (angle(&rt) - open_angle).abs() > 0.01,
                "same chevron must rotate"
            );
            let reversal_height = element(&rt, "overview-body").rect[3];
            click(&mut rt);
            assert_eq!(element(&rt, "overview-body").path, initial.path);
            assert!(
                (element(&rt, "overview-body").rect[3] - reversal_height).abs() < 0.5,
                "reversal must retain presentation"
            );
            for _ in 0..40 {
                rt.frame(STEP);
                assert_eq!(element(&rt, "overview-chevron").path, arrow_path);
                stable_geometry(&rt, article, sources);
            }
            assert!((element(&rt, "overview-body").rect[3] - initial.rect[3]).abs() < 0.5);
            assert!((angle(&rt) - open_angle).abs() < 0.01);
            assert_eq!(rt.state.reader.sources, source);
        }
    }
}

#[test]
fn overview_first_paint_is_still_and_keyboard_and_reduce_motion_land_immediately() {
    for dark in [false, true] {
        for reduced in [false, true] {
            let mut rt = scene(dark, 1120.0, reduced, true);
            let first = element(&rt, "overview-body").rect;
            let first_angle = angle(&rt);
            for _ in 0..24 {
                rt.frame(STEP);
                assert_eq!(
                    element(&rt, "overview-body").rect,
                    first,
                    "opening a saved source must not replay disclosure"
                );
                assert_eq!(angle(&rt), first_angle);
            }
            if reduced {
                click(&mut rt);
            } else {
                rt.update(|_, tx| tx.focus("overview-toggle", true));
                rt.frame(0.0);
                assert!(element(&rt, "overview-toggle").focused);
                // Rune follows AppKit: Space activates a focused button;
                // Return belongs to the window's default button.
                rt.key(KeyEvent {
                    key: Key::Text(" ".into()),
                    mods: Mods::default(),
                });
                rt.frame(0.0);
            }
            assert!(!rt.state.ai.overview_expanded);
            assert!(element(&rt, "overview-body").rect[3] < 0.5);
            assert!(angle(&rt).abs() < 0.01);
            let collapsed = element(&rt, "overview-card").rect;
            frames(&mut rt, 30);
            assert_eq!(element(&rt, "overview-card").rect, collapsed);
        }
    }
}

#[test]
fn overview_updates_above_viewport_hold_the_reading_passage_for_every_motion_frame() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width, false, false);
            frames(&mut rt, 40);
            let passage = element(&rt, "source-markdown/b20").rect;
            let viewport = element(&rt, "source-scroll-one").rect;
            let offset = passage[1] - viewport[1] - 80.0;
            rt.update(move |_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, offset));
            rt.frame(0.0);
            frames(&mut rt, 40);
            let before = element(&rt, "source-markdown/b20").rect;
            let article = element(&rt, "source-article").rect;
            let sources = element(&rt, "sources-pane").rect;
            let original = rt.state.reader.sources.clone();
            for action in 0..3 {
                rt.update(move |state, tx| {
                    if action == 0 {
                        state.ai.summary = Some(SUMMARY.into());
                        state.ai.status = Some("ready".into());
                    } else {
                        state.ai.overview_expanded = action == 2;
                    }
                    tx.animated();
                });
                for _ in 0..42 {
                    rt.frame(STEP);
                    let current = element(&rt, "source-markdown/b20").rect;
                    assert!(
                        (current[1] - before[1]).abs() <= 1.0,
                        "overview change {action} moved reading passage: {before:?} -> {current:?}"
                    );
                    stable_geometry(&rt, article, sources);
                }
            }
            assert_eq!(rt.state.reader.sources, original);
        }
    }
}

#[test]
fn overview_feedback_keeps_saved_content_and_header_geometry_through_working_failure_and_offline() {
    for dark in [false, true] {
        let mut rt = scene(dark, 1120.0, false, true);
        frames(&mut rt, 40);
        let header = element(&rt, "overview-header").rect;
        let original = rt.state.reader.sources.clone();
        for phase in 0..4 {
            rt.update(move |state, tx| {
                state.ai.status = Some(
                    match phase {
                        0 => "running",
                        1 => "failed",
                        _ => "ready",
                    }
                    .into(),
                );
                state.ai.error = (phase == 1).then(|| "Could not update this summary.".into());
                state.ai.offline = phase == 2;
                tx.animated();
            });
            for _ in 0..36 {
                rt.frame(STEP);
                assert_eq!(element(&rt, "overview-header").rect, header);
                assert!(
                    rt.find("overview-gist").is_some(),
                    "saved overview must remain available"
                );
                assert!(rt.find("overview-read-summary").is_some());
                assert_eq!(rt.state.ai.summary.as_deref(), Some(SUMMARY));
                assert_eq!(rt.state.reader.sources, original);
            }
            assert_eq!(rt.find("overview-status").is_some(), phase != 3);
            let expected = match phase {
                0 => "overview-progress",
                1 => "overview-error",
                2 => "overview-offline",
                _ => "overview-gist",
            };
            assert!(rt.find(expected).is_some());
        }
    }
}
