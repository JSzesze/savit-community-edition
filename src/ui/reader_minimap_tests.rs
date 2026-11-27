//! Real layout and gestures, with cached long sources and no account requests.
use super::reader_minimap::LOUPE_HEIGHT;
use super::*;
use rune::{Cx, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use std::cell::Cell;
thread_local! {static BUILDS:Cell<usize>=const{Cell::new(0)};}
fn counted_view(state: &State, cx: &mut Cx<State>) -> rune::El {
    BUILDS.with(|count| count.set(count.get() + 1));
    view(state, cx)
}
fn scene(dark: bool, width: f32) -> Runtime<State> {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut rt = Runtime::new(state, counted_view, (width, 760.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt.frame(0.2);
    rt
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && (e.key.as_deref() == Some(key) || e.path.ends_with(key)))
        .unwrap_or_else(|| panic!("missing {key}"))
}
fn frames(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.2);
}

#[test]
fn reader_minimap_overview_paints_text_and_images_below_the_viewport() {
    fn view(pixels: &rune::Pixels, _: &mut Cx<rune::Pixels>) -> rune::El {
        rune::col()
            .w_full()
            .h_full()
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(
                rune::col()
                    .key("article")
                    .w(200.0)
                    .child(rune::el().h(230.0))
                    .child(rune::el().size(200.0, 100.0).pixels(pixels))
                    .child(rune::text("The last paragraph").color(rune::Color::BLACK)),
            )
    }
    let image = rune::Pixels::new();
    image.set(2, 2, [200, 40, 20, 255].repeat(4));
    let mut rt = Runtime::new(image, view, (220.0, 140.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let source = [0.0, 0.0, 200.0, 380.0];
    let size = (80, 152);
    let overview = rt.subtree_thumbnail("article", source, size, true).unwrap();
    let image_rows = 92 * 80 * 4..132 * 80 * 4;
    let footer = 132 * 80 * 4..;
    assert!(overview[image_rows.clone()].chunks_exact(4).any(|p| p == [200, 40, 20, 255]));
    assert!(overview[footer.clone()].chunks_exact(4).any(|p| p[3] > 0));
    let dense = rt.subtree_thumbnail("article", source, size, false).unwrap();
    assert_eq!(&overview[image_rows.clone()], &dense[image_rows]);
    assert!(dense[footer].chunks_exact(4).all(|p| p[3] == 0));
}
fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    frames(rt);
}
fn click(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(rt);
}
#[test]
fn reader_minimap_uses_measured_blocks_and_clicks_drag_and_keys_reach_the_whole_source() {
    for dark in [false, true] {
        let mut rt = scene(dark, 1720.0);
        rt.set_system_reduced_motion(dark);
        frames(&mut rt);
        let track = element(&rt, "reader-minimap-track").rect;
        let ink = element(&rt, "minimap-ink").rect;
        let viewport = element(&rt, &rt.state.selected_reader_key()).rect;
        let article = element(&rt, "source-article").rect;
        assert!(
            ink[0] - viewport[0] >= 12.0 - 0.1,
            "the ink needs room from the pane edge"
        );
        assert!(
            ((ink[0] - viewport[0]) - (article[0] - ink[0] - ink[2])).abs() < 0.1,
            "the ink should be centered in the gutter between pane and text"
        );
        let lines = rt.state.reader.minimap.ink_rects();
        assert!(lines.iter().all(|rect| rect[3] <= 1.0));
        let blocks = lines.len();
        assert!(
            blocks > 50 && blocks <= 1536,
            "measured source blocks must be bounded: {blocks}"
        );
        assert_eq!(rt.state.reader.scroll.get()[1], 0.0);
        click(&mut rt, ink[0] + 14.0, track[1] + track[3] * 0.5);
        let maximum = rt.state.reader.max_scroll.get()[1];
        let middle = rt.state.reader.scroll.get()[1];
        assert!(
            middle > maximum * 0.4 && middle < maximum * 0.6,
            "click should navigate to the middle: {middle}/{maximum}"
        );
        let hint = element(&rt, "reader-minimap-hint-text");
        assert!(hint.rect[2] >= 200.0 && hint.rect[3] >= 18.0);
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|s| s.contains("Make room") || s.contains("Compare the choices")),
            "the hint should show a real section heading: {:?}",
            hint.text
        );
        assert!(
            element(&rt, "reader-minimap-progress")
                .text
                .as_deref()
                .is_some_and(|s| s.ends_with('%'))
        );
        rt.pointer_move(track[0] + 100.0, track[1]);
        frames(&mut rt);
        rt.frame(0.2);
        let thumb = element(&rt, "reader-minimap-window").rect;
        assert_eq!(thumb[3], LOUPE_HEIGHT);
        assert!(element(&rt, "reader-minimap-lens").opacity < 0.01);
        assert!(element(&rt, "reader-minimap-page-crop").opacity < 0.01);
        let grab = (thumb[0] + thumb[2] * 0.5, thumb[1] + thumb[3] * 0.5);
        rt.pointer_move(grab.0, grab.1);
        assert_eq!(rt.cursor(), rune::Cursor::Grab);
        if dark {
            rt.frame(0.0);
            assert!(element(&rt, "reader-minimap-window").rect[2] >= thumb[2] + 21.0);
        } else {
            let mut peak = thumb[2];
            for _ in 0..16 {
                rt.frame(1.0 / 60.0);
                peak = peak.max(element(&rt, "reader-minimap-window").rect[2]);
            }
            assert!((73.0..77.0).contains(&peak));
        }
        frames(&mut rt);
        let hovered = element(&rt, "reader-minimap-window").rect;
        assert_eq!(hovered[3], thumb[3]);
        assert!((hovered[2] - 72.0).abs() < 0.2);
        assert!((hovered[0] + 24.0 - grab.0).abs() < 0.1);
        assert!(element(&rt, "reader-minimap-lens").opacity < 0.01);
        let crop = element(&rt, "reader-minimap-page-crop");
        assert!(crop.opacity > 0.99);
        assert_eq!(crop.rect, hovered);
        assert!(crop.rect[0] + crop.rect[2] < article[0]);
        let [source_x, source_y, source_width, source_height] = rt.state.reader.minimap.crop_source();
        assert_eq!(source_x, article[0]);
        assert!(source_y > viewport[1] && source_y + source_height < viewport[1] + viewport[3]);
        assert_eq!(source_width, article[2]);
        let visible_height = viewport[3] - 2.0 * super::reader::EDGE_FADE;
        let expected_height = ((crop.rect[3] - 8.0) * source_width / 64.0).min(visible_height);
        assert!((source_height - expected_height).abs() < 0.5);
        assert!(element(&rt, "reader-minimap-drag-progress").opacity < 0.01);
        assert!((rt.state.reader.scroll.get()[1] - middle).abs() < 1.0);
        rt.pointer_move(hovered[0] + 2.0, grab.1);
        frames(&mut rt);
        assert!((element(&rt, "reader-minimap-window").rect[2] - hovered[2]).abs() < 0.1);
        rt.pointer_move(grab.0, grab.1);
        rt.pointer_down(grab.0, grab.1);
        frames(&mut rt);
        assert!((rt.state.reader.scroll.get()[1] - middle).abs() < 1.0);
        assert!(element(&rt, "reader-minimap-drag-progress").opacity > 0.99);
        assert!(element(&rt, "reader-minimap-loupe-grip").opacity > 0.99);
        assert!(element(&rt, "reader-minimap-hint").opacity < 0.01);
        assert!((element(&rt, "reader-minimap-window").rect[2] - hovered[2]).abs() < 0.1);
        rt.pointer_move(grab.0 + 100.0, track[1] + track[3] + 80.0);
        if dark {
            rt.frame(0.0);
            assert!(element(&rt, "reader-minimap-window").rect[2] >= thumb[2] + 17.0);
        }
        frames(&mut rt);
        let progress = element(&rt, "reader-minimap-drag-progress");
        let expanded = element(&rt, "reader-minimap-window").rect;
        assert!((expanded[2] - 72.0).abs() < 0.2);
        assert_eq!(expanded[3], thumb[3]);
        assert!((expanded[0] - hovered[0]).abs() < 0.1);
        assert!(progress.opacity > 0.99);
        assert!(progress.rect[1] + progress.rect[3] <= track[1] + track[3] + 0.1);
        assert!(progress.rect[0] + progress.rect[2] <= article[0]);
        let crop = element(&rt, "reader-minimap-page-crop");
        assert_eq!(crop.rect, expanded);
        assert!(crop.opacity > 0.99 && progress.rect[1] + progress.rect[3] < crop.rect[1]);
        assert_eq!(progress.text.as_deref(), Some("100%"));
        assert_eq!(progress.fill, rune::Color::TRANSPARENT);
        rt.pointer_up(grab.0 + 100.0, track[1] + track[3] + 80.0);
        if !dark {
            rt.frame(1.0 / 60.0);
            assert!(element(&rt, "reader-minimap-window").rect[2] > thumb[2] + 10.0);
        }
        frames(&mut rt);
        rt.frame(0.2);
        assert!(element(&rt, "reader-minimap-drag-progress").opacity < 0.01);
        assert!(element(&rt, "reader-minimap-lens").opacity < 0.01);
        assert!(element(&rt, "reader-minimap-page-crop").opacity < 0.01);
        assert!((element(&rt, "reader-minimap-window").rect[2] - thumb[2]).abs() < 0.1);
        assert!((rt.state.reader.scroll.get()[1] - maximum).abs() < 1.0);
        rt.update(|_, tx| tx.focus("reader-minimap-track", true));
        frames(&mut rt);
        press(&mut rt, Key::Home);
        assert!(rt.state.reader.scroll.get()[1] < 1.0);
        press(&mut rt, Key::Down);
        assert!(rt.state.reader.scroll.get()[1] > 0.0);
        press(&mut rt, Key::End);
        assert!((rt.state.reader.scroll.get()[1] - maximum).abs() < 1.0);
        assert!(
            element(&rt, "reader-minimap-window").rect[1]
                + element(&rt, "reader-minimap-window").rect[3]
                <= track[1] + track[3] + 1.0
        );
    }
}
#[test]
fn reader_minimap_rail_grab_centers_the_loupe_inside_and_outside_the_visible_range() {
    let mut state = State::default();
    super::reader_minimap::review_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1720.0, 760.0), Env::new(false, 1.0));
    rt.on_key = Some(crate::on_key);
    frames(&mut rt);
    let track = element(&rt, "reader-minimap-track").rect;
    let bracket = element(&rt, "reader-minimap-viewport-bracket").rect;
    let ink = element(&rt, "minimap-ink").rect;
    // Use the rail beside the ink so a sample highlight cannot intercept the press.
    let x = ink[0] + ink[2] + 2.0;
    assert!(x < track[0] + track[2]);
    let inside = bracket[1] + bracket[3] * 0.7;
    let outside = track[1] + track[3] * 0.85;
    let center = |rt: &Runtime<State>| {
        let rect = element(rt, "reader-minimap-window").rect;
        rect[1] + rect[3] / 2.0
    };
    assert!(inside > track[1] + LOUPE_HEIGHT);
    assert!(outside > bracket[1] + bracket[3]);

    for y in [inside, outside] {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(0.0);
        assert!((center(&rt) - y).abs() < 0.1, "the loupe centers on press");
        frames(&mut rt);
        assert!(element(&rt, "reader-minimap-page-crop").opacity > 0.99);
        rt.pointer_move(x, y + 24.0);
        rt.frame(1.0 / 60.0);
        assert!((center(&rt) - (y + 24.0)).abs() < 0.1);
        press(&mut rt, Key::Escape);
        assert!(rt.state.reader.scroll.get()[1] < 1.0);
    }

    click(&mut rt, x, outside);
    assert!((center(&rt) - outside).abs() < 0.1, "a click also centers");
    let near_bottom = track[1] + track[3] - 2.0;
    rt.pointer_move(x, near_bottom);
    rt.pointer_down(x, near_bottom);
    frames(&mut rt);
    assert!((center(&rt) - (track[1] + track[3] - LOUPE_HEIGHT / 2.0)).abs() < 0.1);
    assert!((rt.state.reader.scroll.get()[1] - rt.state.reader.max_scroll.get()[1]).abs() < 1.0);
    rt.pointer_move(x, near_bottom - 24.0);
    frames(&mut rt);
    assert!((center(&rt) - (near_bottom - 24.0)).abs() < 0.1);
    rt.pointer_up(x, near_bottom - 24.0);
}

