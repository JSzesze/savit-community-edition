//! Capture stays small and always reachable; long review content scrolls independently.
use crate::{
    State,
    meeting_view::{self, MeetingPhase, SourceHealth},
    theme::ResolvedTheme,
};
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Markdown, TextArea};

pub(crate) fn widget(state: &State, theme: &ResolvedTheme) -> El {
    let meeting = &state.meeting;
    let idle = meeting.phase == MeetingPhase::Idle;
    let mut controls = row()
        .key("meeting-widget-controls")
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(10.0);
    if idle {
        controls = controls
            .child(
                Button::new("Record meeting")
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Small)
                    .disabled(
                        !crate::commands::Command::NewRecording.enabled(state),
                    )
                    .on_press_tx(State::meeting_start)
                    .build(&theme.kit)
                    .key("meeting-start")
                    .label("Record meeting"),
            )
            .child(
                text("Microphone + Mac audio")
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .truncate(),
            );
    } else {
        controls = controls
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        text(meeting.display_title())
                            .font(theme.type_.caption_medium)
                            .color(theme.colors.text)
                            .truncate(),
                    )
                    .child(
                        text(meeting.phase.label())
                            .font(theme.type_.caption)
                            .color(
                                if matches!(
                                    meeting.phase,
                                    MeetingPhase::Failed | MeetingPhase::Interrupted
                                ) {
                                    theme.colors.danger
                                } else {
                                    theme.colors.muted
                                },
                            )
                            .truncate(),
                    ),
            )
            .child(
                text(
                    if !meeting.phase.capturing()
                        && meeting.elapsed <= 0.0
                        && meeting.duration <= 0.0
                    {
                        "--:--".to_owned()
                    } else {
                        meeting_view::clock(meeting.elapsed)
                    },
                )
                .key("meeting-widget-time")
                .font(theme.type_.caption_medium)
                .color(theme.colors.text),
            );
        if meeting.phase.can_stop() {
            controls = controls.child(stop(theme));
        }
        controls = controls.child(
            Button::new("Open")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.meeting_open())
                .build(&theme.kit)
                .key("meeting-open")
                .label("Open recording"),
        );
        if can_offer_new(meeting.phase) {
            controls = controls.child(new_recording_button(state, theme));
        }
        if matches!(
            meeting.phase,
            MeetingPhase::Interrupted | MeetingPhase::Failed
        ) {
            controls = controls.child(
                Button::new("Dismiss")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.meeting_dismiss_widget())
                    .build(&theme.kit)
                    .key("meeting-widget-dismiss")
                    .label("Dismiss recording notice")
                    .help("Hide this notice. The recording and saved audio remain available."),
            );
        }
    }
    let mut body = col()
        .key("meeting-widget")
        .role("group")
        .label("Meeting recording")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(7.0)
        .child(controls);
    if meeting.phase.capturing() {
        body = body.child(health_row(state, theme));
    } else if !idle && !meeting.destination.is_empty() {
        body = body.child(
            text(format!("Saved to {}", meeting.destination))
                .key("meeting-destination")
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .truncate(),
        );
    }
    if meeting.phase == MeetingPhase::Recording
        && meeting.transcription_error.is_none()
        && let Some(preview) = meeting.preview()
    {
        body = body.child(
            text(preview)
                .key("meeting-live-preview")
                .font(theme.type_.caption)
                .color(theme.colors.text)
                .max_lines(2),
        );
    }
    if let Some(notice) = transcription_notice(state, theme) {
        body = body.child(notice);
    }
    if let Some(error) = &meeting.error {
        body = body.child(
            text(error)
                .key("meeting-widget-error")
                .role("alert")
                .font(theme.type_.caption)
                .color(theme.colors.danger)
                .wrap(),
        );
        if !meeting.phase.capturing() {
            body = body.child(
                Button::new("Retry")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.meeting_retry())
                    .build(&theme.kit)
                    .key("meeting-widget-retry"),
            );
        }
    }
    if let Some(warning) = &meeting.overlay_error {
        body = body.child(
            text(warning)
                .key("meeting-overlay-warning")
                .role("status")
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .wrap(),
        );
    }
    super::surfaces::panel(body, theme)
}

fn stop(theme: &ResolvedTheme) -> El {
    // Startup also accepts Stop. No unrelated sync/library busy flag disables it.
    Button::new("Stop")
        .variant(ButtonVariant::Danger)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| s.meeting_stop())
        .build(&theme.kit)
        .key("meeting-stop")
        .label("Stop recording")
        .help("Stop and save this recording")
}

