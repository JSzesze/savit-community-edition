//! Gloss-style note mode: a small editing lens, not a second document panel.
use crate::{
    State,
    ai::AiView,
    client::Annotation,
    theme::{Appearance, ResolvedTheme, ThemeSettings},
};
use rune::{El, Key, Tx, col, el, icon, row, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize};

pub(super) fn selected_card(state: &State, theme: &ResolvedTheme) -> Option<El> {
    if !state.annotations.attached_open
        || state.ai.view != AiView::Source
        || state.ai.show_cleaned
        || state.library.trash
    {
        return None;
    }
    if state.annotations.pending_note.is_some() {
        return Some(card(state, None, theme));
    }
    let item = state
        .annotations
        .items
        .iter()
        .find(|item| state.annotations.selected.as_deref() == Some(item.id.as_str()))?;
    Some(card(state, Some(item), theme))
}

fn cannot_keep(state: &State) -> bool {
    state.annotations.busy
        || state.annotations_offline()
        || !state.library_available()
        || state.library.trash
}

fn keep(state: &mut State, tx: &mut Tx) {
    if !cannot_keep(state) {
        state.save_annotation_note(tx);
    }
}

/// The same compact editor is used beside a passage and over a narrow reader.
/// Opening it prefills the draft in the controller; only a successful write closes it.
pub(super) fn card(state: &State, item: Option<&Annotation>, _theme: &ResolvedTheme) -> El {
    let dark = ResolvedTheme::get(
        ThemeSettings {
            appearance: Appearance::Dark,
            ..state.appearance.settings
        },
        true,
    );
    let offline = state.annotations_offline();
    let disabled = cannot_keep(state);
    let field = text_input(&state.annotations.draft, dark.type_.body_large)
        .key("annotation-note-input")
        .label("Your note on the selected passage")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .pt(7.0)
        .color(dark.colors.text)
        .placeholder("A note, in your own words", dark.colors.muted)
        .caret(dark.colors.text, dark.kit.selection())
        .no_focus_ring()
        .disabled(state.annotations.busy)
        .on_edit(|s: &mut State| &mut s.annotations.draft)
        .on_input_key(|s: &mut State, event, tx| {
            if event.key == Key::Escape && s.annotations.draft.preedit().is_none() {
                s.close_attached_annotation(tx);
                if let Some(id) = &s.reader.selected {
                    tx.focus(format!("source-scroll-{id}"), false);
                }
                return true;
            }
            if event.key == Key::Enter
                && !event.mods.shift
                && s.annotations.draft.preedit().is_none()
            {
                keep(s, tx);
                true
            } else {
                // Shift+Return inserts a native newline. During IME composition,
                // Return belongs to the input method rather than saving a note.
                false
            }
        })
        .on_submit(keep);
    let check = el()
        .key("annotation-note-save")
        .role("button")
        .label("Keep note")
        .help("Keep note · Return")
        .focusable(true)
        .size(28.0, 28.0)
        .radius(8.0)
        .press_scale(0.97)
        .center()
        .fill(dark.colors.accent)
        .hover(dark.colors.accent.mix(dark.colors.on_accent, 0.10))
        .press(dark.colors.accent.mix(dark.colors.on_accent, 0.18))
        .opacity(if disabled { 0.45 } else { 1.0 })
        .disabled(disabled)
        .keeps_text_selection()
        .on_press_tx(keep)
        .child(icon(dark.kit.glyph.check_small, 15.0).color(dark.colors.on_accent));
    let mut lens = col()
        .key("attached-note-card")
        .role("dialog")
        .label("A note on the selection")
        .w_full()
        .min_w(0.0)
        .padding(4.0)
        .gap(4.0)
        .child(
            rune::auto_grow(field, 1, 8)
                .key("attached-note-editor")
                .min_h(32.0)
                .max_h(168.0),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .pl(12.0)
                .pr(2.0)
                .pb(0.5)
                .child(
                    text(if state.annotations.busy {
                        "Keeping…"
                    } else {
                        "↵ to keep · Shift ↵ new line"
                    })
                    .key("attached-note-shortcut")
                    .font(dark.type_.caption)
                    .color(dark.colors.muted)
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(check),
        );
    if let Some(item) = item {
        let current = state
            .reader
            .selected
            .as_ref()
            .and_then(|id| {
                state
                    .library
                    .documents
                    .iter()
                    .find(|document| &document.id == id)
            })
            .is_some_and(|document| {
                document.source_key == item.source_key
                    && state
                        .reader
                        .sources
                        .get(&document.id)
                        .is_some_and(|(_, raw)| {
                            raw.get(item.anchor.start..item.anchor.end)
                                == Some(item.anchor.exact.as_str())
                        })
            });
        if !current {
            lens = lens.child(
                text("From an earlier source version")
                    .key("attached-note-earlier-source")
                    .font(dark.type_.caption)
                    .color(dark.colors.muted)
                    .wrap()
                    .px(12.0)
                    .pb(4.0),
            );
        }
    }
    if let Some(error) = &state.annotations.error {
        lens = lens.child(
            row()
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(6.0)
                .px(8.0)
                .pb(4.0)
                .child(
                    text(error)
                        .key("attached-note-error")
                        .role("status")
                        .font(dark.type_.caption)
                        .color(dark.colors.danger)
                        .wrap()
                        .max_lines(2)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new("Try again")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .disabled(state.annotations.busy || !state.library_available())
                        .on_press_tx(State::retry_attached_note)
                        .build(&dark.kit)
                        .key("attached-note-retry"),
                ),
        );
    } else if offline {
        lens = lens.child(
            text("Connect to keep this note · Your draft stays here")
                .key("attached-note-offline")
                .role("status")
                .font(dark.type_.caption)
                .color(dark.colors.muted)
                .wrap()
                .px(12.0)
                .pb(4.0),
        );
    }
    lens
}
