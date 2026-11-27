//! Document derivation controls. The canonical source and its cache stay separate.
use crate::{State, ai::SummaryFormat, theme::ResolvedTheme};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Placement, Select, SelectAppearance};

fn offline(state: &State) -> bool {
    state.ai.offline || state.sync.offline
}
fn summary_active(state: &State) -> bool {
    state.ai.summary_working()
}
fn cleanup_active(state: &State) -> bool {
    state.ai.cleanup_status.as_deref() == Some("running")
}
fn mutations_disabled(state: &State) -> bool {
    state.connection.session.is_none() || state.library.trash || offline(state) || state.ai.busy
}

/// The summary body can be embedded beneath a document's own media controls.
pub(super) fn summary_content(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    col()
        .key("document-summary-content")
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .child(summary_controls(state, theme, overlays))
        .child(
            match state.ai.summary.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(source) => {
                    state.reader.minimap.markdown("summary-markdown", source);
                    rune_kit::Markdown::new(source)
                        .highlights(state.find.markdown("summary", source, theme))
                        .style(theme.markdown_style(state.appearance.reader))
                        .selectable(true)
                        .on_link(|_: &mut State, url| crate::client::open_link(url))
                        .build(&theme.kit)
                        .key("summary-markdown")
                }
                None => summary_empty(state, theme),
            },
        )
}

pub(super) fn summary_controls(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    // Page options share the production control scale. A popover's enlarged
    // text/material treatment makes these small controls feel crowded here.
    let kit = &theme.kit;
    let active = summary_active(state);
    let locked = mutations_disabled(state) || active || cleanup_active(state);
    let saved = state
        .ai
        .summary
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let formats: Vec<_> = SummaryFormat::ALL
        .iter()
        .map(|value| value.label())
        .collect();
    let picker = Select::new("summary-format", &formats)
        .label("Summary format")
        .appearance(SelectAppearance::Field)
        .width(152.0)
        .current(Some(state.ai.format.label()))
        .open(state.ai.format_open)
        .placement(Placement::BottomStart)
        .disabled(locked)
        .on_toggle(|s: &mut State| s.ai.format_open = !s.ai.format_open)
        .on_close(|s: &mut State| s.ai.format_open = false)
        .on_choose(|s: &mut State, name, tx| {
            if let Some(value) = SummaryFormat::ALL
                .iter()
                .find(|value| value.label() == name)
            {
                s.ai.format = *value;
            }
            s.ai.format_open = false;
            tx.instant();
        })
        .build(kit, overlays);
    let title = if state.ai.status.as_deref() == Some("failed") {
        "Retry summary"
    } else if saved {
        "Regenerate"
    } else {
        "Generate"
    };
    let mut actions = row()
        .key("summary-actions")
        .w_full()
        .min_w(0.0)
        .center_y()
        .justify_between()
        .flex_wrap()
        .gap(10.0)
        .child(picker);
    if !active {
        actions = actions.child(
            Button::new(title)
                .variant(ButtonVariant::Neutral)
                .disabled(locked || !state.ai.loaded || !state.ai.can_summarize)
                .on_press_tx(State::request_summary)
                .build(kit)
                .key("summary-generate")
                .label(title),
        );
    }
    if active {
        actions = actions.child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .disabled(mutations_disabled(state))
                .on_press_tx(State::cancel_summary)
                .build(kit)
                .key("summary-cancel")
                .label("Cancel summary generation"),
        );
    }
    let mut panel = col()
        .key("summary-controls")
        .role("group")
        .label("Summary options")
        .w_full()
        .min_w(0.0)
        .padding(theme.surface.padding)
        .gap(12.0)
        .child(
            row().w_full().min_w(0.0).center_y().gap(8.0).child(
                text("Summary options")
                    .key("summary-options-label")
                    .font(theme.type_.caption_medium)
                    .color(theme.colors.muted)
                    .grow(1.0),
            ),
        )
        .child(actions);
    let has_passage_notes = state
        .reader
        .selected
        .as_ref()
        .and_then(|id| state.library.documents.iter().find(|d| &d.id == id))
        .is_some_and(|document| {
            state
                .annotations
                .items
                .iter()
                .any(|item| item.source_key == document.source_key && !item.notes.is_empty())
        });
    if state.ai.has_notes || has_passage_notes {
        panel = panel.child(
            Checkbox::new(state.ai.include_notes)
                .label("Include existing notes")
                .disabled(locked)
                .on_toggle_tx(|s: &mut State, tx| {
                    s.ai.include_notes = !s.ai.include_notes;
                    tx.instant();
                })
                .build(kit)
                .key("summary-include-notes"),
        );
    }
    let mut feedback = col().key("summary-feedback").w_full().min_w(0.0).gap(7.0);
    let mut has_feedback = false;
    if active {
        has_feedback = true;
        feedback = feedback.child(super::processing::status(
            "summary-progress",
            if saved {
                "Updating summary"
            } else {
                "Creating summary"
            },
            super::processing::Phase::Working,
            theme,
        ));
    } else if let Some(error) = state.ai.error.as_deref() {
        has_feedback = true;
        feedback = feedback.child(
            text(error)
                .key("summary-error")
                .role("status")
                .font(theme.type_.caption)
                .color(theme.colors.danger)
                .wrap(),
        );
    }
    if saved && (active || state.ai.error.is_some()) && !offline(state) {
        feedback = feedback.child(message(
            "Your saved summary is still available below.",
            "summary-preserved",
            theme,
        ));
    }
    if offline(state) {
        has_feedback = true;
        feedback = feedback.child(message(
            if saved {
                "Saved summary available. Connect to generate an update."
            } else {
                "Connect to generate a summary."
            },
            "summary-offline",
            theme,
        ));
    } else if state.connection.session.is_none() {
        has_feedback = true;
        feedback = feedback.child(message(
            "Sign in to generate summaries.",
            "summary-sign-in",
            theme,
        ));
    } else if state.library.trash {
        has_feedback = true;
        feedback = feedback.child(message(
            "Restore this source to generate a summary.",
            "summary-trash",
            theme,
        ));
    } else if !state.ai.loaded {
        if state.ai.loading || state.ai.error.is_none() {
            has_feedback = true;
            feedback = feedback.child(message(
                "Checking summary availability…",
                "summary-loading",
                theme,
            ));
        }
    } else if !state.ai.can_summarize {
        has_feedback = true;
        feedback = feedback.child(message(
            "A summary can be generated when readable source text is available.",
            "summary-source-unavailable",
            theme,
        ));
    }
    if state.connection.session.is_some()
        && (offline(state) || (!state.ai.loaded && state.ai.error.is_some()))
    {
        has_feedback = true;
        feedback = feedback.child(
            row().child(
                Button::new("Try again")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(state.ai.loading || state.ai.busy)
                    .on_press_tx(State::refresh_ai)
                    .build(kit)
                    .key("summary-refresh")
                    .label("Refresh summary availability"),
            ),
        );
    }
    if has_feedback {
        panel = panel.child(
            feedback
                .pt(10.0)
                .border_sides([0.5, 0.0, 0.0, 0.0], theme.colors.border),
        );
    }
    super::surfaces::inset(panel, theme)
}

