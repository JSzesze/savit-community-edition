use super::popover_form as form;
use crate::{
    State,
    reader_settings::{LineSpacing, ReaderSettings, ReadingWidth, TextSize},
    theme::ResolvedTheme,
};
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

/// One control group shared by Settings and the reader popover.
pub(super) fn build(state: &State, theme: &ResolvedTheme) -> El {
    let kit = form::kit(theme);
    let saved = state.appearance.reader;
    let sizes: Vec<_> = TextSize::ALL.iter().map(|v| v.label()).collect();
    let spacing: Vec<_> = LineSpacing::ALL.iter().map(|v| v.label()).collect();
    let widths: Vec<_> = ReadingWidth::ALL.iter().map(|v| v.label()).collect();
    let group = |label, control| form::field(label, control, &kit);
    let mut panel = col()
        .key("reading-controls")
        .w_full()
        .gap(form::GAP)
        .child(form::heading("Reading appearance", theme))
        .child(group(
            "Text size",
            super::segmented_picker::build(
                "reader-text-size",
                "Reader text size in points",
                &sizes,
                TextSize::ALL.iter().position(|v| *v == saved.text_size),
                theme,
                |s: &mut State, index, tx| {
                    if let Some(value) = TextSize::ALL.get(index) {
                        s.set_reader_settings(
                            ReaderSettings {
                                text_size: *value,
                                ..s.appearance.reader
                            },
                            tx,
                        );
                    }
                },
            ),
        ))
        .child(group(
            "Line spacing",
            super::segmented_picker::build(
                "reader-line-spacing",
                "Reader line spacing",
                &spacing,
                LineSpacing::ALL
                    .iter()
                    .position(|v| *v == saved.line_spacing),
                theme,
                |s: &mut State, index, tx| {
                    if let Some(value) = LineSpacing::ALL.get(index) {
                        s.set_reader_settings(
                            ReaderSettings {
                                line_spacing: *value,
                                ..s.appearance.reader
                            },
                            tx,
                        );
                    }
                },
            ),
        ))
        .child(group(
            "Reading width",
            super::segmented_picker::build(
                "reader-width",
                "Reading width",
                &widths,
                ReadingWidth::ALL.iter().position(|v| *v == saved.width),
                theme,
                |s: &mut State, index, tx| {
                    if let Some(value) = ReadingWidth::ALL.get(index) {
                        s.set_reader_settings(
                            ReaderSettings {
                                width: *value,
                                ..s.appearance.reader
                            },
                            tx,
                        );
                    }
                },
            ),
        ))
        .child(form::divider(theme))
        .child(
            row().child(
                form::button("Reset to defaults")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(saved == ReaderSettings::default())
                    .on_press_tx(|s: &mut State, tx| {
                        s.set_reader_settings(ReaderSettings::default(), tx)
                    })
                    .build(&kit)
                    .key("reader-reset"),
            ),
        );
    if state.info.open && state.info.appearance_open
        && let Some(error) = &state.appearance.error
    {
        panel = panel.child(
            text(error)
                .font(theme.type_.small)
                .color(theme.colors.muted)
                .wrap(),
        );
    }
    panel
}
