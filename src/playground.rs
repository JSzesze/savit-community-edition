//! Component inventory on Rune's native, isolated story stage (the same host Hex uses).
use crate::State;
use rune::{Cx, El, MenuItem, Playground, Story, col, row, text};
use rune_kit::{Button, ButtonVariant};

mod zoom;

pub(crate) const INVENTORY: &[(&str, &[&str])] = &[("Inventory/All components", &["Catalog"])];

pub(crate) fn components() -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])>
{
    crate::playground_primitives::INVENTORY
        .iter()
        .chain(crate::playground_identity::INVENTORY)
        .chain(crate::playground_reader_accents::INVENTORY)
        .chain(crate::playground_recording::INVENTORY)
        .chain(crate::ui::playground::INVENTORY)
        .chain([
            &zoom::INVENTORY,
            &crate::ui::gallery_grouping::INVENTORY,
            &crate::ui::import_feedback_fixture::INVENTORY,
        ])
}

pub(crate) fn available() -> bool {
    std::env::var_os("RUNE_PLAYGROUND").is_none_or(|value| value != "0")
}

pub(crate) fn build() -> Playground<State> {
    let playground = Playground::new()
        .enabled(true)
        .bar(false)
        // Keep CLI scenes intact without duplicating them in the component inventory.
        .scenes(|_| false)
        .sizes(&[
            ("Compact", (360.0, 560.0)),
            ("Reader", (780.0, 760.0)),
            ("Desktop", (1120.0, 760.0)),
        ])
        .group_order(&[
            "Inventory",
            "Foundations",
            "Controls",
            "Identity",
            "Sources",
            "Reader",
            "Notes",
            "Meetings",
            "Overlays",
            "Feedback",
            "Screens",
        ])
        .story(
            Story::from_real(
                INVENTORY[0].0,
                |real: &State| {
                    let mut sample = State {
                        demo: true,
                        ..State::default()
                    };
                    sample.appearance.settings = crate::theme::ThemeSettings {
                        appearance: crate::theme::Appearance::System,
                        ..real.appearance.settings
                    };
                    sample
                },
                inventory,
            )
            .variant("Catalog", |_| {})
            .stage(rune::playground::Stage::Scroll),
        );
    let playground = crate::playground_primitives::register(playground);
    let playground = crate::playground_identity::register(playground);
    let playground = crate::playground_reader_accents::register(playground);
    let playground = crate::playground_recording::register(playground);
    crate::ui::playground::register(playground)
        .story(zoom::story())
        .story(crate::ui::gallery_grouping::story())
        .story(crate::ui::import_feedback_fixture::story())
}

fn inventory(state: &State, cx: &mut Cx<State>) -> El {
    let theme = crate::theme::ResolvedTheme::get(state.appearance.settings, cx.system_dark());
    let count = components().count();
    let states: usize = components().map(|(_, variants)| variants.len()).sum();
    let mut content = col()
        .key("component-inventory")
        .w_full()
        .min_w(0.0)
        .padding(20.0)
        .gap(12.0)
        .fill(theme.colors.page)
        .child(text("Component inventory").font(theme.type_.page_title).color(theme.colors.heading).wrap())
        .child(text(format!("{count} component stories · {states} named states"))
            .key("component-inventory-count")
            .font(theme.type_.label).color(theme.colors.text).wrap())
        .child(text("Choose a component to compare its states. Use Play for a sequence, R to reset, and the appearance and size controls to inspect different contexts. Back returns to your library.")
            .font(theme.type_.body).color(theme.colors.muted).wrap())
        .child(text("These are production components with disposable sample data. Controls and playback stay inside the fixture.")
            .font(theme.type_.small).color(theme.colors.muted).wrap());
    let mut family = "";
    for &(path, variants) in components() {
        let (group, name) = path.split_once('/').unwrap_or(("Components", path));
        if group != family {
            content = content.child(
                text(group)
                    .pt(18.0)
                    .font(theme.type_.section)
                    .color(theme.colors.heading),
            );
            family = group;
        }
        content = content.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .center_y()
                .py(9.0)
                .border_sides([0.0, 0.0, 0.5, 0.0], theme.colors.border.alpha(0.7))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(name)
                                .font(theme.type_.label)
                                .color(theme.colors.text)
                                .wrap(),
                        )
                        .child(
                            text(variants.join(" · "))
                                .font(theme.type_.small)
                                .color(theme.colors.muted)
                                .wrap(),
                        ),
                )
                .child(
                    Button::new("Open")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(move |_: &mut State, tx| tx.open_playground_at(path, None))
                        .build(&theme.kit)
                        .label(format!("Open {path}"))
                        .key(format!("inventory-open-{}", rune::playground::slug(path))),
                ),
        );
    }
    content
}

/// `App::playground` installs this item initially. Savit's dynamic menu snapshots
/// replace all custom items, so they must retain the same stable native item too.
pub(crate) fn menu_item() -> Option<MenuItem<State>> {
    available().then(|| {
        MenuItem::new("Playground", |_: &mut State, tx| tx.toggle_playground())
            .id("rune.playground")
            .menu("View")
            .key_equivalent("Shift+Cmd+D".parse().expect("native playground shortcut"))
    })
}
