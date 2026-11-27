//! Acceptance checks exercise the registry installed in the real application.
//! No setup hook, Keychain session, cache, or live account is started here.
use crate::State;
use rune::{App, AppSpec, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use std::{collections::HashSet, rc::Rc, sync::Arc};

const STEP: f64 = 1.0 / 120.0;

fn live_sample() -> State {
    let mut state = State::default();
    crate::scenes::library_scene(&mut state);
    let source = (0..80)
        .map(|i| {
            format!("Paragraph {i} belongs to the library underneath the component playground.\n\n")
        })
        .collect::<String>();
    state.reader.sources.get_mut("one").unwrap().1 = source;
    state.update_source();
    state.connection.session.as_mut().unwrap().access_token = "fixture-live-session-marker".into();
    state.library.documents[0].title = "Live library sentinel".into();
    state.reader.scroll.set([0.0, 144.0]);
    state.appearance.settings.variant = crate::theme::ThemeVariant::Slate;
    state
}

fn runtime(dark: bool) -> Runtime<State> {
    let mut spec = AppSpec::new(
        "Savit component acceptance",
        (1600.0, 1000.0),
        live_sample,
        crate::ui::view,
    );
    spec.on_key = Some(crate::on_key);
    let mut rt = App::new(spec)
        .playground(crate::playground::build())
        .headless_runtime((1600.0, 1000.0), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt
}

fn advance(rt: &mut Runtime<State>, seconds: f64) {
    for _ in 0..(seconds / STEP).ceil() as usize {
        rt.frame(STEP);
    }
}

fn inventory() -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> {
    crate::playground::INVENTORY
        .iter()
        .chain(crate::playground::components())
}

fn in_stage(element: &ElementInfo) -> bool {
    element.path.split('/').any(|part| {
        part.strip_prefix("playground-stage-")
            .is_some_and(|generation| generation.parse::<u64>().is_ok())
    })
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing control {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn gallery_zoom_reverses_to_the_original_document_and_collection_tiles() {
    fn assert_landed(tile: ElementInfo, original: [f32; 4]) {
        assert_eq!(tile.target, original);
        for (actual, expected) in tile.rect.into_iter().zip(original) {
            assert!((actual - expected).abs() < 0.1, "{actual} vs {expected}");
        }
    }

    let mut rt = runtime(false);
    for (variant, card) in [
        ("Documents", "zoom-document-1"),
        ("Collections", "zoom-collection-2"),
    ] {
        rt.open_playground("Sources/Gallery zoom", Some(variant));
        advance(&mut rt, 1.0);
        let thumb = format!("{card}-thumbnail");
        let hero = format!("{card}-hero");
        let original = rt.playground_element(&thumb).unwrap().target;

        click(&mut rt, card);
        advance(&mut rt, 0.12);
        let zoom = rt.playground_element(&hero).unwrap();
        assert!(zoom.rect[2] > original[2] && zoom.rect[2] < zoom.target[2]);
        let outgoing_grid = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("zoom-gallery") && element.exiting)
            .unwrap();
        assert!(outgoing_grid.opacity > 0.0 && outgoing_grid.opacity < 1.0);

        if variant == "Collections" {
            advance(&mut rt, 1.0);
            let document = "zoom-document-2-thumbnail";
            let member = rt.playground_element(document).unwrap().target;
            click(&mut rt, "zoom-document-2");
            advance(&mut rt, 1.0);
            assert!(rt.playground_element("zoom-document-2-hero").is_some());
            click(&mut rt, "zoom-back");
            advance(&mut rt, 1.0);
            assert_landed(rt.playground_element(document).unwrap(), member);
            assert!(rt.playground_element(&hero).is_some());
        }

        click(&mut rt, "zoom-back");
        advance(&mut rt, 0.12);
        assert!(rt.playground_element(&thumb).unwrap().rect[2] > original[2]);
        advance(&mut rt, 1.0);
        assert_landed(rt.playground_element(&thumb).unwrap(), original);
        assert!(rt.playground_element(&hero).is_none());
    }
}

fn grouping_point(rt: &Runtime<State>, key: &str) -> (f32, f32) {
    let [x, y, w, h] = rt.playground_element(key).unwrap().visible;
    assert!(w > 0.0 && h > 0.0, "{key} is clipped");
    (x + w / 2.0, y + h / 2.0)
}

fn hold_grouping_card(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = grouping_point(rt, key);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    advance(rt, 0.55);
    assert!(rt.playground_element("grouping-done").is_some());
    rt.pointer_up(x, y);
    rt.frame(STEP);
}

fn grouping_modified_click(rt: &mut Runtime<State>, key: &str, modifiers: Mods) {
    rt.physical_input(rune::PhysicalInput::Modifiers(modifiers));
    click(rt, key);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    rt.frame(STEP);
}

fn start_gallery_marquee(rt: &mut Runtime<State>, card: &str) -> (f32, f32) {
    let [x, y, _, _] = rt.playground_element(card).unwrap().visible;
    let start = (x - 6.0, y + 4.0);
    rt.pointer_move(start.0, start.1);
    rt.pointer_down(start.0, start.1);
    start
}

fn assert_gallery_selection(rt: &Runtime<State>, selected: &[usize]) {
    for index in 1..=3 {
        assert_eq!(
            rt.playground_element(&format!("grouping-selected-{index}"))
                .is_some(),
            selected.contains(&index),
            "card {index} selection",
        );
    }
    if selected.is_empty() {
        assert!(rt.playground_element("grouping-selection-count").is_none());
    } else {
        assert_eq!(
            rt.playground_element("grouping-selection-count")
                .unwrap()
                .text,
            Some(format!("{} selected", selected.len())),
        );
    }
}

fn hover_grouping_drop(rt: &mut Runtime<State>, source: &str, target: &str) -> (f32, f32) {
    let (x, y) = grouping_point(rt, source);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    let (x, y) = grouping_point(rt, target);
    rt.pointer_move(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drag-preview").is_some());
    assert!(
        rt.playground_element("grouping-drop-target")
            .unwrap()
            .path
            .contains(target)
    );
    (x, y)
}

#[test]
fn gallery_grouping_creates_folders_and_moves_cards_into_existing_folders() {
    let mut rt = runtime(false);
    let live = snapshot(&rt.state);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-card-2");
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drag-preview").is_none());
    assert!(rt.playground_element("grouping-card-1").is_none());
    assert!(rt.playground_element("grouping-card-2").is_none());
    assert_eq!(
        rt.playground_element("grouping-folder-1")
            .unwrap()
            .label
            .as_deref(),
        Some("New Collection · 2 sources")
    );

    click(&mut rt, "grouping-folder-1");
    assert!(rt.playground_element("grouping-card-1").is_some());
    assert!(rt.playground_element("grouping-card-2").is_some());
    assert!(rt.playground_element("grouping-card-3").is_none());
    click(&mut rt, "grouping-back");

    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-3", "grouping-folder-0");
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-card-3").is_none());
    assert_eq!(
        rt.playground_element("grouping-folder-0")
            .unwrap()
            .label
            .as_deref(),
        Some("Field notes · 2 sources")
    );
    click(&mut rt, "grouping-folder-0");
    assert!(rt.playground_element("grouping-card-0").is_some());
    assert!(rt.playground_element("grouping-card-3").is_some());

    click(&mut rt, "grouping-reset");
    assert!(rt.playground_element("grouping-folder-1").is_none());
    assert!(rt.playground_element("grouping-card-3").is_some());
    assert_eq!(
        rt.playground_element("grouping-folder-0")
            .unwrap()
            .label
            .as_deref(),
        Some("Field notes · 1 source")
    );
    assert_eq!(snapshot(&rt.state), live);
}

#[test]
fn gallery_grouping_handles_cancellation_and_drop_targets_in_compact_view() {
    let mut rt = runtime(true);
    rt.open_playground("Sources/Gallery grouping", None);
    click(&mut rt, "playground-size");
    if rt.popup_menu().is_some() {
        rt.resolve_popup(Some("1")).unwrap();
    }
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.playground_element("grouping-stage").unwrap().rect[2],
        360.0
    );
    let (x, y) = grouping_point(&rt, "grouping-card-1");
    rt.pointer_down(x, y);
    rt.pointer_move(x + 3.0, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drag-preview").is_none());
    rt.pointer_up(x + 3.0, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-document").is_some());
    click(&mut rt, "grouping-back");
    let (x, y) = grouping_point(&rt, "grouping-card-1");

    let (target_x, target_y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-folder-0");
    let lift = rt.playground_element("grouping-drag-preview").unwrap().rect;
    let home = rt.playground_element("grouping-card-1").unwrap().rect;
    rt.key(Key::Escape.into());
    rt.frame(STEP);
    rt.pointer_up(target_x, target_y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drop-target").is_none());
    assert!(rt.playground_element("grouping-drag-preview").is_none());
    let returning = rt.playground_element("grouping-return-card-1").unwrap();
    assert!((returning.rect[0] - lift[0]).hypot(returning.rect[1] - lift[1]) < 3.0);
    assert!(!returning.focusable);
    advance(&mut rt, 0.12);
    let middle = rt.playground_element("grouping-return-card-1").unwrap();
    let from_home = |rect: [f32; 4]| (rect[0] - home[0]).hypot(rect[1] - home[1]);
    assert!(from_home(middle.rect) < from_home(lift), "{:?} did not move toward {:?}", middle.rect, home);
    advance(&mut rt, 0.4);
    assert!(rt.playground_element("grouping-return-card-1").is_none());
    assert_eq!(rt.playground_element("grouping-card-1").unwrap().rect, home);

    hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-folder-0");
    rt.pointer_move(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drop-target").is_none());
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-card-1").is_some());

    hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-folder-0");
    let [stage_x, stage_y, _, _] = rt.playground_element("grouping-stage").unwrap().rect;
    rt.pointer_up(stage_x + 4.0, stage_y + 4.0);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-card-1").is_some());
    assert!(rt.playground_element("grouping-status").is_none());
    assert_eq!(
        rt.playground_element("grouping-folder-0")
            .unwrap()
            .label
            .as_deref(),
        Some("Field notes · 1 source")
    );
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-card-2");
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-folder-1").is_some());
}

#[test]
fn gallery_grouping_cancel_returns_the_other_selected_cards_and_keeps_selection() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    hold_grouping_card(&mut rt, "grouping-card-1");
    click(&mut rt, "grouping-card-2");
    assert_gallery_selection(&rt, &[1, 2]);

    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-folder-0");
    rt.key(Key::Escape.into());
    rt.frame(STEP);
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-return-card-1").is_some());
    assert!(rt.playground_element("grouping-return-card-2").is_some());
    advance(&mut rt, 0.55);
    assert!(rt.playground_element("grouping-drag-return").is_none());
    assert_gallery_selection(&rt, &[1, 2]);
    assert!(rt.playground_element("grouping-folder-1").is_none());
}

#[test]
fn gallery_grouping_marquee_selection_moves_together_into_both_kinds_of_target() {
    let mut rt = runtime(false);
    let live = snapshot(&rt.state);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);

    for (target, folder, label) in [
        (
            "grouping-folder-0",
            "grouping-folder-0",
            "Field notes · 3 sources",
        ),
        (
            "grouping-card-3",
            "grouping-folder-1",
            "New Collection · 3 sources",
        ),
    ] {
        start_gallery_marquee(&mut rt, "grouping-card-1");
        let (x, y) = grouping_point(&rt, "grouping-card-2");
        rt.pointer_move(x, y);
        rt.frame(STEP);
        assert!(rt.playground_element("grouping-marquee").is_some());
        assert_gallery_selection(&rt, &[1, 2]);

        let (first_x, first_y) = grouping_point(&rt, "grouping-card-1");
        rt.pointer_move(first_x, first_y);
        rt.frame(STEP);
        assert_gallery_selection(&rt, &[1]);
        rt.pointer_up(x, y);
        rt.frame(STEP);
        assert!(rt.playground_element("grouping-marquee").is_none());
        assert_gallery_selection(&rt, &[1, 2]);

        rt.pointer_move(first_x, first_y);
        rt.pointer_down(first_x, first_y);
        rt.pointer_move(x, y);
        rt.frame(STEP);
        assert!(rt.playground_element("grouping-drop-target").is_none());
        assert!(rt.playground_element("grouping-drag-card-2").is_some());
        assert!(rt.playground_element("grouping-drag-count").is_none());
        rt.pointer_up(x, y);
        rt.frame(STEP);
        assert_gallery_selection(&rt, &[1, 2]);

        let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-2", target);
        rt.pointer_up(x, y);
        rt.frame(STEP);
        assert_gallery_selection(&rt, &[]);
        assert!(rt.playground_element("grouping-card-1").is_none());
        assert!(rt.playground_element("grouping-card-2").is_none());
        assert_eq!(
            rt.playground_element(folder).unwrap().label.as_deref(),
            Some(label)
        );
        click(&mut rt, folder);
        assert!(rt.playground_element("grouping-card-1").is_some());
        assert!(rt.playground_element("grouping-card-2").is_some());
        click(&mut rt, "grouping-reset");
    }
    assert_eq!(snapshot(&rt.state), live);
}

#[test]
fn gallery_grouping_gathers_the_cards_before_revealing_the_collection_pocket() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-card-2");
    let proxy = rt.playground_element("grouping-drag-preview").unwrap().rect;
    let target = rt.playground_element("grouping-card-2").unwrap().rect;
    let neighbor = rt.playground_element("grouping-card-3").unwrap().rect;
    let grid_top = rt.playground_element("grouping-scroll").unwrap().rect[1];
    rt.pointer_up(x, y);
    rt.frame(0.0);

    let flight = rt.playground_element("collection-paper-looking").unwrap();
    for axis in 0..2 {
        assert!((flight.rect[axis] - proxy[axis]).abs() < 1.0);
    }
    assert_eq!(
        rt.playground_element("collection-paper-skies")
            .unwrap()
            .rect,
        target
    );
    assert_eq!(
        rt.playground_element("grouping-pocket-1").unwrap().opacity,
        0.0
    );
    advance(&mut rt, 0.08);
    assert_ne!(
        rt.playground_element("collection-paper-looking")
            .unwrap()
            .rect,
        flight.rect
    );
    assert_eq!(
        rt.playground_element("grouping-pocket-1").unwrap().opacity,
        0.0
    );

    advance(&mut rt, 0.34);
    let pocket = rt.playground_element("grouping-pocket-1").unwrap();
    assert!(pocket.opacity > 0.0 && pocket.opacity < 1.0);
    assert!(
        rt.playground_element("collection-paper-skies")
            .unwrap()
            .scale
            < 1.0
    );
    assert_eq!(
        rt.playground_element("grouping-folder-1").unwrap().rect,
        target
    );
    assert_eq!(
        rt.playground_element("grouping-card-3").unwrap().rect,
        neighbor
    );

    advance(&mut rt, 0.18);
    assert_eq!(
        rt.playground_element("grouping-folder-1").unwrap().rect,
        target
    );
    assert_eq!(
        rt.playground_element("grouping-card-3").unwrap().rect,
        neighbor
    );

    advance(&mut rt, 0.16);
    assert_eq!(
        rt.playground_element("grouping-pocket-1").unwrap().opacity,
        1.0
    );
    let folder = rt.playground_element("grouping-folder-1").unwrap();
    assert!(folder.target[0] < folder.rect[0] && folder.rect[0] < target[0]);
    let card = rt.playground_element("grouping-card-3").unwrap();
    assert!(card.target[0] < card.rect[0] && card.rect[0] < neighbor[0]);
    assert!(rt.playground_element("grouping-status").is_none());
    assert_eq!(
        rt.playground_element("grouping-scroll").unwrap().rect[1],
        grid_top
    );
    advance(&mut rt, 0.3);
    assert!(rt.playground_element("collection-paper-looking").is_some());
    assert!(rt.playground_element("collection-paper-skies").is_some());
    click(&mut rt, "grouping-folder-1");
    assert!(rt.playground_element("grouping-card-1").is_some());
    assert!(rt.playground_element("grouping-card-2").is_some());
}

#[test]
fn gallery_grouping_reduced_motion_shows_the_complete_collection_immediately() {
    let mut rt = runtime(true);
    rt.open_playground("Sources/Gallery grouping", None);
    click(&mut rt, "playground-reduce-motion");
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-card-2");
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert_eq!(
        rt.playground_element("grouping-pocket-1").unwrap().opacity,
        1.0
    );
    assert!(rt.playground_element("collection-paper-looking").is_some());
    assert!(rt.playground_element("collection-paper-skies").is_some());
}

#[test]
fn gallery_grouping_marquee_and_command_click_hold_selection_in_compact_view() {
    let mut rt = runtime(true);
    rt.open_playground("Sources/Gallery grouping", None);
    click(&mut rt, "playground-size");
    if rt.popup_menu().is_some() {
        rt.resolve_popup(Some("1")).unwrap();
    }
    advance(&mut rt, 0.2);
    hold_grouping_card(&mut rt, "grouping-card-1");
    assert_gallery_selection(&rt, &[1]);

    let blank = start_gallery_marquee(&mut rt, "grouping-card-2");
    let (x, y) = grouping_point(&rt, "grouping-card-3");
    rt.pointer_move(x, y);
    rt.frame(STEP);
    assert_gallery_selection(&rt, &[2, 3]);
    rt.key(Key::Escape.into());
    rt.frame(STEP);
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert_gallery_selection(&rt, &[1]);
    assert!(rt.playground_element("grouping-marquee").is_none());

    rt.physical_input(rune::PhysicalInput::Modifiers(Mods {
        cmd: true,
        logo: true,
        ..Mods::default()
    }));
    click(&mut rt, "grouping-card-2");
    assert_gallery_selection(&rt, &[1, 2]);
    click(&mut rt, "grouping-card-1");
    assert_gallery_selection(&rt, &[2]);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));

    rt.pointer_move(blank.0, blank.1);
    rt.pointer_down(blank.0, blank.1);
    rt.pointer_up(blank.0, blank.1);
    rt.frame(STEP);
    assert_gallery_selection(&rt, &[]);
}

#[test]
fn gallery_grouping_click_opens_and_holding_enables_shift_and_option_selection() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);

    click(&mut rt, "grouping-card-1");
    assert!(rt.playground_element("grouping-document").is_some());
    assert!(rt.playground_element("grouping-done").is_none());
    click(&mut rt, "grouping-back");

    let (x, y) = grouping_point(&rt, "grouping-card-1");
    rt.pointer_down(x, y);
    advance(&mut rt, 0.15);
    rt.key(Key::Escape.into());
    rt.pointer_up(x, y);
    advance(&mut rt, 0.5);
    assert!(rt.playground_element("grouping-document").is_none());
    assert_gallery_selection(&rt, &[]);

    hold_grouping_card(&mut rt, "grouping-card-1");
    assert_gallery_selection(&rt, &[1]);
    click(&mut rt, "grouping-card-2");
    assert_gallery_selection(&rt, &[1, 2]);
    click(&mut rt, "grouping-card-2");
    assert_gallery_selection(&rt, &[1]);

    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    grouping_modified_click(&mut rt, "grouping-card-3", shift);
    assert_gallery_selection(&rt, &[1, 2, 3]);
    grouping_modified_click(&mut rt, "grouping-card-2", shift);
    assert_gallery_selection(&rt, &[1, 2]);

    let option = Mods {
        alt: true,
        ..Mods::default()
    };
    grouping_modified_click(&mut rt, "grouping-card-2", option);
    grouping_modified_click(&mut rt, "grouping-card-3", option);
    assert_gallery_selection(&rt, &[1, 3]);
    click(&mut rt, "grouping-done");
    assert_gallery_selection(&rt, &[]);
    click(&mut rt, "grouping-card-3");
    assert!(rt.playground_element("grouping-document").is_some());
}

#[test]
fn gallery_grouping_drag_preview_keeps_the_same_grab_point() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    let [x, y, _, _] = rt.playground_element("grouping-card-1").unwrap().rect;
    let grab = (41.0, 67.0);
    rt.pointer_move(x + grab.0, y + grab.1);
    rt.pointer_down(x + grab.0, y + grab.1);
    for (pointer_x, pointer_y) in [(x + 63.0, y + 103.0), (x + 440.0, y + 400.0)] {
        rt.pointer_move(pointer_x, pointer_y);
        rt.frame(STEP);
        let preview = rt.playground_element("grouping-drag-preview").unwrap();
        assert!((preview.rect[0] + grab.0 * preview.scale - pointer_x).abs() < 0.5);
        assert!((preview.rect[1] + grab.1 * preview.scale - pointer_y).abs() < 0.5);
    }
    rt.key(Key::Escape.into());
    rt.frame(STEP);
    assert!(rt.playground_element("grouping-drag-preview").is_none());
}

