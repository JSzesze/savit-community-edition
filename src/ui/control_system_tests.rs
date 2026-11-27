//! Real registered controls share the same floating chrome as application cards.
use super::*;
use rune::{App, AppSpec, Env};

fn sample() -> State {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state
}

#[test]
fn production_popovers_selects_and_dialogs_share_the_surface_tokens() {
    for dark in [false, true] {
        let mut rt = App::new(AppSpec::new(
            "Control surfaces",
            (1600.0, 1000.0),
            sample,
            view,
        ))
        .playground(crate::playground::build())
        .headless_runtime((1600.0, 1000.0), Env::new(dark, 1.0));
        let theme = ResolvedTheme::get(Default::default(), dark);
        for (story, variant, key) in [
            ("Controls/Popover", "Open", "primitive-popover-content"),
            ("Controls/Select", "Open", "primitive-select-content"),
            ("Overlays/Document info", "Default", "info-surface"),
            ("Overlays/Tags", "Catalog", "info-tags-surface"),
            ("Overlays/Link capture", "Valid link", "capture-dialog"),
        ] {
            rt.open_playground(story, Some(variant));
            let element = rt
                .playground_element(key)
                .unwrap_or_else(|| panic!("missing {story}/{key}"));
            assert_eq!(
                element.radius, theme.surface.radius,
                "{story} uses the shared corner radius"
            );
            assert_eq!(
                element.fill, theme.surface.overlay,
                "{story} uses the shared floating background"
            );
            assert_eq!(
                element.fill.a, 1.0,
                "{story} must not introduce a separate glass tint"
            );
        }
    }
}

#[test]
fn segmented_indicator_is_inset_and_stays_inside_the_same_control_when_switching() {
    let mut rt = App::new(AppSpec::new("Segments", (1600.0, 1000.0), sample, view))
        .playground(crate::playground::build())
        .headless_runtime((1600.0, 1000.0), Env::new(false, 1.0));
    rt.open_playground("Controls/Segmented control", Some("Source"));
    let group = rt
        .playground_element("primitive-segmented")
        .expect("segmented control");
    for e in rt
        .elements()
        .iter()
        .filter(|e| e.path.contains(&group.path) && e.key.as_deref() == Some("indicator"))
    {
        assert!(
            e.rect[1] > group.rect[1] && e.rect[1] + e.rect[3] < group.rect[1] + group.rect[3],
            "selected indicator has breathing room inside its track"
        );
    }
    rt.playground_trigger('p');
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
        assert_eq!(
            rt.playground_element("primitive-segmented").unwrap().rect,
            group.rect
        );
    }
}