fn health(source: &SourceHealth, name: &str, recording: bool, theme: &ResolvedTheme) -> El {
    let warning = recording && !source.available;
    let label = if source.label.trim().is_empty() {
        if source.available {
            "Capturing"
        } else {
            "Checking…"
        }
    } else {
        &source.label
    };
    let label = meeting_view::source_label(name, label);
    let mut meter = row().w(20.0).h(14.0).gap(2.0).center_y().a11y_hidden();
    let level = if source.level.is_finite() {
        source.level.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for shape in [0.45, 0.75, 1.0, 0.75, 0.45] {
        meter = meter.child(el().w(2.0).h(3.0 + 11.0 * level * shape).radius(1.0).fill(
            if warning {
                theme.colors.danger
            } else if source.available {
                theme.colors.accent
            } else {
                theme.colors.muted
            },
        ));
    }
    row()
        .min_w(0.0)
        .grow(1.0)
        .gap(6.0)
        .center_y()
        .child(meter)
        .child(
            text(&label)
                .font(theme.type_.caption)
                .color(if warning {
                    theme.colors.danger
                } else {
                    theme.colors.muted
                })
                .wrap(),
        )
        .role(if warning { "status" } else { "group" })
        .label(label)
}

pub(super) fn health_row(state: &State, theme: &ResolvedTheme) -> El {
    row()
        .key("meeting-source-health")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .flex_wrap()
        .child(
            health(
                &state.meeting.microphone,
                "Microphone",
                state.meeting.phase == MeetingPhase::Recording,
                theme,
            )
            .key("meeting-microphone-health"),
        )
        .child(
            health(
                &state.meeting.system_audio,
                "Mac audio",
                state.meeting.phase == MeetingPhase::Recording,
                theme,
            )
            .key("meeting-system-health"),
        )
}

fn timestamp(seconds: f64, state: &State, theme: &ResolvedTheme) -> El {
    let time = meeting_view::clock(seconds);
    if state.meeting.playback_available && !state.meeting.phase.capturing() {
        Button::new(&time)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut State| s.meeting_seek(seconds))
            .build(&theme.kit)
            .label(format!("Jump to {time}"))
    } else {
        text(time)
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .padding(4.0)
    }
}

pub(super) fn transcript(state: &State, theme: &ResolvedTheme) -> El {
    let meeting = &state.meeting;
    let mut body = col()
        .key("meeting-transcript")
        .w_full()
        .min_w(0.0)
        .gap(theme.reader.header_gap + theme.space.md);
    let cached_match = state.search_recording_passage();
    if let Some((source, range)) = cached_match.or_else(|| {
        if !meeting.transcript.is_empty() || meeting.transcript_text.trim().is_empty() {
            return None;
        }
        let source = meeting.transcript_text.as_str();
        let range = state.active_search_passage().and_then(|anchor| anchor.timestamp)
            .and_then(|timestamp| crate::semantic_search::time_range(source, timestamp))
            .unwrap_or(0..0);
        Some((source, range))
    }) {
        state.reader.minimap.markdown("meeting-transcript-text", source);
        let mut highlights = state.find.markdown("meeting-transcript", source, theme);
        if !range.is_empty() {
            highlights.extend(state.search_passage_highlight(source, range, theme));
        }
        return body.child(
            Markdown::new(source)
                .highlights(highlights)
                .style(theme.markdown_style(state.appearance.reader))
                .selectable(true)
                .build(&theme.kit)
                .key("meeting-transcript-text"),
        );
    }
    if meeting.transcript.is_empty() {
        return body.child(empty(
            if meeting.phase.capturing() {
                "Listening…"
            } else if meeting.phase.working() {
                "Your audio is saved. The transcript will appear when processing finishes."
            } else {
                "No transcript is available for this recording yet."
            },
            theme,
        ));
    }
    // The provider checkpoints short evidence chunks. Present adjacent chunks as
    // readable speaker turns without changing their immutable source identities.
    let mut groups: Vec<Vec<&crate::meeting_view::TranscriptTurn>> = Vec::new();
    for turn in &meeting.transcript {
        if let Some(group) = groups.last_mut()
            && group[0].speaker == turn.speaker
            && group
                .iter()
                .map(|t| t.text.split_whitespace().count())
                .sum::<usize>()
                < 110
        {
            group.push(turn);
        } else {
            groups.push(vec![turn]);
        }
    }
    let target = state.active_search_passage().and_then(|anchor| anchor.timestamp)
        .and_then(|seconds| groups.iter().rposition(|group| group[0].start_seconds <= seconds as f64));
    if target.is_some() {
        state.search_passage_rendered();
    }
    for (index, group) in groups.iter().enumerate() {
        let turn = group[0];
        let seconds = turn.start_seconds;
        let key = if turn.id.is_empty() {
            index.to_string()
        } else {
            turn.id.clone()
        };
        let mut turn_header = row().w_full().gap(8.0).center_y();
        if target == Some(index) {
            turn_header = turn_header.key(crate::semantic_search::PASSAGE_TARGET);
        }
        if !turn.speaker.trim().is_empty() {
            turn_header = turn_header.child(
                text(&turn.speaker)
                    .font(theme.type_.label)
                    .color(theme.colors.text),
            );
        }
        let words = group
            .iter()
            .map(|t| t.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        state.reader.minimap.block(&format!("meeting-turn-{key}"), &turn.speaker);
        body = body.child(
            col()
                .key(format!("meeting-turn-{key}"))
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    turn_header
                        .child(el().grow(1.0))
                        .child(timestamp(seconds, state, theme)),
                )
                .child(
                    Markdown::new(&words)
                        .highlights(state.find.markdown(&format!("meeting-turn-{key}"), &words, theme))
                        .style(theme.markdown_style(state.appearance.reader))
                        .selectable(true)
                        .build(&theme.kit),
                ),
        );
    }
    if meeting.phase.capturing() && meeting.transcription_error.is_none() {
        body = body.child(
            text("Listening…")
                .key("meeting-listening")
                .font(theme.type_.caption)
                .color(theme.colors.muted),
        );
    }

    body
}