#[test]
fn gallery_grouping_multi_card_pickup_gathers_without_snapping_the_grab_point() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    hold_grouping_card(&mut rt, "grouping-card-1");
    click(&mut rt, "grouping-card-2");
    let front = rt.playground_element("grouping-card-1").unwrap().rect;
    let follower = rt.playground_element("grouping-card-2").unwrap().rect;

    let (grab_x, grab_y) = (43.0, 67.0);
    let (x, y) = (front[0] + grab_x, front[1] + grab_y);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    let (x, y) = (x + 14.0, y + 10.0);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    let first = rt.playground_element("grouping-drag-preview").unwrap();
    assert!((first.scale - 1.0).abs() < 0.01);
    assert_eq!(
        rt.playground_element("grouping-drag-card-2").unwrap().rect,
        follower
    );

    advance(&mut rt, 0.07);
    let middle = rt.playground_element("grouping-drag-preview").unwrap();
    assert!((middle.scale - 1.0).abs() < 0.01);
    assert_eq!(middle.rect[2..], front[2..]);
    assert!(middle.radius > 0.0);
    assert!((middle.rect[0] + grab_x * middle.scale - x).abs() < 0.5);
    assert!((middle.rect[1] + grab_y * middle.scale - y).abs() < 0.5);
    let following = rt.playground_element("grouping-drag-card-2").unwrap();
    assert!(following.rect[0] < follower[0] && following.rect[0] > middle.rect[0]);
    assert_eq!(following.rect[2..], follower[2..]);

    advance(&mut rt, 0.2);
    let parked = rt.playground_element("grouping-drag-preview").unwrap();
    assert!((parked.scale - 1.0).abs() < 0.01);
    assert!((parked.rect[0] + grab_x * parked.scale - x).abs() < 0.5);
    assert!((parked.rect[1] + grab_y * parked.scale - y).abs() < 0.5);
    let spacing = |rt: &Runtime<State>| {
        let front = rt.playground_element("grouping-drag-preview").unwrap();
        let follower = rt.playground_element("grouping-drag-card-2").unwrap();
        follower.rect[0] - front.rect[0]
    };
    assert!(
        spacing(&rt) > 25.0,
        "the follower is still gathering after the front has settled"
    );
    advance(&mut rt, 0.23);
    assert!(spacing(&rt) > 11.0);
    advance(&mut rt, 0.50);
    assert!((spacing(&rt) - 9.0).abs() < 0.5);
}

