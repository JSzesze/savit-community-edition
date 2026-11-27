//! The production and Playground intake surfaces share the same toast and dither.
use super::{icons, processing, surfaces};
use crate::{
    State,
    import_feedback::{Phase, Receipt, Source},
    theme::ResolvedTheme,
};
use rune::{
    Color, El, LiveRegion, LoopSpec, Spring, SpringPair, Transition, col, el, icon, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

pub(super) fn toast<S: 'static>(
    key: &'static str,
    title: &str,
    detail: &str,
    phase: processing::Phase,
    action: Option<El>,
    available: f32,
    bottom: f32,
    theme: &ResolvedTheme,
    reduced_motion: bool,
    dismiss: impl Fn(&mut S) + 'static,
) -> El {
    let width = 332.0_f32.min(available);
    let travel = if reduced_motion {
        Transition::opacity()
    } else {
        Transition::asymmetric(
            Transition::offset(0.0, 10.0).combined(Transition::opacity()),
            Transition::offset(0.0, 7.0).combined(Transition::opacity()),
        )
    }
    .springs(SpringPair::new(
        Spring::new(0.23, 0.0),
        Spring::new(0.17, 0.0),
    ));
    let detail_color = if phase == processing::Phase::Failed {
        theme.colors.danger
    } else {
        theme.colors.muted
    };
    let message = col()
        .key("drop-toast-message")
        .role("status")
        .label(title)
        .description(detail)
        .help(detail)
        .live_region(LiveRegion::Polite)
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            text(title)
                .font(theme.type_.row_title)
                .color(theme.colors.text)
                .truncate(),
        )
        .child(
            row()
                .w_full()
                .h(theme.type_.caption.line_px())
                .gap(4.0)
                .center_y()
                .child_exit(Transition::none())
                .children((phase == processing::Phase::Ready).then(|| {
                    icon(theme.kit.glyph.check_small, 12.0)
                        .color(theme.kit.c.success.icon)
                        .a11y_hidden()
                }))
                .child(
                    text(detail)
                        .key(format!("drop-toast-detail-{detail}"))
                        .font(theme.type_.caption)
                        .color(detail_color)
                        .truncate()
                        .transition(Transition::opacity().springs(processing::presence())),
                ),
        );
    surfaces::overlay(
        row()
            .w(width)
            .px(14.0)
            .pt(10.0)
            .pb(16.0)
            .gap(8.0)
            .center_y(),
        theme,
    )
    .key(key)
    .pin(None, None, Some(16.0), Some(bottom))
    .transition(travel)
    .clip_rounded(theme.surface.radius)
    .children(
        (phase == processing::Phase::Working)
            .then(|| dither_activity(theme.colors.accent, width, reduced_motion)),
    )
    .child(message)
    .children(action)
    .child(
        IconButton::new(theme.kit.glyph.close)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .label("Dismiss import notification")
            .on_press_tx(move |s: &mut S, tx| {
                dismiss(s);
                tx.animated();
            })
            .build(&theme.kit)
            .key("drop-toast-dismiss"),
    )
}

fn dither_activity(ink: Color, toast_width: f32, reduced_motion: bool) -> El {
    const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    const PITCH: f32 = 3.4;
    const ROWS: usize = 8;
    let width = (toast_width * 0.57).min(152.0);
    let columns = (width / PITCH).floor() as usize;
    let motion = if reduced_motion { "still" } else { "live" };
    let dots = (0..columns).flat_map(|x| {
        let position = x as f32 / columns as f32;
        let across = 1.0 - position;
        // Neighboring columns share a crest, with smaller variations along its edge.
        let swell =
            0.5 + 0.30 * (position * 9.0 + 0.4).sin() + 0.20 * (position * 22.0 - 0.7).sin();
        let crest = 4.0 + (10.0 + 15.0 * swell) * (1.0 - 0.78 * position);
        (0..ROWS).filter_map(move |y| {
            let altitude = (y as f32 + 0.5) * PITCH;
            let fringe = (1.0 - altitude / crest).max(0.0).sqrt();
            if fringe == 0.0 {
                return None;
            }
            let threshold = f32::from(BAYER[y % 4][x % 4]) / 16.0;
            let edge = across * across * fringe;
            let low = edge
                * if y == 0 && threshold < 0.25 {
                    0.28
                } else {
                    0.02
                };
            let high = edge * (0.98 - 0.46 * threshold);
            let dot = el()
                .key(format!("drop-dither-{motion}-{x}-{y}"))
                .absolute(x as f32 * PITCH, (ROWS - 1 - y) as f32 * PITCH + 0.6)
                .size(2.0, 2.0)
                .radius(0.3)
                .fill(ink);
            Some(if reduced_motion {
                dot.opacity(if threshold < 0.5 { high * 0.85 } else { low })
            } else {
                let delay = y as f32 * 0.13 + position * 0.20 + swell * 0.13 + threshold * 0.11;
                dot.looping(LoopSpec::opacity(
                    f64::from(2.35 + 0.36 * swell),
                    f64::from(delay),
                    low,
                    high,
                ))
            })
        })
    });
    el().key("drop-toast-dither")
        .size(width, ROWS as f32 * PITCH)
        .pin(Some(0.0), None, None, Some(0.0))
        .inert()
        .a11y_hidden()
        .child_exit(Transition::none())
        .children(dots)
}