#[test]
fn reader_minimap_compact_loupe_keeps_the_full_viewport_bracket_draggable() {
    let mut state = State::default();
    super::reader_minimap::review_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    frames(&mut rt);
    let track = element(&rt, "reader-minimap-track").rect;
    let viewport = element(&rt, &rt.state.selected_reader_key()).rect;
    let bracket = element(&rt, "reader-minimap-viewport-bracket").rect;
    let loupe = element(&rt, "reader-minimap-window").rect;
    let maximum = rt.state.reader.max_scroll.get()[1];
    let projected = viewport[3] / (maximum + viewport[3]) * track[3];
    assert!((bracket[3] - projected).abs() < 0.1);
    assert_eq!(loupe[3], LOUPE_HEIGHT);
    assert_eq!(loupe[1], track[1]);
    assert!(bracket[0] + bracket[2] < loupe[0]);

    let x = bracket[0] + bracket[2] * 0.5;
    let y = bracket[1] + loupe[3] + 8.0;
    assert!(y < bracket[1] + bracket[3]);
    rt.pointer_move(x, y);
    assert_eq!(rt.cursor(), rune::Cursor::Grab);
    rt.pointer_down(x, y);
    frames(&mut rt);
    assert_eq!(rt.state.reader.scroll.get()[1], 0.0);
    rt.pointer_move(x, y + 28.0);
    frames(&mut rt);
    let moved = element(&rt, "reader-minimap-viewport-bracket").rect;
    assert!((moved[1] - bracket[1] - 28.0).abs() < 0.1);
    rt.pointer_move(x, y + track[3]);
    rt.pointer_up(x, y + track[3]);
    frames(&mut rt);
    assert!((rt.state.reader.scroll.get()[1] - maximum).abs() < 1.0);
    let end = element(&rt, "reader-minimap-viewport-bracket").rect;
    assert!((end[1] + end[3] - (track[1] + track[3])).abs() < 0.1);

    let glass = element(&rt, "reader-minimap-window").rect;
    assert!((glass[1] + glass[3] - (track[1] + track[3])).abs() < 0.1);
    let (x, y) = (glass[0] + glass[2] / 2.0, glass[1] + glass[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x, y - 28.0);
    frames(&mut rt);
    let moving = element(&rt, "reader-minimap-window").rect;
    assert!((moving[1] - glass[1] + 28.0).abs() < 0.1);
    rt.pointer_move(x, y - track[3]);
    rt.pointer_up(x, y - track[3]);
    frames(&mut rt);
    assert!(rt.state.reader.scroll.get()[1] < 1.0);
    assert_eq!(element(&rt, "reader-minimap-window").rect[1], track[1]);
}

#[test]
fn reader_minimap_wheel_and_drag_update_paint_without_rebuilding_the_document() {
    let mut rt = scene(true, 1120.0);
    let source = element(&rt, "source-markdown");
    let window = element(&rt, "reader-minimap-window").rect;
    let viewport = element(&rt, &rt.state.selected_reader_key()).rect;
    rt.pointer_move(viewport[0] + viewport[2] * 0.6, viewport[1] + 300.0);
    frames(&mut rt);
    // Debug Rune intentionally commits a periodic live-only audit. Count the
    // production path here; the normal gesture tests keep that audit enabled.
    rt.check_live_only(false);
    let before = BUILDS.with(Cell::get);
    for step in 0..30 {
        let x = viewport[0] + viewport[2] * 0.6 + step as f32 * 0.5;
        let y = viewport[1] + 300.0;
        rt.pointer_move(x, y);
        rt.wheel(x, y, -180.0);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.reader.scroll.get()[1] > 500.0);
    let loupe = element(&rt, "reader-minimap-window").rect;
    assert_eq!(loupe[3], LOUPE_HEIGHT);
    assert!(loupe[1] > window[1]);
    let focused_ink = element(&rt, "reader-minimap-loupe-ink");
    assert_eq!(
        focused_ink.rect[1], element(&rt, "minimap-ink").rect[1],
        "mapped marks stay registered under the moving loupe"
    );
    assert!(
        focused_ink.visible.iter().zip(loupe).all(|(clip, edge)| (clip - edge).abs() < 0.51),
        "focused ink is clipped to the glass, rounded to device pixels"
    );
    let now = element(&rt, "source-markdown");
    assert_eq!(now.path, source.path);
    assert_eq!(now.rect[2], source.rect[2]);
    assert_eq!(
        BUILDS.with(Cell::get),
        before,
        "scroll frames must publish Live values rather than rebuild Markdown"
    );

    let (x, y) = (loupe[0] + loupe[2] * 0.5, loupe[1] + loupe[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    // Taking focus on press may commit once. Pointer travel is paint-only.
    rt.frame(1.0 / 60.0);
    let before_drag = BUILDS.with(Cell::get);
    for step in 1..=30 {
        rt.pointer_move(x, y + step as f32 * 2.0);
        rt.frame(1.0 / 60.0);
        let frame = element(&rt, "reader-minimap-window").rect;
        assert!(
            (frame[1] - (loupe[1] + step as f32 * 2.0)).abs() < 0.1,
            "the resize spring must not delay vertical tracking"
        );
        assert!((frame[0]..=frame[0] + frame[2]).contains(&x));
    }
    assert!(element(&rt, "reader-minimap-window").rect[1] > loupe[1] + 50.0);
    assert_eq!(
        BUILDS.with(Cell::get),
        before_drag,
        "drag uses the same paint-only path"
    );
    rt.pointer_up(x, y + 60.0);
}
#[test]
fn reader_minimap_keeps_independent_summary_and_cleaned_geometry_and_hides_on_short_sources() {
    let mut rt = scene(false, 780.0);
    let loupe = element(&rt, "reader-minimap-window").rect;
    rt.pointer_move(loupe[0] + loupe[2] * 0.5, loupe[1] + loupe[3] * 0.5);
    frames(&mut rt);
    let crop = element(&rt, "reader-minimap-page-crop");
    assert!(crop.opacity > 0.99);
    assert_eq!(crop.rect[3], loupe[3]);
    let article = element(&rt, "source-article").rect;
    assert!(crop.rect[0] + crop.rect[2] < article[0]);
    let [source_x, _, source_width, _] = rt.state.reader.minimap.crop_source();
    assert_eq!((source_x, source_width), (article[0], article[2]));
    rt.pointer_move(0.0, 0.0);
    let source = rt.state.reader.source.clone().unwrap();
    rt.update(|s, tx| {
        s.ai.summary = Some(source.clone());
        s.ai.loaded = true;
        s.ai.can_summarize = true;
        s.ai.status = Some("ready".into());
        s.set_ai_view(crate::ai::AiView::Summary, tx);
    });
    frames(&mut rt);
    assert!(rt.find("reader-minimap-track").is_some());
    assert!(rt.find("reader-minimap-drag-progress").is_none());
    assert!(rt.find("reader-minimap-progress").is_some());
    assert!(rt.find("summary-markdown").is_some());
    assert_eq!(element(&rt, "reader-minimap-window").rect[3], loupe[3]);
    assert!(!rt.elements().iter().any(|e| {
        e.key
            .as_deref()
            .is_some_and(|k| k.starts_with("minimap-highlight-"))
    }));
    rt.update(|s, tx| {
        s.set_ai_view(crate::ai::AiView::Source, tx);
        s.ai.cleaned_transcript = Some(source);
        s.show_cleaned_transcript(true, tx);
    });
    frames(&mut rt);
    assert!(rt.find("reader-minimap-track").is_some());
    assert_eq!(element(&rt, "reader-minimap-window").rect[3], loupe[3]);
    rt.update(|s, tx| {
        s.show_cleaned_transcript(false, tx);
        s.select("performance-001".into());
    });
    frames(&mut rt);
    assert!(
        rt.find("reader-minimap-track").is_none(),
        "a previous long source cannot leak its map into a short source"
    );
}

#[test]
fn reader_minimap_uses_the_same_height_in_a_saved_meeting_transcript() {
    use crate::meeting_view::{MeetingPhase, MeetingView, TranscriptTurn};

    let mut state = State::default();
    crate::library_scene(&mut state);
    state.select("three".into());
    state.meeting = MeetingView::preview_scene(MeetingPhase::Ready);
    state.meeting.document_id = Some("three".into());
    state.meeting.show_transcript = true;
    state.meeting.transcript = (0..30)
        .map(|turn| TranscriptTurn {
            id: turn.to_string(),
            speaker: if turn % 2 == 0 { "You" } else { "Them" }.into(),
            start_seconds: f64::from(turn) * 8.0,
            text: "The transcript keeps each speaker’s turn in the order it happened.".into(),
        })
        .collect();
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    frames(&mut rt);
    assert!(rt.find("meeting-turn-29").is_some());
    let resting = element(&rt, "reader-minimap-window").rect;
    assert_eq!(resting[3], LOUPE_HEIGHT);
    rt.pointer_move(resting[0] + resting[2] / 2.0, resting[1] + resting[3] / 2.0);
    frames(&mut rt);
    let crop = element(&rt, "reader-minimap-page-crop");
    assert!(crop.opacity > 0.99);
    assert_eq!(crop.rect[3], resting[3]);
}
#[test]
fn reader_minimap_marks_saved_passages_and_reflows_without_changing_source_or_reading_width() {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    let mut source = state.reader.sources["one"].1.clone();
    for i in 0..80 {
        source.push_str(&format!("\n\n## Section {i}\n\nA longer passage keeps its exact source text while the reading size changes."));
    }
    state.insert_source("one".into(), "preview".into(), source.clone());
    state.update_source();
    let mut rt = Runtime::new(state, view, (1720.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(crate::on_key);
    frames(&mut rt);
    assert!(rt.find("minimap-highlight-mark-one").is_some());
    assert!(rt.find("minimap-note-mark-one").is_some());
    let track = element(&rt, "reader-minimap-track").rect;
    let ink = element(&rt, "minimap-ink").rect;
    click(&mut rt, ink[0] + 10.0, track[1] + track[3] * 0.4);
    let before = rt.state.reader.scroll.get()[1];
    let thumb = element(&rt, "reader-minimap-window").rect;
    rt.pointer_down(thumb[0] + 8.0, thumb[1] + thumb[3] * 0.5);
    rt.pointer_move(thumb[0] + 8.0, track[1] + track[3] * 0.7);
    frames(&mut rt);
    press(&mut rt, Key::Escape);
    assert!(
        (rt.state.reader.scroll.get()[1] - before).abs() < 1.0,
        "Escape restores the drag's starting position"
    );
    assert!(element(&rt, "reader-minimap-drag-progress").opacity < 0.01);
    let column = element(&rt, "source-article").rect;
    rt.update(|s, tx| {
        let mut settings = s.appearance.reader;
        settings.text_size = crate::reader_settings::TextSize::Large;
        s.set_reader_settings(settings, tx);
    });
    frames(&mut rt);
    assert_eq!(rt.state.reader.sources["one"].1, source);
    assert_eq!(element(&rt, "source-article").rect[2], column[2]);
    let marker = element(&rt, "minimap-highlight-mark-one").rect;
    let viewport = element(&rt, &rt.state.selected_reader_key()).rect;
    assert!(marker[0] + marker[2] < element(&rt, "source-markdown").rect[0]);
    assert!(marker[1] >= viewport[1] && marker[1] < viewport[1] + viewport[3]);
}

#[test]
fn reader_minimap_matches_real_line_ends_and_separates_header_content_and_links() {
    let mut state = State::default();
    super::reader_minimap::review_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    frames(&mut rt);
    let track = element(&rt, "reader-minimap-track").rect;
    let ink = element(&rt, "minimap-ink").rect;
    let article = element(&rt, "source-article").rect;
    let viewport = element(&rt, &rt.state.selected_reader_key()).rect;
    let total = rt.state.reader.max_scroll.get()[1] + viewport[3];
    let short = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Drag the minimap to move through the document."))
        .unwrap();
    let actual = rt
        .text_range_anchor(&short.path, 0..short.text.as_ref().unwrap().len())
        .unwrap()
        .rects[0];
    let expected = [
        ink[0] + 4.0 + (actual[0] - article[0]) / article[2] * 20.0,
        track[1] + (actual[1] - viewport[1] + actual[3] * 0.18) / total * track[3],
        actual[2] / article[2] * 20.0,
    ];
    let lines = rt.state.reader.minimap.ink_rects();
    assert!(
        lines
            .iter()
            .any(|e| (ink[0] + e[0] - expected[0]).abs() < 0.1
                && (ink[1] + e[1] - expected[1]).abs() < 0.1
                && (e[2] - expected[2]).abs() < 0.1),
        "a short paragraph should have the native glyph line's exact position and width: {expected:?}"
    );
    let mut widths: Vec<_> = lines.iter().map(|e| (e[2] * 4.0).round() as i32).collect();
    widths.sort_unstable();
    widths.dedup();
    assert!(
        widths.len() > 12,
        "the map should retain ragged line ends and indentation, not repeated stripes"
    );
    assert!(
        rt.elements().iter().any(|e| e
            .key
            .as_deref()
            .is_some_and(|k| k.starts_with("minimap-surface-"))),
        "code and table surfaces have their own geometry"
    );
    for name in ["Header", "Content", "Links"] {
        let region = element(&rt, &format!("minimap-region-{}", name.to_lowercase())).rect;
        assert!(region[3] > 0.0);
        rt.pointer_move(ink[0] + 12.0, region[1] + region[3] * 0.5);
        frames(&mut rt);
        assert!(
            element(&rt, "reader-minimap-hint-text")
                .text
                .as_deref()
                .is_some_and(|s| s.starts_with(name)),
            "region under the pointer should be {name}"
        );
    }
    let links = element(&rt, "related-links").rect;
    let mapped_links = element(&rt, "minimap-region-links").rect;
    assert!((mapped_links[1] - track[1] - (links[1] - viewport[1]) / total * track[3]).abs() < 0.1);
    rt.update(|s, _| s.reader.related_collapsed = true);
    frames(&mut rt);
    assert!(
        element(&rt, "minimap-region-links").rect[3] < mapped_links[3],
        "folding Links must shrink its actual map region"
    );
}

#[test]
fn reader_minimap_native_line_geometry_reuses_shaping_reflows_and_does_not_follow_scroll() {
    use rune::{ScrollSpec, TextEdit, TextStyle, col, el, text, text_input};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    struct Lines {
        width: f32,
        builds: Cell<usize>,
        boxes: RefCell<Rc<[[f32; 4]]>>,
        edit: TextEdit,
    }
    const COPY: &str = "A paragraph with enough different words to wrap across several lines, ending with a short final line.";
    fn lines_view(s: &Lines, _: &mut rune::Cx<Lines>) -> rune::El {
        s.builds.set(s.builds.get() + 1);
        let measured = rune::memo::text_line_boxes("reading");
        *s.boxes.borrow_mut() = measured;
        col()
            .w_full()
            .h_full()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                col()
                    .key("reading")
                    .w(s.width)
                    .gap(12.0)
                    .child(text(COPY).key("paragraph").wrap().w_full())
                    .child(
                        text_input(&s.edit, TextStyle::new(14.0, 400.0))
                            .key("editor")
                            .size(100.0, 24.0),
                    )
                    .child(el().h(1200.0)),
            )
    }
    let mut rt = Runtime::new(
        Lines {
            width: 200.0,
            builds: Cell::new(0),
            boxes: RefCell::default(),
            edit: TextEdit::new("private editing text"),
        },
        lines_view,
        (400.0, 240.0),
        Env::new(false, 2.0),
    );
    rt.check_live_only(false);
    for _ in 0..3 {
        rt.frame(0.1);
    }
    let before = rt.state.boxes.borrow().clone();
    let native = rt
        .text_range_anchor("paragraph", 0..COPY.len())
        .unwrap()
        .rects;
    assert_eq!(
        before.as_ref(),
        native.as_slice(),
        "existing native glyph lines only; no editor content"
    );
    assert!(before.len() >= 3);
    assert!(before.last().unwrap()[2] < before.first().unwrap()[2]);
    let builds = rt.state.builds.get();
    rt.wheel(100.0, 100.0, -180.0);
    rt.frame(0.1);
    assert_eq!(
        rt.state.builds.get(),
        builds,
        "unscrolled geometry needs no view on wheel frames"
    );
    assert_eq!(*rt.state.boxes.borrow(), before);
    rt.update(|s, _| s.width = 110.0);
    for _ in 0..3 {
        rt.frame(0.1);
    }
    assert!(
        rt.state.boxes.borrow().len() > before.len(),
        "reflow must remeasure shaped lines"
    );
}

#[test]
fn reader_minimap_counts_only_body_progress_and_centers_in_a_wide_gutter() {
    let mut state = State::default();
    super::reader_minimap::review_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1720.0, 1002.0), Env::new(true, 1.0));
    frames(&mut rt);
    let key = rt.state.selected_reader_key();
    let viewport = element(&rt, &key).rect;
    let body = element(&rt, "source-markdown").rect;
    let article = element(&rt, "source-article").rect;
    let ink = element(&rt, "minimap-ink").rect;
    assert!(((ink[0] - viewport[0]) - (article[0] - ink[0] - ink[2])).abs() < 0.1);
    let start = body[1] - viewport[1];
    let finish = body[1] + body[3] - viewport[1] - viewport[3];
    assert!(finish > start);
    assert!(
        finish < rt.state.reader.max_scroll.get()[1],
        "the body finishes before the links and bottom padding"
    );
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("0%")
    );
    rt.update(|_, tx| tx.scroll_to_instant(key.clone(), 0.0, (start - 20.0).max(0.0)));
    frames(&mut rt);
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("0%")
    );
    rt.update(|_, tx| tx.scroll_to_instant(key.clone(), 0.0, (start + finish) * 0.5));
    frames(&mut rt);
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("50%")
    );
    rt.update(|s, _| s.reader.related_collapsed = true);
    frames(&mut rt);
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("50%"),
        "folding unrelated links cannot change content progress"
    );
    rt.update(|_, tx| tx.scroll_to_instant(key.clone(), 0.0, finish));
    frames(&mut rt);
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("100%")
    );
    rt.update(|s, tx| {
        s.reader.related_collapsed = false;
        tx.scroll_to_instant(key.clone(), 0.0, f32::MAX);
    });
    frames(&mut rt);
    assert_eq!(
        element(&rt, "reader-minimap-progress").text.as_deref(),
        Some("100%")
    );
}