#[test]
fn gallery_grouping_moving_lead_does_not_drag_the_followers_origins() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    hold_grouping_card(&mut rt, "grouping-card-1");
    click(&mut rt, "grouping-card-2");
    let [left, top, _, _] = rt.playground_element("grouping-card-1").unwrap().rect;
    let (grab_x, grab_y) = (42.0, 62.0);
    let (x, y) = (left + grab_x, top + grab_y);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 24.0, y);
    advance(&mut rt, 0.09);
    assert!(rt.playground_element("grouping-drop-target").is_none());

    let before = rt.playground_element("grouping-drag-card-2").unwrap().rect;
    let (pointer_x, pointer_y) = (x - 110.0, y + 80.0);
    rt.pointer_move(pointer_x, pointer_y);
    rt.frame(0.0);
    assert!(
        rt.playground_element("grouping-drop-target")
            .unwrap()
            .path
            .contains("grouping-folder-0")
    );
    let lead = rt.playground_element("grouping-drag-preview").unwrap();
    let follow = rt.playground_element("grouping-drag-card-2").unwrap();
    assert!((lead.rect[0] + grab_x * lead.scale - pointer_x).abs() < 0.5);
    assert!((lead.rect[1] + grab_y * lead.scale - pointer_y).abs() < 0.5);
    assert!((follow.rect[0] - before[0]).abs() < 0.5);
    assert!((follow.rect[1] - before[1]).abs() < 0.5);
    assert_eq!(follow.rect[2..], before[2..]);

    advance(&mut rt, 0.23);
    let traveling = rt.playground_element("grouping-drag-card-2").unwrap().rect;
    assert!(traveling[0] < follow.rect[0]);
    assert!(traveling[0] > pointer_x - grab_x + 9.0);
    advance(&mut rt, 0.76);
    let landed = rt.playground_element("grouping-drag-card-2").unwrap().rect;
    assert!((landed[0] - (pointer_x - grab_x + 9.0)).abs() < 0.5);
    assert!((landed[1] - (pointer_y - grab_y + 9.0)).abs() < 0.5);
}