fn visual_phase(phase: Phase) -> processing::Phase {
    match phase {
        Phase::Offline => processing::Phase::Offline,
        Phase::Failed => processing::Phase::Failed,
        Phase::Ready => processing::Phase::Ready,
        _ => processing::Phase::Working,
    }
}

fn retry_action(receipt: &Receipt, theme: &ResolvedTheme) -> Option<El> {
    receipt.retryable.then(|| {
        let id = receipt.id.clone();
        let link = receipt.is_link();
        Button::new("Retry")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press_tx(move |s: &mut State, tx| {
                if link {
                    s.retry_link_import(&id, tx);
                } else {
                    s.retry_file_import(&id, tx);
                }
            })
            .build(&theme.kit)
            .key("import-retry")
    })
}

fn failed_actions(state: &State, receipt: &Receipt, theme: &ResolvedTheme) -> Option<El> {
    let retry = retry_action(receipt, theme);
    if !state.can_discard_file_import(receipt) && !state.can_discard_local_link(receipt) {
        return retry;
    }
    let id = receipt.id.clone();
    let link = receipt.is_link();
    let key = format!("import-discard-{id}");
    let discard = Button::new("Discard")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press_tx(move |s: &mut State, tx| {
            if link {
                s.discard_local_link(&id, tx);
            } else {
                s.discard_file_import(&id, tx);
            }
        })
        .build(&theme.kit)
        .key(key);
    Some(row().gap(4.0).center_y().children(retry).child(discard))
}

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    reduced_motion: bool,
    overlays: &mut Vec<El>,
) {
    if !state.library_available() {
        return;
    }
    let feedback = &state.import_feedback;
    let available = if state.shell.width > 0.0 {
        (state.shell.width - 32.0).max(1.0)
    } else {
        332.0
    };
    let entries: Vec<_> = feedback
        .entries
        .iter()
        .filter(|receipt| Some(receipt.batch) == feedback.notice)
        .collect();
    if let Some(first) = entries.first() {
        let active = entries
            .iter()
            .find(|entry| !entry.phase.terminal() && entry.phase != Phase::Offline)
            .or_else(|| entries.iter().find(|entry| entry.phase == Phase::Offline))
            .or_else(|| entries.iter().find(|entry| entry.phase == Phase::Failed))
            .copied()
            .unwrap_or(first);
        let workspace = state
            .library
            .workspaces
            .iter()
            .find(|workspace| workspace.id == active.workspace)
            .map_or("Library", |workspace| workspace.name.as_str());
        let title = if entries.len() > 1 {
            format!("{} files", entries.len())
        } else {
            first.title.clone()
        };
        let detail = if active.phase == Phase::Ready {
            format!("Ready in {workspace}")
        } else if active.phase == Phase::Failed {
            active
                .error
                .clone()
                .unwrap_or_else(|| "Import failed".into())
        } else {
            active.status_label().into()
        };
        let id = active.id.clone();
        let show = || {
            Button::new("Show")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(move |s: &mut State, tx| s.show_import(&id, tx))
                .build(&theme.kit)
                .label("Show in Library")
                .key("drop-toast-action")
        };
        let action = if matches!(active.phase, Phase::Failed | Phase::Offline) {
            failed_actions(state, active, theme).or_else(|| active.document.is_some().then(show))
        } else if active.phase == Phase::Discarding {
            None
        } else {
            Some(show())
        };
        overlays.push(toast::<State>(
            "drop-progress-toast",
            &title,
            &detail,
            visual_phase(active.phase),
            action,
            available,
            16.0,
            theme,
            reduced_motion,
            |s| s.import_feedback.dismiss(),
        ));
    }
    if let Some((title, detail)) = &feedback.rejection {
        overlays.push(toast::<State>(
            "drop-rejection-toast",
            title,
            detail,
            processing::Phase::Failed,
            None,
            available,
            if entries.is_empty() { 16.0 } else { 85.0 },
            theme,
            reduced_motion,
            |s| s.import_feedback.rejection = None,
        ));
    }
    if state.files.over && state.can_import_files() {
        let destination = state
            .capture_workspace()
            .and_then(|id| {
                state
                    .library
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == id)
            })
            .map_or("Library", |workspace| workspace.name.as_str());
        overlays.push(
            el().key("drop-target")
                .pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0))
                .border(1.0, theme.colors.accent.alpha(0.65))
                .radius(theme.radius.md)
                .inert()
                .a11y_hidden()
                .child(
                    surfaces::panel(
                        text(format!("Drop to save to {destination}"))
                            .font(theme.type_.caption_medium)
                            .color(theme.colors.text)
                            .px(10.0)
                            .py(6.0),
                        theme,
                    )
                    .pin(None, Some(44.0), Some(16.0), None)
                    .inert(),
                ),
        );
    }
}

