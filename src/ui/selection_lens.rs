//! Contextual actions follow native selected line boxes, never stored source offsets.
use crate::{
    State,
    theme::{Appearance, ResolvedTheme},
};
use rune::{El, Icon, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

static HIGHLIGHT: Icon = Icon {
    name: "selection-highlight",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m9 11 7-7 5 5-7 7-5-5Zm0 0-4 4 4 4 5-3M4 20h7"/></g>"#,
};
static NOTE: Icon = Icon {
    name: "selection-note",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m15 4 5 5M4 20l5-1L21 7a2 2 0 0 0-5-5L4 14v6Z"/></g>"#,
};

pub(super) fn actions(state: &State, width: f32) -> El {
    let existing = state
        .annotations
        .lens_highlight
        .as_ref()
        .and_then(|id| state.annotations.items.iter().find(|item| &item.id == id));
    let preview = existing.and_then(|item| item.notes.first());
    let dark = ResolvedTheme::get(
        crate::theme::ThemeSettings {
            appearance: Appearance::Dark,
            ..state.appearance.settings
        },
        true,
    );
    let kit = &dark.kit;
    let disabled = state.annotations.busy
        || state.annotations_offline()
        || (!state.annotations.source_ready && !state.demo);
    let action = if let Some(item) = existing {
        let id = item.id.clone();
        Button::new("Remove")
            .icon(&super::icons::TRASH)
            .control_size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .disabled(disabled)
            .on_press_tx(move |s: &mut State, tx| s.delete_annotation(id.clone(), tx))
            .build(kit)
            .key("remove-highlight")
            .label("Remove highlight and its notes")
    } else {
        Button::new(if state.annotations.busy {
            "Saving…"
        } else {
            "Highlight"
        })
        .icon(&HIGHLIGHT)
        .control_size(ControlSize::Small)
        .variant(ButtonVariant::Ghost)
        .disabled(disabled)
        .on_press_tx(|s: &mut State, tx| s.create_highlight("yellow", tx))
        .build(kit)
        .key("create-highlight")
        .label("Highlight selected passage")
    };
    let mut lens = row()
        .key("annotation-selection-actions")
        .w(width)
        .h(38.0)
        .px(4.0)
        .gap(3.0)
        .center_y()
        .keeps_text_selection()
        .child(action);
    for color in super::annotations::COLORS {
        lens = lens.child(
            el().key(format!("highlight-{color}"))
                .w(20.0)
                .h(26.0)
                .center()
                .role("button")
                .focusable(true)
                .label(format!("Highlight {color}"))
                .help(format!("Highlight {color}"))
                .disabled(disabled)
                .hover(dark.colors.hover)
                .radius(5.0)
                .on_press_tx(move |s: &mut State, tx| s.create_highlight(color, tx))
                .child(
                    el().size(13.0, 13.0)
                        .border(
                            if existing.is_some_and(|item| item.color == color) {
                                2.0
                            } else {
                                0.0
                            },
                            dark.colors.text,
                        )
                        .radius(6.5)
                        .fill(super::annotations::ink(color)),
                ),
        );
    }
    lens = lens
        .child(el().grow(1.0))
        .child(el().w(0.5).h(18.0).fill(dark.colors.border))
        .child(
            IconButton::new(&NOTE)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .help(if preview.is_some() {
                    "Edit note"
                } else {
                    "Add a note · In your own words"
                })
                .disabled(
                    state.annotations.busy || (!state.annotations.source_ready && !state.demo),
                )
                .on_press_tx(State::create_highlight_note)
                .build(kit)
                .key("selection-add-note")
                .label("Attach a note to selected passage"),
        );
    let mut surface = col()
        .key("annotation-selection-toolbar")
        .role("toolbar")
        .label("Selected passage")
        .w_full()
        .keeps_text_selection();
    if let Some(note) = preview {
        let id = existing.unwrap().id.clone();
        surface = surface
            .child(
                text(&note.text)
                    .key("selection-note-preview")
                    .font(dark.type_.body)
                    .color(dark.colors.muted)
                    .wrap()
                    .max_lines(2)
                    .px(12.0)
                    .py(8.0)
                    .on_press_tx(move |s: &mut State, tx| {
                        s.open_attached_annotation(id.clone(), tx)
                    }),
            )
            .child(el().h(0.5).w_full().fill(dark.colors.border));
    }
    surface.child(lens.key("annotation-selection-actions"))
}
