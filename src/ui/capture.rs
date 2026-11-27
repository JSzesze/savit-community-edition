use crate::{State, capture::LinkAction, theme::ResolvedTheme};
use rune::{El, Transition, col, el, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, Placement, Select, SelectAppearance, TextInput,
};

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    if !state.capture.open {
        return;
    }
    let options = crate::capture::workspace_options(&state.library.workspaces);
    let names: Vec<_> = options.iter().map(|(name, _)| name.clone()).collect();
    let selected = options
        .iter()
        .find(|(_, id)| Some(id) == state.capture.workspace.as_ref())
        .map(|(name, _)| name.as_str());
    let destination_missing = selected.is_none();
    let entered = !state.capture.url.text.trim().is_empty();
    let validation = entered
        .then(|| crate::capture::normalized_url(&state.capture.url.text).err())
        .flatten();
    let feedback = state.capture.error.as_ref().or(validation.as_ref());
    let local = state.is_local_library();
    let mut picker_overlays = Vec::new();
    let picker = Select::new("capture-workspace", &names)
        .label("Save to workspace")
        .appearance(SelectAppearance::Field)
        .placeholder("Choose workspace")
        .disabled(state.capture.busy || names.is_empty())
        .invalid(destination_missing && state.capture.error.is_some())
        .current(selected)
        .open(state.capture.workspace_open)
        .placement(Placement::BottomStart)
        .on_toggle(|s: &mut State| {
            if !s.capture.busy {
                s.capture.workspace_open = !s.capture.workspace_open;
            }
        })
        .on_close(|s: &mut State| s.capture.workspace_open = false)
        .on_choose(move |s: &mut State, value, _| {
            if let Some((_, id)) = options.iter().find(|(name, _)| name == value) {
                s.capture.workspace = Some(id.clone());
            }
            s.capture.workspace_open = false;
            s.capture.error = None;
        })
        .build(&theme.kit, &mut picker_overlays);
    let hint = feedback.cloned().unwrap_or_else(|| {
        if local && entered {
            if crate::local_links::is_youtube(&state.capture.url.text) {
                "Import with Supadata using your API key.".into()
            } else {
                "Import with Repruv.".into()
            }
        } else if entered {
            format!("Import content · {}", crate::capture::route_label(&state.capture.url.text))
        } else {
            "Paste an HTTP or HTTPS link.".into()
        }
    });
    let submitting = state.capture.submission.as_ref().map(|request| request.3);
    let disabled = state.capture.busy || !entered || destination_missing;
    let body = col()
        .key("capture-form")
        .w_full()
        .min_w(0.0)
        .padding(theme.surface.padding)
        .gap(theme.surface.gap)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(theme.space.sm)
                .child(
                    TextInput::new(&state.capture.url)
                        .width(None)
                        .height(44.0)
                        .text_style(theme.type_.body)
                        .label("Link URL")
                        .placeholder("Paste a link…")
                        .leading_icon(&super::icons::LINK)
                        .leading_icon_size(18.0)
                        .invalid(validation.is_some())
                        .disabled(state.capture.busy)
                        .on_edit(|s: &mut State| &mut s.capture.url)
                        .on_change(|s: &mut State, _| s.capture.error = None)
                        .on_submit(|s: &mut State, tx| s.submit_link(LinkAction::Save, tx))
                        .build(&theme.kit)
                        .key("capture-url"),
                )
                .child(
                    text(&hint)
                        .key(if state.capture.error.is_some() {
                            "capture-error"
                        } else if validation.is_some() {
                            "capture-validation"
                        } else {
                            "capture-route"
                        })
                        .role(if feedback.is_some() {
                            "alert"
                        } else {
                            "status"
                        })
                        .font(theme.type_.small)
                        .color(if feedback.is_some() {
                            theme.colors.danger
                        } else {
                            theme.colors.muted
                        })
                        .wrap(),
                ),
        )
        .children((!local || names.len() > 1).then(|| {
            row()
                .key("capture-destination")
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(theme.surface.gap)
                .child(
                    text("Save to")
                        .w(52.0)
                        .font(theme.type_.small)
                        .color(theme.colors.muted),
                )
                .child(picker.w(0.0).grow(1.0).min_w(0.0).h(32.0))
        }))
        .child(
            row()
                .key("capture-actions")
                .w_full()
                .center_y()
                .gap(theme.space.sm)
                .pt(theme.space.sm)
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Large)
                        .disabled(state.capture.busy)
                        .on_press(|s: &mut State| s.close_capture())
                        .build(&theme.kit)
                        .key("capture-cancel"),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new(if state.capture.busy && submitting == Some(LinkAction::Import) {
                        "Importing…"
                    } else {
                        "Import content"
                    })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Large)
                    .disabled(disabled)
                    .on_press_tx(|s: &mut State, tx| s.submit_link(LinkAction::Import, tx))
                    .build(&theme.kit)
                    .key("capture-import"),
                )
                .child(
                    Button::new(if state.capture.busy && submitting == Some(LinkAction::Save) {
                        "Saving…"
                    } else {
                        "Save link"
                    })
                    .control_size(ControlSize::Large)
                    .disabled(disabled)
                    .on_press_tx(|s: &mut State, tx| s.submit_link(LinkAction::Save, tx))
                    .build(&theme.kit)
                    .key("capture-save"),
                ),
        )
        .children((!local).then(|| {
            row().child(
                Button::new("Import X bookmarks…")
                    .variant(ButtonVariant::Ghost)
                    .disabled(!crate::commands::Command::ImportXBookmarks.enabled(state))
                    .on_press_tx(crate::commands::Command::ImportXBookmarks.metadata().3)
                    .build(&theme.kit)
                    .key("capture-import-x"),
            )
        }));
    Dialog::new("capture", "Add link")
        .open(true)
        .fit()
        .width(480.0)
        .click_outside(false)
        .on_close(State::close_capture)
        .child(body)
        .build(&theme.kit, overlays);
    if !local {
        overlays.extend(picker_overlays);
    }
}