pub(super) fn personal_notes(state: &State, theme: &ResolvedTheme) -> El {
    let meeting = &state.meeting;
    let mut body = col()
        .key("meeting-personal-notes")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            TextArea::new(&meeting.notes)
                .width(None)
                .rows(
                    if rune::memo::layout_size("source-reader").is_some_and(|[w, _]| w < 740.0) {
                        2
                    } else {
                        4
                    },
                )
                .label("Your meeting notes")
                .placeholder("Add a note…")
                .spellcheck(true)
                .disabled(meeting.notes_saving)
                .on_edit(|s: &mut State| &mut s.meeting.notes)
                .build(&theme.kit)
                .key("meeting-notes-input"),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(if meeting.notes_saving {
                        "Saving…"
                    } else if meeting.notes_dirty() {
                        "Unsaved changes"
                    } else {
                        "Saved"
                    })
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .grow(1.0),
                )
                .children(
                    (meeting.notes_dirty()
                        || meeting.notes_saving
                        || meeting.notes_error.is_some())
                    .then(|| {
                        Button::new("Save notes")
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Small)
                            .disabled(
                                !meeting.notes_dirty()
                                    || meeting.notes_saving
                                    || meeting.document_id.is_none()
                                    || state.sync.offline,
                            )
                            .on_press(|s: &mut State| s.meeting_save_notes())
                            .build(&theme.kit)
                            .key("meeting-notes-save")
                    }),
                ),
        );
    if let Some(error) = &meeting.notes_error {
        body = body
            .child(
                text(error)
                    .role("alert")
                    .font(theme.type_.caption)
                    .color(theme.colors.danger)
                    .wrap(),
            )
            .child(
                Button::new("Reload saved notes")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(
                        meeting.notes_saving || meeting.document_id.is_none() || state.sync.offline,
                    )
                    .on_press(|s: &mut State| s.meeting_reload_notes())
                    .build(&theme.kit)
                    .key("meeting-notes-reload")
                    .help("Replace this draft with the saved version."),
            );
    }
    body
}

fn empty(value: &str, theme: &ResolvedTheme) -> El {
    text(value)
        .font(theme.type_.body)
        .color(theme.colors.muted)
        .wrap()
}

fn can_offer_new(phase: MeetingPhase) -> bool {
    matches!(
        phase,
        MeetingPhase::Ready | MeetingPhase::Failed | MeetingPhase::Interrupted
    )
}

fn new_recording_button(state: &State, theme: &ResolvedTheme) -> El {
    Button::new("New recording")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .disabled(!crate::commands::Command::NewRecording.enabled(state))
        .on_press_tx(State::meeting_start)
        .build(&theme.kit)
        .key("meeting-new")
}

pub(super) fn transcription_notice(state: &State, theme: &ResolvedTheme) -> Option<El> {
    if state.meeting.phase != MeetingPhase::Recording {
        return None;
    }
    let error = state.meeting.transcription_error.as_ref()?;
    Some(
        row()
            .key("meeting-transcript-notice")
            .role("status")
            .label("Live transcript unavailable. Audio is still recording.")
            .w_full()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child(
                text("Live transcript unavailable · audio continues")
                    .font(theme.type_.caption)
                    .color(theme.colors.danger)
                    .max_lines(2)
                    .help(error)
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                Button::new("Retry transcript")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.meeting_retry_transcript())
                    .build(&theme.kit)
                    .key("meeting-transcript-retry"),
            ),
    )
}