#[test]
fn gallery_grouping_stack_resists_direction_changes_then_releases_the_force() {
    let mut rt = runtime(false);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    hold_grouping_card(&mut rt, "grouping-card-1");
    click(&mut rt, "grouping-card-2");
    let [left, top, _, _] = rt.playground_element("grouping-card-1").unwrap().rect;
    let (grab_x, grab_y) = (42.0, 62.0);
    let (x, y) = (left + grab_x, top + grab_y);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 12.0, y);
    advance(&mut rt, 1.0);

    let relative = |rt: &Runtime<State>| {
        let front = rt.playground_element("grouping-drag-preview").unwrap();
        let follower = rt.playground_element("grouping-drag-card-2").unwrap();
        follower.rect[0] - front.rect[0]
    };
    let neutral = relative(&rt);
    assert!((neutral - 9.0).abs() < 0.5);
    rt.pointer_move(x + 90.0, y);
    advance(&mut rt, 0.045);
    assert!(relative(&rt) < neutral - 3.0);
    let front = rt.playground_element("grouping-drag-preview").unwrap();
    assert!(front.scale < 1.0);
    assert!((front.rect[0] + grab_x * front.scale - (x + 90.0)).abs() < 0.5);
    assert!((front.rect[1] + grab_y * front.scale - y).abs() < 0.5);

    rt.pointer_move(x + 20.0, y);
    advance(&mut rt, 0.05);
    assert!(relative(&rt) > neutral + 3.0);
    advance(&mut rt, 0.28);
    assert!((relative(&rt) - neutral).abs() < 0.5);
}