#[test]
fn reader_minimap_highlights_preview_jump_and_scrub_without_editing_the_source()
 {
    for dark in [false, true] {
        let mut state = State::default();
        super::reader_minimap::review_scene(&mut state);
        let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
        rt.on_key = Some(crate::on_key);
        frames(&mut rt);
        let before = rt.state.reader.scroll.get();
        let source = rt.state.reader.sources["one"].1.clone();
        let selected = rt.state.annotations.selected.clone();
        let column = element(&rt, "source-article").rect;
        let hit = element(&rt, "minimap-highlight-hit-map-first").rect;
        rt.pointer_move(hit[0] + 10.0, hit[1] + 4.5);
        rt.frame(0.0);
        rt.frame(0.1);
        assert!(
            rt.find("minimap-highlight-context-preview").is_none(),
            "passing over a marker should not flash a preview"
        );
        rt.frame(0.3);
        rt.frame(0.0);
        assert!(rt.find("minimap-highlight-context-preview").is_some());
        let excerpt = element(&rt, "minimap-highlight-context-text");
        assert!(excerpt.text.as_deref().is_some_and(|s| {
            s.contains("Click a position on the minimap to jump straight there.")
        }));
        assert!(
            excerpt.rect[3] > 40.0 && excerpt.rect[2] <= 280.0,
            "the shared excerpt should wrap and retain its padding"
        );
        assert_eq!(rt.state.reader.scroll.get(), before);
        assert_eq!(rt.state.annotations.selected, selected);
        assert_eq!(element(&rt, "source-article").rect, column);
        assert_eq!(rt.state.reader.sources["one"].1, source);
        assert!(
            element(&rt, "reader-minimap-hint").opacity < 0.01,
            "the heading hint should not compete with a passage preview"
        );
        let track = element(&rt, "reader-minimap-track").rect;
        rt.pointer_down(hit[0] + 10.0, hit[1] + 4.5);
        rt.pointer_move(hit[0] + 10.0, track[1] + track[3] * 0.7);
        rt.pointer_up(hit[0] + 10.0, track[1] + track[3] * 0.7);
        frames(&mut rt);
        assert!(
            rt.find("minimap-highlight-context-preview").is_none(),
            "dragging should dismiss the passage preview"
        );
        assert!(
            rt.state.reader.scroll.get()[1] > rt.state.reader.max_scroll.get()[1] * 0.4,
            "marker hit targets must preserve rail dragging"
        );
        let last = element(&rt, "minimap-highlight-hit-map-last").rect;
        assert!(rt.find("minimap-note-map-last").is_some());
        rt.pointer_move(last[0] + 10.0, last[1] + 4.5);
        rt.frame(0.0);
        rt.frame(0.3);
        rt.frame(0.0);
        assert!(rt.find("minimap-highlight-context-preview").is_some());
        assert!(
            element(&rt, "minimap-highlight-context-text")
                .text
                .as_deref()
                .is_some_and(|s| {
                    s.contains("Hover over a highlight marker to read a preview of the passage.")
                })
        );
        rt.pointer_move(column[0] + 80.0, 250.0);
        frames(&mut rt);
        assert!(
            rt.find("minimap-highlight-context-preview").is_none(),
            "leaving a marker should dismiss its context"
        );

        let expected_offset = |rt: &Runtime<State>, id: &str| {
            let track = element(rt, "reader-minimap-track").rect;
            let marker = element(rt, id).rect;
            let viewport = element(rt, &rt.state.selected_reader_key()).rect;
            let maximum = rt.state.reader.max_scroll.get()[1];
            ((marker[1] - track[1]) / track[3] * (maximum + viewport[3])
                - super::reader::EDGE_FADE)
                .clamp(0.0, maximum)
        };
        click(&mut rt, last[0] + 10.0, last[1] + last[3] * 0.5);
        let offset = rt.state.reader.scroll.get()[1];
        assert!((offset - expected_offset(&rt, "minimap-highlight-map-last")).abs() < 2.0);
        assert!(rt.find("minimap-highlight-context-preview").is_none());

        rt.update(|_, tx| tx.focus("minimap-highlight-hit-map-first", true));
        frames(&mut rt);
        assert!(element(&rt, "minimap-highlight-hit-map-first").focused);
        press(&mut rt, Key::Enter);
        let offset = rt.state.reader.scroll.get()[1];
        assert!((offset - expected_offset(&rt, "minimap-highlight-map-first")).abs() < 2.0);
        assert_eq!(rt.state.annotations.selected, selected);
        assert_eq!(rt.state.reader.sources["one"].1, source);
    }
}

