//! A glance at the saved summary, in the source reader's own flow.
use crate::{State, ai::AiView, theme::ResolvedTheme};
use rune::{El, GrowthSpec, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

pub(super) fn build(state: &State, theme: &ResolvedTheme) -> Option<El> {
    if state.library.trash || state.is_local_library() {
        return None;
    }
    let preview = state.ai.overview_preview();
    let ready = preview.is_some();
    let active = state.ai.summary_working();
    if !ready
        && !active
        && !state.library.documents.iter().any(|d| {
            Some(&d.id) == state.reader.selected.as_ref()
                && d.is_transcript()
                && state.ai.can_summarize
        })
        && state
            .reader
            .source
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
    {
        return None;
    }
    let offline = state.ai.offline || state.sync.offline;
    let failed = state.ai.error.is_some() || state.ai.status.as_deref() == Some("failed");
    let locked = state.connection.session.is_none()
        || offline
        || state.ai.busy
        || state.connection.busy
        || state.ai.cleanup_working();
    let can_generate = state.ai.loaded && state.ai.can_summarize && !locked && !active;
    let mut header = row()
        .key("overview-header")
        .w_full()
        .min_w(0.0)
        .h(28.0)
        .center_y()
        .gap(8.0)
        .child(
            text("Overview")
                .font(theme.type_.label)
                .color(theme.colors.heading)
                .grow(1.0)
                .min_w(0.0),
        );
    use super::processing::{Phase, status};
    let phase = if offline {
        Some(("Offline", Phase::Offline))
    } else if active {
        Some((if ready { "Updating" } else { "Creating" }, Phase::Working))
    } else if failed {
        Some(("Unavailable", Phase::Failed))
    } else {
        // Availability is a passive read, not user-requested AI work. Keep
        // the idle card still while local hydration and revalidation settle.
        None
    };
    if let Some((label, phase)) = phase {
        header = header.child(status("overview-status", label, phase, theme));
    }
    if ready {
        header = header.child(
            Button::new("Read summary")
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut State, tx| {
                    s.set_ai_view(AiView::Summary, tx);
                    tx.scroll_into_view_in(s.selected_reader_key(), "document-content-controls");
                })
                .build(&theme.kit)
                .key("overview-read-summary"),
        );
        // One glyph keeps its native identity while the disclosure reverses.
        header = header.child(
            el().key("overview-toggle")
                .role("button")
                .label(if state.ai.overview_expanded {
                    "Collapse overview"
                } else {
                    "Expand overview"
                })
                .expanded(state.ai.overview_expanded)
                .focusable(true)
                .focus_ring(2.0, 0.0, theme.colors.focus)
                .size(20.0, 20.0)
                .center()
                .radius(theme.kit.radius.sm)
                .hover(theme.kit.c.hover)
                .on_press_tx(|s: &mut State, tx| {
                    s.ai.overview_expanded = !s.ai.overview_expanded;
                    // A pointer disclosure moves beneath its stationary header;
                    // keyboard navigation stays immediate.
                    tx.keep_on_screen("overview-header");
                    if tx.by_keys() {
                        tx.instant();
                    } else {
                        tx.animated();
                    }
                })
                .child(
                    icon(theme.kit.glyph.chevron_down, 16.0)
                        .key("overview-chevron")
                        .color(theme.kit.c.std_icon)
                        .rotate(if state.ai.overview_expanded {
                            std::f32::consts::PI
                        } else {
                            0.0
                        })
                        .rotate_motion(theme.kit.motion.disclosure)
                        .a11y_hidden(),
                ),
        );
    }
    let mut card = col()
        .key("overview-card")
        .role("group")
        .label("Source overview")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .growth(GrowthSpec::default())
        .fold_glide(theme.kit.motion.disclosure)
        .fold_feather(0.0)
        .motion(theme.kit.motion.disclosure)
        .child(header);
    // The body remains mounted when closed, so Rune can reverse the same
    // height track. Its children leave inside the moving clip.
    let prose = theme.reader_body_style(state.appearance.reader);
    let mut body = col()
        .key("overview-body")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .gap(12.0)
        .clip_soft(0.0)
        .fold_glide(theme.kit.motion.disclosure)
        .fold_feather(0.0)
        .motion(theme.kit.motion.disclosure);
    if let Some(preview) = &preview {
        if state.ai.overview_expanded {
            if !preview.gist.is_empty() {
                body = body.child(
                    text(&preview.gist)
                        .key("overview-gist")
                        .font(prose)
                        .color(theme.colors.text)
                        .wrap(),
                );
            }
            for (index, point) in preview.points.iter().enumerate() {
                body = body.child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .child(text("•").font(prose).color(theme.colors.muted))
                        .child(
                            text(point)
                                .key(format!("overview-point-{index}"))
                                .font(prose)
                                .color(theme.colors.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        ),
                );
            }
            if preview.gist.is_empty() && preview.points.is_empty() {
                body = body.child(message(
                    "Your saved summary is ready to read.",
                    "overview-ready",
                    theme,
                ));
            }
        }
    } else if active {
        body = body.child(message(
            "You can keep reading while it’s prepared.",
            "overview-progress",
            theme,
        ));
    } else {
        let detail = if offline {
            "Connect to create an overview."
        } else if !state.ai.loaded && failed {
            "Couldn’t check summary availability."
        } else if state.ai.loaded && !state.ai.can_summarize {
            "Available when this source has readable text."
        } else if failed {
            "Try again to create the gist and key points."
        } else {
            "The gist and key points, before you start."
        };
        body = body.child(message(
            detail,
            if failed {
                "overview-error"
            } else {
                "overview-description"
            },
            theme,
        ));
    }
    if !ready || state.ai.overview_expanded {
        body = body.pt(12.0);
    }
    card = card.child(body);
    if ready && active {
        card = card.child(
            message(
                "Updating · Your saved overview is still available.",
                "overview-progress",
                theme,
            )
            .pt(12.0),
        );
    } else if ready && failed && !offline {
        card = card.child(
            message(
                "Couldn’t update the summary. Your saved overview is still available.",
                "overview-error",
                theme,
            )
            .pt(12.0),
        );
    }
    if ready && offline {
        card = card.child(
            message(
                "Saved summary · Available offline",
                "overview-offline",
                theme,
            )
            .pt(12.0),
        );
    }
    let mut actions = row()
        .key("overview-actions")
        .w_full()
        .min_w(0.0)
        .pt(if !ready || active || failed { 8.0 } else { 0.0 })
        .center_y()
        .gap(8.0);
    if active {
        actions = actions.child(el().grow(1.0)).child(
            Button::new("Cancel")
                .variant(ButtonVariant::GhostMuted)
                .disabled(locked)
                .on_press_tx(State::cancel_summary)
                .build(&theme.kit)
                .key("overview-cancel"),
        );
    } else if !ready || failed {
        if offline || (!state.ai.loaded && failed) {
            actions = actions.child(
                Button::new("Try again")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(
                        state.ai.busy || state.ai.loading || state.connection.session.is_none(),
                    )
                    .on_press_tx(State::refresh_ai)
                    .build(&theme.kit)
                    .key("overview-refresh"),
            );
        } else {
            actions = actions.child(
                Button::new(if failed {
                    "Retry overview"
                } else {
                    "Get overview"
                })
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .disabled(!can_generate)
                .on_press_tx(State::request_summary)
                .build(&theme.kit)
                .key("overview-generate"),
            );
        }
    }
    Some(
        col()
            .key("overview-accent-frame")
            .w_full()
            .min_w(0.0)
            .radius(12.0)
            .border(0.5, theme.surface.border)
            .child(card.child(actions)),
    )
}

fn message(value: &str, key: &str, theme: &ResolvedTheme) -> El {
    text(value)
        .key(key)
        .role("status")
        .font(theme.type_.body)
        .color(theme.colors.muted)
        .wrap()
}