/// Immediate acknowledgement before the server returns a document ID.
pub(super) fn intake(state: &State, theme: &ResolvedTheme) -> Option<El> {
    if (!state.capture.busy && state.capture.error.is_none()) || state.capture.open {
        return None;
    }
    let workspace = state
        .library
        .workspaces
        .iter()
        .find(|w| Some(&w.id) == state.capture.workspace.as_ref())
        .map(|w| w.name.as_str())
        .unwrap_or("workspace");
    let status = state.capture.error.clone().unwrap_or_else(|| {
        let queued = state.capture.queued.len();
        if queued > 0 {
            format!("Saving to {workspace} · {queued} queued")
        } else {
            format!("Saving to {workspace}…")
        }
    });
    let failed = state.capture.error.is_some();
    let presence = super::processing::presence();
    let identity = if failed {
        el().key("paste-intake-error-icon")
            .size(32.0, 32.0)
            .center()
            .child(icon(&super::icons::INFO, 20.0).color(theme.colors.danger))
    } else {
        crate::effects::loading(
            theme.colors.accent,
            theme.colors.muted,
            theme.colors.accent_soft,
        )
    };
    Some(
        row()
            .key("paste-intake-status")
            .label(status.clone())
            .w_full()
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .fill(theme.colors.accent_soft)
            .child(
                el().key("paste-intake-identity")
                    .size(32.0, 32.0)
                    .child_exit(Transition::none())
                    .child(identity.transition(Transition::opacity().springs(presence))),
            )
            .child(
                text(&state.capture.url.text)
                    .font(theme.type_.caption)
                    .color(theme.colors.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                el().key("paste-intake-feedback").max_w(320.0).child(
                    text(&status)
                        .key(format!("paste-intake-feedback-{status}"))
                        .font(theme.type_.caption)
                        .color(if failed {
                            theme.colors.danger
                        } else {
                            theme.colors.muted
                        })
                        .wrap()
                        .transition(Transition::opacity().springs(presence)),
                ),
            ),
    )
}