#[test]
fn book_minimap_clicks_the_same_chapter_after_resize_and_reflow() {
    use crate::client::BookSection;

    let mut source = String::from("📖 Publication details.\n\n");
    let mut sections = vec![BookSection {
        title: "Front Matter".into(),
        start: 0,
        page: 3,
        outline: false,
    }];
    for number in 1..=15 {
        let title = if number == 12 {
            "12. Everything Has to Be Entered".into()
        } else {
            format!("{number}. Chapter {number}")
        };
        sections.push(BookSection {
            title: title.clone(),
            start: source.encode_utf16().count(),
            page: if number == 12 { 167 } else { number * 14 },
            outline: true,
        });
        source.push_str(&title);
        for _ in 0..(3 + number % 3) {
            source.push_str("\n\nThe shape of each chapter follows its actual paragraph and line wrapping. Reflow this book to change each chapter’s measured position on the map.");
        }
        source.push_str("\n\n");
    }
    sections.push(BookSection {
        title: "Study guide".into(),
        start: source.encode_utf16().count(),
        page: 222,
        outline: false,
    });
    source.push_str("Study guide\n\nStart with a small step.");
    let mut rt = scene(false, 1120.0);
    let id = rt.state.reader.selected.clone().unwrap();
    let key = rt.state.library.document(&id).unwrap().source_key.clone();
    rt.update(|state, tx| {
        state.insert_source(id.clone(), key.clone(), source.clone());
        state.book_outline_received(id.clone(), key.clone(), crate::book_outline::Presentation {
            sections,
            cover_start: None,
            pdf: None,
        }, tx);
    });
    frames(&mut rt);
    let chapter_count = rt
        .state
        .reader
        .book_anchors
        .iter()
        .filter(|anchor| anchor.kind == crate::book_outline::Kind::Chapter)
        .count();
    assert_eq!(chapter_count, 15);
    element(&rt, "minimap-boundary-front matter");
    element(&rt, "minimap-boundary-back matter");
    let anchor = rt.state.reader.book_anchors[12].clone();
    let block = format!("source-markdown/b{}", anchor.block);
    let previous = format!("source-markdown/b{}", anchor.block - 1);
    assert_eq!(anchor.page, 167);

    for viewport in [(1120.0, 760.0), (960.0, 710.0)] {
        rt.set_viewport(viewport, 1.0);
        rt.update(|state, tx| {
            let mut settings = state.appearance.reader;
            settings.text_size = crate::reader_settings::TextSize::Large;
            state.set_reader_settings(settings, tx);
        });
        frames(&mut rt);
        let rect = element(&rt, "minimap-chapter-12").rect;
        let bracket = element(&rt, "reader-minimap-viewport-bracket").rect;
        assert_eq!(element(&rt, "reader-minimap-window").rect[3], LOUPE_HEIGHT);
        let ink = element(&rt, "minimap-ink").rect;
        let pane = element(&rt, &rt.state.selected_reader_key()).rect;
        let article = element(&rt, "source-article").rect;
        assert!(
            ((ink[0] - pane[0]) - (article[0] - ink[0] - ink[2])).abs() < 0.1,
            "the chapter ticks must leave the ink centered in the reader gutter"
        );
        assert!(
            rect[0] + rect[2] < ink[0],
            "chapter controls have their own lane"
        );
        assert!(bracket[0] + bracket[2] < rect[0]);
        let point = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        rt.pointer_move(point.0, point.1);
        frames(&mut rt);
        assert!(
            element(&rt, "reader-minimap-hint-text")
                .text
                .as_deref()
                .is_some_and(
                    |text| text.contains("Everything Has to Be Entered") && text.contains("167")
                )
        );
        click(&mut rt, point.0, point.1);
        let reader = element(&rt, &rt.state.selected_reader_key()).rect;
        let heading = element(&rt, &block);
        let prior = element(&rt, &previous).rect;
        assert_eq!((heading.role, heading.level), ("heading", Some(2)));
        assert_eq!(
            heading.text.as_deref(),
            Some("12. Everything Has to Be Entered")
        );
        assert!(heading.rect[1] - (prior[1] + prior[3]) >= 23.0);
        assert!(
            (heading.rect[1] - reader[1] - super::reader::EDGE_FADE).abs() < 3.0,
            "chapter at {:?}, reader at {:?}",
            heading.rect,
            reader
        );
        let active = element(&rt, "reader-minimap-active-chapter").rect;
        assert!((active[1] + active[3] / 2.0 - point.1).abs() < 3.0);
    }
    assert_eq!(rt.state.reader.sources[&id].1, source);
}