#[test]
fn gallery_grouping_existing_folder_accepts_the_visible_card_before_reflow() {
    let mut rt = runtime(true);
    rt.open_playground("Sources/Gallery grouping", None);
    advance(&mut rt, 0.2);
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-1", "grouping-card-3");
    rt.pointer_up(x, y);
    advance(&mut rt, 1.22);

    let folder = rt.playground_element("grouping-folder-1").unwrap().rect;
    let (x, y) = hover_grouping_drop(&mut rt, "grouping-card-2", "grouping-folder-1");
    advance(&mut rt, 0.09);
    let drag = rt.playground_element("grouping-drag-preview").unwrap().rect;
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let paper = rt
        .playground_element("collection-paper-skies")
        .unwrap()
        .rect;
    assert!((paper[0] - drag[0]).abs() < 1.0 && (paper[1] - drag[1]).abs() < 1.0);
    assert_eq!(
        rt.playground_element("grouping-pocket-1").unwrap().opacity,
        1.0
    );
    advance(&mut rt, 0.14);
    let held = rt.playground_element("grouping-folder-1").unwrap().rect;
    for (actual, before) in held.into_iter().zip(folder) {
        assert!((actual - before).abs() < 0.5);
    }
    assert_ne!(
        rt.playground_element("collection-paper-skies")
            .unwrap()
            .rect,
        paper
    );

    advance(&mut rt, 0.42);
    assert!((rt.playground_element("grouping-folder-1").unwrap().rect[0] - folder[0]).abs() < 0.5);
    advance(&mut rt, 0.20);
    let shifting = rt.playground_element("grouping-folder-1").unwrap();
    assert!(shifting.target[0] < shifting.rect[0] && shifting.rect[0] < folder[0]);
    advance(&mut rt, 0.35);
    click(&mut rt, "grouping-folder-1");
    for index in 1..=3 {
        assert!(
            rt.playground_element(&format!("grouping-card-{index}"))
                .is_some()
        );
    }
}

#[derive(Debug, PartialEq)]
struct LiveSnapshot {
    documents: serde_json::Value,
    session: serde_json::Value,
    sources: std::collections::HashMap<String, (String, String)>,
    selected: Option<String>,
    reader: [f32; 2],
    list: [f32; 2],
    positions: crate::reading::Positions,
    theme: crate::theme::ThemeSettings,
    reader_settings: crate::reader_settings::ReaderSettings,
    layout: crate::layout::LayoutSettings,
    epoch: u64,
}

fn snapshot(state: &State) -> LiveSnapshot {
    LiveSnapshot {
        documents: serde_json::to_value(&state.library.documents).unwrap(),
        session: serde_json::to_value(&state.connection.session).unwrap(),
        sources: state.reader.sources.clone(),
        selected: state.reader.selected.clone(),
        reader: state.reader.scroll.get(),
        list: state.library.scroll.get(),
        positions: state.reading.positions.clone(),
        theme: state.appearance.settings,
        reader_settings: state.appearance.reader,
        layout: state.appearance.layout,
        epoch: state.epoch.load(std::sync::atomic::Ordering::SeqCst),
    }
}