pub(super) fn summary_empty(state: &State, theme: &ResolvedTheme) -> El {
    let title = if summary_active(state) {
        "Your summary will appear here."
    } else if offline(state) {
        "No summary saved on this Mac."
    } else if !state.ai.loaded && state.ai.error.is_some() && !state.ai.loading {
        "Summary unavailable. Try again to check this source."
    } else if !state.ai.loaded {
        "Loading summary…"
    } else {
        "Choose a format, then generate a summary of this source."
    };
    text(title)
        .key("summary-empty")
        .font(theme.type_.body)
        .color(theme.colors.muted)
        .wrap()
}

pub(super) fn cleanup_controls(
    state: &State,
    document: &crate::client::Document,
    theme: &ResolvedTheme,
) -> Option<El> {
    if state.is_local_library() {
        return None;
    }
    let active = cleanup_active(state);
    let audio = document.is_transcript();
    if audio && !state.reader.transcript_open {
        return None;
    }
    if !audio && !state.ai.can_clean && !active && state.ai.cleanup_error.is_none() {
        return None;
    }
    let mut actions = row().min_w(0.0).center_y().gap(8.0).child(
        Button::new("Clean transcript")
            .variant(ButtonVariant::GhostMuted)
            .disabled(
                mutations_disabled(state) || !state.ai.can_clean || active || summary_active(state),
            )
            .on_press_tx(State::request_cleanup)
            .build(&theme.kit)
            .key("transcript-clean")
            .label("Clean transcript"),
    );
    if active {
        actions = actions.child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .disabled(mutations_disabled(state))
                .on_press_tx(State::cancel_cleanup)
                .build(&theme.kit)
                .key("transcript-clean-cancel")
                .label("Cancel transcript cleanup"),
        );
    }
    let mut panel = col()
        .key("transcript-controls")
        .w_full()
        .gap(8.0)
        .child(actions);
    if state.ai.cleaned_transcript.is_some() || state.ai.has_cleaned_transcript {
        panel = panel.child(
            Button::new(if state.ai.show_cleaned {
                "View original transcript"
            } else {
                "View cleaned transcript"
            })
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(|s: &mut State, tx| s.show_cleaned_transcript(!s.ai.show_cleaned, tx))
            .build(&theme.kit)
            .key("transcript-view-toggle"),
        );
        if state.ai.show_cleaned {
            panel = panel.child(message(
                "Cleaned transcript · Original source unchanged.",
                "transcript-view-label",
                theme,
            ));
        }
    }
    if active {
        panel = panel.child(message(
            "Cleaning transcript… Your saved source stays available.",
            "transcript-clean-progress",
            theme,
        ));
    } else if let Some(error) = state.ai.cleanup_error.as_deref() {
        panel = panel.child(message(error, "transcript-clean-error", theme));
    } else if state.ai.cleanup_status.as_deref() == Some("ready") {
        panel = panel.child(message(
            "Transcript cleaned.",
            "transcript-clean-ready",
            theme,
        ));
    } else if offline(state) {
        panel = panel.child(message(
            "Connect to clean this transcript.",
            "transcript-clean-offline",
            theme,
        ));
    }
    Some(panel)
}

fn message(value: &str, key: &str, theme: &ResolvedTheme) -> El {
    text(value)
        .key(key)
        .role("status")
        .font(theme.type_.caption)
        .color(theme.colors.muted)
        .wrap()
}