fn pending_detail(receipt: &Receipt, theme: &ResolvedTheme) -> El {
    processing::status(
        "import-placeholder-status",
        receipt.status_label(),
        visual_phase(receipt.phase),
        theme,
    )
    .help(
        receipt
            .error
            .as_deref()
            .unwrap_or(receipt.status_label()),
    )
}

pub(super) fn pending_row(state: &State, receipt: &Receipt, theme: &ResolvedTheme) -> El {
    row()
        .key("import-placeholder")
        .role("listitem")
        .label(&receipt.title)
        .w_full()
        .h(super::document_row::detailed_height(theme))
        .padding(theme.space.row_pad)
        .gap(theme.space.md)
        .center_y()
        .child(
            icon(source_icon(receipt), 17.0)
                .color(theme.colors.muted)
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme.space.row_gap)
                .child(
                    text(&receipt.title)
                        .font(theme.type_.row_title)
                        .color(theme.colors.text)
                        .truncate(),
                )
                .child(
                    text(receipt.status_label())
                        .role("status")
                        .font(theme.type_.caption)
                        .color(if receipt.phase == Phase::Failed {
                            theme.colors.danger
                        } else {
                            theme.colors.muted
                        })
                        .help(
                            receipt
                                .error
                                .as_deref()
                                .unwrap_or(receipt.status_label()),
                        )
                        .truncate(),
                ),
        )
        .children(failed_actions(state, receipt, theme))
}

fn source_icon(receipt: &Receipt) -> &'static rune::Icon {
    match &receipt.source {
        Source::Link { .. } => &icons::LINK,
        Source::File => &icons::ARTICLE,
    }
}

pub(super) fn pending_card(state: &State, receipt: &Receipt, width: f32, theme: &ResolvedTheme) -> El {
    let status = pending_detail(receipt, theme);
    let footer = if state.can_discard_file_import(receipt) || state.can_discard_local_link(receipt) {
        col().gap(4.0).child(status).children(failed_actions(state, receipt, theme))
    } else {
        row().h(30.0).gap(6.0).center_y().child(status).children(retry_action(receipt, theme))
    };
    surfaces::panel(
        col()
            .key("import-placeholder")
            .w(width)
            .h(crate::gallery::CARD_HEIGHT)
            .role("listitem")
            .label(&receipt.title)
            .padding(12.0)
            .gap(12.0)
            .child(
                text(&receipt.title)
                    .font(theme.type_.row_title)
                    .color(theme.colors.text)
                    .truncate(),
            )
            .child(
                el().w_full()
                    .grow(1.0)
                    .radius(theme.radius.md)
                    .fill(theme.surface.inset)
                    .center()
                    .child(
                        icon(source_icon(receipt), 28.0)
                            .color(theme.colors.muted)
                            .a11y_hidden(),
                    ),
            )
            .child(footer.w_full()),
        theme,
    )
}

pub(super) fn slot(receipt: &Receipt, content: El) -> El {
    col()
        .key(format!("import-slot-{}", receipt.id))
        .w_full()
        .min_w(0.0)
        .child(content)
}