fn assert_isolated(rt: &Runtime<State>) {
    if let Some(stage) = rt.playground_state::<State>() {
        assert!(stage.demo, "Application components must run in sample mode");
        assert!(stage.app.is_none(), "Stage has no live menu/window handle");
        assert!(
            stage.waker.is_none(),
            "Stage setup must never start real workers"
        );
        assert!(
            stage.reading.writer.is_none(),
            "Stage has no reading-cache writer"
        );
        assert!(
            stage
                .connection
                .session
                .as_ref()
                .is_none_or(|s| s.access_token.is_empty())
        );
        assert!(!Arc::ptr_eq(&stage.epoch, &rt.state.epoch));
        assert!(!Rc::ptr_eq(&stage.reader.scroll, &rt.state.reader.scroll));
        assert!(
            !stage
                .library
                .documents
                .iter()
                .any(|d| d.title == "Live library sentinel")
        );
    }
}

#[test]
fn every_inventory_story_and_named_state_renders_in_light_and_dark_without_live_state() {
    let mut names = HashSet::new();
    for (path, variants) in inventory() {
        assert!(names.insert(*path), "Duplicate inventory path {path}");
        assert!(
            path.contains('/'),
            "Inventory entries need a discoverable family"
        );
        let mut unique = HashSet::new();
        for variant in *variants {
            assert!(
                unique.insert(*variant),
                "Duplicate variant {path}/{variant}"
            );
        }
    }
    for dark in [false, true] {
        let mut rt = runtime(dark);
        let before = snapshot(&rt.state);
        for (path, variants) in inventory() {
            let states: Vec<_> = if variants.is_empty() {
                vec![None]
            } else {
                variants.iter().map(|v| Some(*v)).collect()
            };
            for variant in states {
                rt.open_playground(path, variant);
                rt.frame(STEP);
                assert_isolated(&rt);
                assert!(
                    rt.elements().iter().any(|e| in_stage(e)
                        && !e.exiting
                        && e.rect[2] > 0.0
                        && e.rect[3] > 0.0
                        && (e.text.is_some() || e.label.is_some() || e.role == "textbox")),
                    "{path} / {variant:?} has no rendered component content"
                );
                assert_eq!(
                    snapshot(&rt.state),
                    before,
                    "{path} / {variant:?} changed the live app"
                );
                if rt.find("playground-trigger-p").is_some() {
                    rt.playground_trigger('p');
                    // Broad inventory coverage checks every state can be played.
                    // Focused motion checks below retain a 120 Hz frame budget.
                    for _ in 0..44 {
                        rt.frame(0.05);
                    }
                    assert_isolated(&rt);
                    assert_eq!(
                        snapshot(&rt.state),
                        before,
                        "Playback of {path} / {variant:?} changed the live app"
                    );
                }
            }
        }
        rt.update(|_, tx| tx.close_playground());
        rt.frame(0.0);
        assert!(rt.playground_state::<State>().is_none());
        assert_eq!(
            snapshot(&rt.state),
            before,
            "Back must restore the live library unchanged"
        );
    }
}

