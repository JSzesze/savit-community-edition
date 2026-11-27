use crate::{
    State,
    theme::{Accent, Appearance, ResolvedTheme, ThemeSettings, ThemeVariant},
};
use rune::{Color, El, col, el, icon, row, text};
use rune_kit::{ControlSize, Switch};

const DITHER_DESCRIPTION: &str = "Use a two-tone accent effect on gallery covers.";

pub(super) fn build(state: &State, theme: &ResolvedTheme) -> El {
    let settings = state.appearance.settings;
    let appearance = Appearance::ALL
        .iter()
        .position(|value| *value == settings.appearance);
    let appearance_labels: Vec<_> = Appearance::ALL.iter().map(|value| value.label()).collect();
    let mut swatches = row()
        .key("appearance-accents")
        .role("radiogroup")
        .label("Accent color")
        .focus_group()
        .w_full()
        .flex_wrap()
        .gap(8.0);
    for accent in Accent::ALL {
        let selected = settings.accent == accent;
        let swatch = ResolvedTheme::get(ThemeSettings { accent, ..settings }, theme.kit.dark);
        swatches = swatches.child(
            col()
                .key(format!("accent-{}", accent.id()))
                .role("radio")
                .label(accent.label())
                .help(format!("{} accent", accent.label()))
                .focusable(true)
                .focus_selected(selected)
                .checked(selected)
                .w(62.0)
                .padding(5.0)
                .gap(7.0)
                .items_center()
                .radius(theme.radius.md)
                .focus_highlight(theme.colors.hover)
                .press(theme.colors.pressed)
                .on_press_tx(move |s: &mut State, tx| {
                    s.appearance.set(ThemeSettings {
                        accent,
                        ..s.appearance.settings
                    });
                    tx.instant();
                })
                .child(
                    el().size(34.0, 34.0)
                        .radius(17.0)
                        .padding(4.0)
                        .border(
                            1.5,
                            if selected {
                                theme.colors.focus
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .child(
                            el().size(26.0, 26.0)
                                .radius(13.0)
                                .fill(swatch.colors.accent)
                                .center()
                                .children(selected.then(|| {
                                    icon(theme.kit.glyph.check_small, 14.0)
                                        .color(swatch.colors.on_accent)
                                        .a11y_hidden()
                                })),
                        ),
                )
                .child(
                    text(accent.label())
                        .font(theme.type_.caption)
                        .color(if selected {
                            theme.colors.text
                        } else {
                            theme.colors.muted
                        }),
                ),
        );
    }
    let mut previews = row()
        .key("appearance-palette")
        .role("radiogroup")
        .label("Theme")
        .focus_group()
        .w_full()
        .gap(12.0);
    for (index, variant) in ThemeVariant::ALL.into_iter().enumerate() {
        let selected = settings.variant == variant;
        let preview = ResolvedTheme::get(
            ThemeSettings {
                variant,
                ..settings
            },
            theme.kit.dark,
        );
        previews = previews.child(
            col()
                // Keep the original choice keys for native automation and shortcuts.
                .key(format!("segment{index}"))
                .role("radio")
                .label(variant.label())
                .help(variant.description())
                .focusable(true)
                .focus_selected(selected)
                .checked(selected)
                .grow(1.0)
                .min_w(0.0)
                .padding(5.0)
                .gap(10.0)
                .radius(theme.radius.lg)
                .border(
                    1.5,
                    if selected {
                        theme.colors.focus
                    } else {
                        theme.colors.border
                    },
                )
                .fill(if selected {
                    theme.colors.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .focus_highlight(theme.colors.hover)
                .press(theme.colors.pressed)
                .on_press_tx(move |s: &mut State, tx| {
                    s.set_theme_variant(variant);
                    tx.instant();
                })
                .child(theme_preview(preview))
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .px(5.0)
                        .pb(5.0)
                        .center_y()
                        .child(
                            text(variant.label())
                                .grow(1.0)
                                .font(theme.type_.small)
                                .color(theme.colors.text),
                        )
                        .children(selected.then(|| {
                            icon(theme.kit.glyph.check_small, 13.0)
                                .color(theme.colors.accent)
                                .a11y_hidden()
                        })),
                ),
        );
    }
    let mut panel = col()
        .key("appearance-controls")
        .w_full()
        .gap(theme.space.panel_gap)
        .child(
            text("Color mode")
                .font(theme.type_.label)
                .color(theme.colors.text),
        )
        .child(super::segmented_picker::build(
            "appearance-mode",
            "Color mode",
            &appearance_labels,
            appearance,
            theme,
            |state: &mut State, index, _| {
                if let Some(appearance) = Appearance::ALL.get(index).copied() {
                    state.set_appearance(appearance);
                }
            },
        ))
        .child(
            text("Accent color")
                .font(theme.type_.label)
                .color(theme.colors.text),
        )
        .child(swatches)
        .child(
            text("Theme")
                .font(theme.type_.label)
                .color(theme.colors.text),
        )
        .child(previews)
        .child(
            text(settings.variant.description())
                .key("appearance-palette-description")
                .font(theme.type_.small)
                .color(theme.colors.muted)
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(theme.space.md)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .a11y_hidden()
                        .child(
                            text("Dither covers")
                                .font(theme.type_.label)
                                .color(theme.colors.text),
                        )
                        .child(
                            text(DITHER_DESCRIPTION)
                                .font(theme.type_.small)
                                .color(theme.colors.muted)
                                .wrap(),
                        ),
                )
                .child(
                    Switch::new(state.shell.gallery_dither)
                        .label("Dither covers")
                        .hide_label()
                        .control_size(ControlSize::Small)
                        .on_toggle_tx(|s: &mut State, tx| {
                            s.set_gallery_dither(!s.shell.gallery_dither, tx);
                        })
                        .build(&theme.kit)
                        .description(DITHER_DESCRIPTION)
                        .key("gallery-dither"),
                ),
        );
    if let Some(error) = &state.appearance.error {
        panel = panel.child(
            text(error)
                .key("appearance-error")
                .font(theme.type_.small)
                .color(theme.colors.muted)
                .wrap(),
        );
    }
    panel
}

/// A tiny three-pane reader built from the actual resolved palette, so choosing
/// dark mode never leaves the theme choices showing misleading light previews.
fn theme_preview(theme: &ResolvedTheme) -> El {
    let c = theme.colors;
    row()
        .w_full()
        .h(88.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(c.page)
        .border(0.5, c.border)
        .a11y_hidden()
        .child(
            col()
                .w(24.0)
                .h_full()
                .padding(6.0)
                .gap(5.0)
                .border_sides([0.0, 0.5, 0.0, 0.0], c.border)
                .child(el().w_full().h(5.0).radius(2.0).fill(c.accent))
                .child(el().w_full().h(3.0).radius(1.5).fill(c.muted.alpha(0.4)))
                .child(el().w_full().h(3.0).radius(1.5).fill(c.muted.alpha(0.4))),
        )
        .child(
            col()
                .w(35.0)
                .h_full()
                .padding(5.0)
                .gap(5.0)
                .fill(c.reader_bg)
                .border_sides([0.0, 0.5, 0.0, 0.0], c.border)
                .child(el().w_full().h(15.0).radius(2.0).fill(c.selected))
                .child(el().w_full().h(3.0).radius(1.5).fill(c.muted.alpha(0.3)))
                .child(el().w_full().h(3.0).radius(1.5).fill(c.muted.alpha(0.3))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .padding(10.0)
                .gap(6.0)
                .fill(c.reader_bg)
                .child(el().w_full().max_w(65.0).h(5.0).radius(2.0).fill(c.heading))
                .child(
                    el().w_full()
                        .h(3.0)
                        .radius(1.5)
                        .fill(c.reader_text.alpha(0.6)),
                )
                .child(
                    el().w_full()
                        .h(3.0)
                        .radius(1.5)
                        .fill(c.reader_text.alpha(0.6)),
                )
                .child(el().w(18.0).h(3.0).radius(1.5).fill(c.accent)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn swatches_change_only_the_accent_and_keep_the_reader_selection() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.page = crate::state::Page::Settings;
        state.appearance.settings = ThemeSettings {
            appearance: Appearance::Dark,
            variant: ThemeVariant::Savit,
            accent: Accent::Default,
        };
        let selected = state.reader.selected.clone();
        let mut runtime =
            Runtime::new(state, crate::ui::view, (1120.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for accent in Accent::ALL {
            let (x, y) = runtime.find(&format!("accent-{}", accent.id())).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert_eq!(runtime.state.appearance.settings.accent, accent);
            assert_eq!(
                runtime.state.appearance.settings.appearance,
                Appearance::Dark
            );
            assert_eq!(
                runtime.state.appearance.settings.variant,
                ThemeVariant::Savit
            );
            assert_eq!(runtime.state.reader.selected, selected);
            let theme = ResolvedTheme::get(runtime.state.appearance.settings, true);
            assert_eq!(theme.colors.page, rune::color::hex("#090909").unwrap());
        }
    }

    #[test]
    fn settings_switch_updates_the_gallery_cover_style() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.set_library_view(
            crate::layout::LibraryView::Gallery,
            &mut rune::Tx::default(),
        );
        let mut rt = Runtime::new(state, crate::ui::view, (1120.0, 900.0), Env::new(true, 1.0));
        let click = |rt: &mut Runtime<State>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            rt.frame(0.2);
        };
        rt.frame(0.0);
        assert!(rt.find("gallery-dither").is_none());
        click(&mut rt, "settings-toggle");
        click(&mut rt, "appearance-controls/gallery-dither");
        assert!(rt.state.shell.settings().gallery_dither);
        click(&mut rt, "settings-back");
        assert!(rt.state.is_gallery());
        assert!(rt.state.gallery.image_style.unwrap().dither);
    }
}