#[test]
fn native_filter_keyboard_navigation_and_back_do_not_change_the_library() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.update(|_, tx| tx.open_playground());
    rt.frame(0.0);
    rt.frame(0.0);
    click(&mut rt, "playground-filter");
    rt.key(KeyEvent {
        key: Key::Text("Overview".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("playground-filter")
                && e.text.as_deref() == Some("Overview"))
    );
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(
        rt.playground_element("overview-card").is_some(),
        "Return opens the filtered component"
    );
    rt.update(|_, tx| tx.close_playground());
    rt.frame(0.0);
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn live_controls_edit_the_fixture_and_replay_restores_the_selected_state() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.open_playground("Controls/Buttons", Some("Rest"));
    click(&mut rt, "primitive-button-0");
    assert_eq!(
        rt.playground_element("primitive-press-count")
            .unwrap()
            .text
            .as_deref(),
        Some("Activated 1 times")
    );
    rt.playground_trigger('r');
    assert_eq!(
        rt.playground_element("primitive-press-count")
            .unwrap()
            .text
            .as_deref(),
        Some("Activated 0 times")
    );
    rt.open_playground("Controls/Buttons", Some("Disabled"));
    let button = rt.playground_element("primitive-button-0").unwrap().rect;
    let (x, y) = (button[0] + button[2] / 2.0, button[1] + button[3] / 2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(
        rt.playground_element("primitive-press-count")
            .unwrap()
            .text
            .as_deref(),
        Some("Activated 0 times")
    );
    rt.open_playground("Controls/Text input", Some("Empty"));
    let input_point = rt.find("primitive-text-input").unwrap();
    let picked = rt.element_at(input_point.0, input_point.1);
    click(&mut rt, "primitive-text-input");
    assert!(
        rt.elements().iter().any(|e| in_stage(e) && e.focused),
        "Input click must focus its native editor: {:?}",
        (
            picked,
            rt.elements()
                .iter()
                .filter(|e| in_stage(e) && e.role == "textbox")
                .map(|e| (&e.path, e.inert, e.focusable, e.focused, e.rect))
                .collect::<Vec<_>>()
        )
    );
    rt.key(KeyEvent {
        key: Key::Text("https://example.com/fixture".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    click(&mut rt, "primitive-search-input");
    rt.key(KeyEvent {
        key: Key::Text("a different search".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    for (name, value) in [
        ("primitive-text-input", "https://example.com/fixture"),
        ("primitive-search-input", "a different search"),
    ] {
        assert!(
            rt.elements().iter().any(|e| in_stage(e)
                && (e.key.as_deref() == Some(name) || e.path.contains(&format!("/{name}/")))
                && e.text.as_deref() == Some(value)),
            "Each input keeps its independently typed value: {:?}",
            rt.elements()
                .iter()
                .filter(|e| in_stage(e) && (e.role == "textbox" || e.focused))
                .map(|e| (&e.path, &e.text, e.focused, e.rect, e.visible))
                .collect::<Vec<_>>()
        );
    }
    rt.playground_trigger('r');
    assert!(!rt.elements().iter().any(|e| in_stage(e)
        && matches!(
            e.text.as_deref(),
            Some("https://example.com/fixture" | "a different search")
        )));
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn native_preview_theme_and_size_controls_leave_app_preferences_untouched() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.open_playground("Controls/Buttons", Some("Rest"));
    let light = rt.playground_element("primitive-buttons").unwrap().fill;
    click(&mut rt, "playground-theme");
    advance(&mut rt, 0.3);
    let dark = rt.playground_element("primitive-buttons").unwrap().fill;
    assert_ne!(
        light, dark,
        "Native appearance control must change the real component's palette"
    );
    click(&mut rt, "playground-reduce-motion");
    rt.frame(STEP);
    let wide = rt.playground_element("primitive-buttons").unwrap().rect[2];
    click(&mut rt, "playground-size");
    if rt.popup_menu().is_some() {
        rt.resolve_popup(Some("1")).unwrap();
        rt.frame(0.0);
    }
    assert!(
        rt.playground_element("primitive-buttons").unwrap().rect[2] < wide,
        "Compact preview changes the actual staged layout"
    );
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn overview_playback_completes_and_stop_cancels_future_steps_without_touching_live_data() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.open_playground("Reader/Overview", Some("Empty"));
    assert!(rt.playground_state::<State>().unwrap().ai.summary.is_none());
    rt.playground_trigger('p');
    assert_eq!(
        rt.playground_state::<State>().unwrap().ai.status.as_deref(),
        Some("running")
    );
    advance(&mut rt, 0.55);
    assert!(rt.playground_element("overview-progress").is_some());
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.playground_state::<State>().unwrap().ai.status.as_deref(),
        Some("ready")
    );
    assert!(rt.playground_state::<State>().unwrap().ai.summary.is_some());
    rt.playground_trigger('x');
    advance(&mut rt, 0.6);
    assert!(
        rt.playground_state::<State>().unwrap().ai.overview_expanded,
        "Stop cancels the scheduled collapse"
    );
    rt.playground_trigger('r');
    assert!(
        rt.playground_state::<State>().unwrap().ai.summary.is_none(),
        "Replay restores the selected Empty state"
    );
    advance(&mut rt, 1.8);
    assert!(
        rt.playground_state::<State>().unwrap().ai.summary.is_none(),
        "A stopped generation cannot arrive after replay"
    );
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn import_receipts_play_locally_and_leaving_the_story_cancels_its_pending_completion() {
    let mut rt = runtime(true);
    let before = snapshot(&rt.state);
    rt.open_playground("Sources/Source rows", Some("Queued"));
    rt.playground_trigger('p');
    advance(&mut rt, 0.45);
    assert_eq!(
        rt.playground_state::<State>().unwrap().capture.imports["one"].stage,
        "processing"
    );
    rt.open_playground("Reader/Overview", Some("Ready"));
    advance(&mut rt, 1.2);
    rt.open_playground("Sources/Source rows", None);
    advance(&mut rt, 1.2);
    assert_eq!(
        rt.playground_state::<State>().unwrap().capture.imports["one"].stage,
        "processing",
        "A hidden fixture must not complete its retired script"
    );
    rt.playground_trigger('p');
    advance(&mut rt, 1.2);
    assert_eq!(
        rt.playground_state::<State>().unwrap().capture.imports["one"].stage,
        "completed"
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| in_stage(e) && e.key.as_deref() == Some("import-loading-shader")),
        "Completed import removes its live loading mark"
    );
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn attached_note_playback_uses_the_actual_editor_and_keeps_the_original_source() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.open_playground("Notes/Attached note", Some("Existing"));
    let source = rt
        .playground_state::<State>()
        .unwrap()
        .reader
        .sources
        .clone();
    rt.playground_trigger('p');
    assert!(rt.playground_element("passage-lens").is_some());
    advance(&mut rt, 0.6);
    assert!(
        rt.playground_state::<State>()
            .unwrap()
            .annotations
            .attached_open
    );
    advance(&mut rt, 0.5);
    assert_eq!(
        rt.playground_state::<State>()
            .unwrap()
            .annotations
            .draft
            .text,
        "A connection worth keeping beside the original passage."
    );
    advance(&mut rt, 0.7);
    let stage = rt.playground_state::<State>().unwrap();
    assert!(!stage.annotations.attached_open);
    assert!(
        stage
            .annotations
            .items
            .iter()
            .find(|mark| mark.id == "mark-two")
            .unwrap()
            .notes
            .iter()
            .any(|note| note.text == "A connection worth keeping beside the original passage."),
        "Saved notes: {:?}; selected {:?}; error {:?}",
        stage
            .annotations
            .items
            .iter()
            .map(|mark| (
                &mark.id,
                mark.notes.iter().map(|note| &note.text).collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>(),
        stage.annotations.selected,
        stage.annotations.error,
    );
    assert_eq!(stage.reader.sources, source);
    assert!(
        !stage.annotations.open,
        "Keeping an attached note never switches to Notebook"
    );
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn settings_entry_opens_the_same_native_inventory_and_back_preserves_settings() {
    let mut rt = runtime(false);
    rt.update(|state, tx| state.open_settings(tx));
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_into_view("settings-playground"));
    rt.frame(0.0);
    advance(&mut rt, 0.5);
    let before = snapshot(&rt.state);
    click(&mut rt, "settings-playground");
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("playground") && !e.exiting)
    );
    rt.update(|_, tx| tx.close_playground());
    rt.frame(0.0);
    assert_eq!(rt.state.page, crate::state::Page::Settings);
    assert!(rt.find("settings-page").is_some());
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn drop_feedback_toast_tracks_a_drag_and_the_placeholder_settles_in_place() {
    let mut rt = runtime(false);
    let before = snapshot(&rt.state);
    rt.open_playground("Feedback/Drop feedback", Some("Ready"));
    advance(&mut rt, 0.2);
    let (sx, sy) = rt.find("drop-sample-pdf").unwrap();
    let [x, y, w, h] = rt.playground_element("drop-feedback-library").unwrap().rect;
    let (dx, dy) = (x + w * 0.5, y + h * 0.5);

    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.pointer_move(dx, dy);
    rt.frame(STEP);
    assert!(rt.playground_element("drop-destination-label").is_some());
    assert!(rt.playground_element("drop-item-1-pdf").is_none());
    assert!(rt.playground_element("drop-progress-toast").is_none());
    rt.pointer_up(dx, dy);
    rt.frame(STEP);
    assert!(rt.playground_element("drop-destination-label").is_none());
    let pending = rt.playground_element("drop-item-1-pdf").unwrap();
    assert_eq!(pending.label.as_deref(), Some("Interview notes.pdf"));
    assert_eq!(
        rt.playground_element("drop-item-1-pdf-status")
            .unwrap()
            .label
            .as_deref(),
        Some("Uploading…")
    );
    assert_eq!(
        rt.playground_element("drop-toast-message")
            .unwrap()
            .label
            .as_deref(),
        Some("Interview notes.pdf")
    );
    assert!(
        rt.playground_element("drop-toast-detail-Uploading…")
            .is_some()
    );
    advance(&mut rt, 0.35);
    let bottom_phase = rt
        .playground_element("drop-dither-live-4-0")
        .unwrap()
        .loop_phase
        .unwrap();
    assert!(bottom_phase > 0.0);
    assert_eq!(
        rt.playground_element("drop-dither-live-4-4")
            .unwrap()
            .loop_phase,
        Some(0.0)
    );
    advance(&mut rt, 0.95);
    assert!(
        rt.playground_element("drop-dither-live-4-4")
            .unwrap()
            .loop_phase
            .unwrap()
            > bottom_phase
    );
    let extracting_toast = rt.playground_element("drop-progress-toast").unwrap();
    let dither = rt.playground_element("drop-toast-dither").unwrap();
    assert!(dither.inert);
    assert!(
        (dither.rect[1] + dither.rect[3] - extracting_toast.rect[1] - extracting_toast.rect[3])
            .abs()
            < 0.1
    );
    assert!(
        rt.playground_element("drop-toast-detail-Extracting text…")
            .is_some()
    );
    assert_eq!(
        rt.playground_element("drop-item-1-pdf-status")
            .unwrap()
            .label
            .as_deref(),
        Some("Extracting text…")
    );
    advance(&mut rt, 2.5);
    let ready = rt.playground_element("drop-item-1-pdf").unwrap();
    assert_eq!(ready.label.as_deref(), Some("Interview notes"));
    assert_eq!(ready.rect, pending.rect);
    assert!(rt.playground_element("drop-item-1-pdf-status").is_none());
    assert!(
        rt.playground_element("drop-toast-detail-Ready in Research")
            .is_some()
    );
    assert_eq!(
        rt.playground_element("drop-progress-toast").unwrap().rect,
        extracting_toast.rect
    );
    assert!(rt.playground_element("drop-toast-dither").is_none());
    advance(&mut rt, 3.5);
    assert!(rt.playground_element("drop-progress-toast").is_none());
    assert_eq!(snapshot(&rt.state), before);
}

#[test]
fn drop_feedback_batches_offscreen_toasts_and_retries_in_place() {
    let mut rt = runtime(true);
    rt.open_playground("Feedback/Drop feedback", Some("Ready"));
    rt.frame(STEP);
    click(&mut rt, "playground-size");
    if rt.popup_menu().is_some() {
        rt.resolve_popup(Some("1")).unwrap();
    }
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.playground_element("drop-feedback-stage").unwrap().rect[2],
        360.0
    );
    click(&mut rt, "drop-switch-workspace");
    click(&mut rt, "drop-sample-batch");
    assert!(rt.playground_element("drop-item-1-pdf").is_none());
    advance(&mut rt, 0.4);
    let toast = rt.playground_element("drop-progress-toast").unwrap();
    assert_eq!(toast.visible[2], toast.rect[2]);
    assert_eq!(
        rt.playground_element("drop-toast-message")
            .unwrap()
            .label
            .as_deref(),
        Some("3 files")
    );
    assert!(
        rt.playground_element("drop-toast-detail-Uploading…")
            .is_some()
    );
    click(&mut rt, "drop-toast-action");
    advance(&mut rt, 1.1);
    assert!(rt.playground_element("drop-progress-toast").is_none());
    for key in ["drop-item-1-pdf", "drop-item-1-notes", "drop-item-1-slides"] {
        assert!(rt.playground_element(key).is_some(), "{key}");
    }

    rt.open_playground("Feedback/Drop feedback", Some("Failed"));
    rt.frame(STEP);
    click(&mut rt, "drop-switch-layout");
    click(&mut rt, "drop-item-1-pdf-retry");
    click(&mut rt, "drop-connection");
    assert_eq!(
        rt.playground_element("drop-item-1-pdf-status")
            .unwrap()
            .label
            .as_deref(),
        Some("Waiting for connection")
    );
    assert!(
        rt.playground_element("drop-toast-detail-Waiting for connection")
            .is_some()
    );
    advance(&mut rt, 3.2);
    assert!(
        rt.playground_element("drop-toast-detail-Waiting for connection")
            .is_some()
    );
    assert_eq!(
        rt.playground_element("drop-item-1-pdf-status")
            .unwrap()
            .label
            .as_deref(),
        Some("Waiting for connection")
    );
    click(&mut rt, "drop-connection");
    assert!(
        rt.playground_element("drop-toast-detail-Uploading…")
            .is_some()
    );
    advance(&mut rt, 3.8);
    assert_eq!(
        rt.playground_element("drop-item-1-pdf")
            .unwrap()
            .label
            .as_deref(),
        Some("Interview notes")
    );
    assert!(rt.playground_element("drop-item-2-pdf").is_none());

    rt.open_playground("Feedback/Drop feedback", Some("Extracting"));
    rt.frame(STEP);
    click(&mut rt, "playground-reduce-motion");
    advance(&mut rt, 0.3);
    let still_dot = rt.playground_element("drop-dither-still-4-0").unwrap();
    assert!(still_dot.loop_phase.is_none());
    assert!(still_dot.opacity > 0.6);
}
