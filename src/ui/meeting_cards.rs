//! Recording components for the standard document reader.
//! This module owns no page, document heading, or scroll container.
use crate::{
    State,
    meeting_processing::{Action, Engine, SpeechEngine},
    meeting_view::{self, MeetingPoint, MeetingSection},
    theme::ResolvedTheme,
};
use rune::{
    Color, Cursor, El, GrowthSpec, ScrollSpec, Spring, TextStyle, col, el, icon, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

fn section_title(state: &State, t: &ResolvedTheme) -> TextStyle {
    let scale = state.appearance.reader.text_size.points() / 16.0;
    TextStyle {
        size: 14.0 * scale,
        line_height: 20.0 * scale,
        ..t.type_.label
    }
}
const CONTROL: Spring = Spring::new(0.25, 0.0);
const DISCLOSURE: Spring = Spring::new(0.20, 0.0);
const LAYOUT: Spring = Spring::new(0.40, 0.0);

/// Recording-specific content inserted into the ordinary document article.
pub(super) fn content(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let m = &state.meeting;
    let mut content = col().key("recording-content").w_full().min_w(0.0).gap(16.0);
    if let Some(notice) = super::meeting::transcription_notice(state, t) {
        content = content.child(notice);
    }
    if state.is_local_library() && let Some(id) = m.document_id.as_deref() {
        if let Some(live) = state.meeting_processing.live.get(id) {
            let status = if m.phase.capturing() { live.providers.status() }
                else { "Finishing live processing…" };
            content = content.child(text(status).role("status").font(t.type_.caption)
                .color(t.colors.muted).wrap());
        }
        if let Some((_, action)) = state.meeting_processing.job.as_ref().filter(|(job, _)| job == id) {
            content = content.child(text(action.status()).role("status").font(t.type_.caption)
                .color(t.colors.muted).wrap());
        }
        if let Some((_, error)) = state.meeting_processing.error.as_ref().filter(|(job, _)| job == id) {
            content = content.child(text(error).role("alert").font(t.type_.caption)
                .color(t.colors.danger).wrap());
        }
    }
    for (key, error) in [
        ("meeting-reader-error", &m.error),
        ("meeting-reader-overlay-warning", &m.overlay_error),
        ("meeting-ai-error", &m.ai_error),
    ] {
        if let Some(error) = error {
            content = content.child(
                text(error)
                    .key(key)
                    .role("alert")
                    .font(t.type_.caption)
                    .color(t.colors.danger)
                    .wrap(),
            );
        }
    }
    content.child(if m.show_transcript {
        col()
            .key("meeting-transcript-pane")
            .w_full()
            .min_w(0.0)
            .child(super::meeting::transcript(state, t))
    } else {
        document_sections(state, t, reduced)
    })
}

pub(super) fn pending(state: &State, t: &ResolvedTheme) -> El {
    col()
        .key("recording-session-pending")
        .w_full()
        .gap(12.0)
        .child(
            text(
                "This recording will be available when the current recording finishes processing.",
            )
            .role("status")
            .font(t.type_.reader_body)
            .color(t.colors.muted)
            .wrap(),
        )
        .child(
            Button::new("Open current recording")
                .variant(ButtonVariant::Ghost)
                .disabled(state.meeting.document_id.is_none())
                .on_press(|s: &mut State| s.meeting_open())
                .build(&t.kit)
                .key("recording-session-open"),
        )
}

pub(super) fn notes(state: &State, t: &ResolvedTheme) -> El {
    let [width, height] = rune::memo::layout_size("source-reader").unwrap_or([720.0, 760.0]);
    let compact = height < 640.0 || width < 500.0;
    if state.meeting.notes_open {
        let editor = col()
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(
                row()
                    .w_full()
                    .px(16.0)
                    .py(6.0)
                    .center_y()
                    .child(
                        text("My notes")
                            .font(t.type_.label)
                            .color(t.colors.text)
                            .grow(1.0),
                    )
                    .child(
                        Button::new("Done")
                            .variant(ButtonVariant::Ghost)
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut State| s.meeting.notes_open = false)
                            .build(&t.kit),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(super::meeting::personal_notes(state, t).padding(16.0)),
            );
        return col()
            .key("meeting-notes-drawer")
            .w_full()
            .h(if compact { 140.0 } else { 200.0 })
            .min_h(0.0)
            .fill(t.surface.panel)
            .border_sides([0.5, 0.0, 0.0, 0.0], t.colors.border)
            .child(
                row()
                    .w_full()
                    .h_full()
                    .pl(super::reader::left_inset(t))
                    .pr(t.space.reader_x)
                    .justify_center()
                    .child(
                        super::annotation_margin::frame(state, editor, el(), t)
                            .key("document-footer-frame")
                            .h_full(),
                    ),
            );
    }
    super::meeting_attached_notes::composer(state, t)
}

pub(super) fn stop_when_offscreen(state: &State, t: &ResolvedTheme) -> El {
    if state.meeting.phase.can_stop() && !recorder_visible(state) {
        Button::new("Stop")
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.meeting_stop())
            .build(&t.kit)
            .key("meeting-toolbar-stop")
            .no_window_drag()
            .label("Stop recording")
            .help("Stop and save this recording")
    } else {
        el()
    }
}

pub(super) fn actions(state: &State, t: &ResolvedTheme) -> El {
    let m = &state.meeting;
    let selected = if state.ai.view == crate::ai::AiView::Summary {
        2
    } else if m.show_transcript {
        1
    } else {
        0
    };
    let mut tools = row()
        .key("recording-content-actions")
        .min_w(0.0)
        .center_y()
        .flex_wrap()
        .gap(6.0);
    // Existing document-level notes remain reachable; new recordings use the
    // section composer, so an empty second notes editor need not compete with it.
    if m.notes_open || !m.notes.text.trim().is_empty() || !m.saved_notes.trim().is_empty() {
        tools = tools.child(
            Button::new("My notes")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.meeting.notes_open = !s.meeting.notes_open)
                .build(&t.kit)
                .key("meeting-notes-toggle")
                .expanded(m.notes_open)
                .help("Open document notes"),
        );
    }
    if m.phase.capturing() {
        tools = tools.child(
            Button::new("Jump to live")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut State, tx| {
                    s.meeting_note_follow();
                    s.set_ai_view(crate::ai::AiView::Source, tx);
                    s.meeting.show_transcript = false;
                    tx.scroll_to_instant(s.selected_reader_key(), 0.0, f32::MAX);
                })
                .build(&t.kit)
                .key("meeting-jump-live"),
        );
    }
    if selected == 0 && !m.phase.capturing() && m.live_note.is_some() && m.final_note.is_some() {
        tools = tools.child(
            Button::new(if m.final_insights() {
                if state.is_local_library() { "Chunk insights" } else { "Live draft" }
            } else {
                "Final insights"
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.meeting_toggle_insights())
            .build(&t.kit)
            .key("meeting-insights-mode"),
        );
    }
    if state.is_local_library() {
        if !state.library.trash && state.local_meeting_processing_target().is_some() {
            let transcribed = !m.transcript.is_empty();
            let apple_available = crate::fluid_speech::macos_major().is_some_and(|major| major >= 26);
            let (local, byok) = if transcribed {
                (
                    ("Insights on this Mac", Action::Insights(Engine::OnDevice), "Generate insights with Apple Intelligence"),
                    ("Insights with Mistral", Action::Insights(Engine::Byok), "Send transcript excerpts directly to Mistral with your API key"),
                )
            } else {
                (
                    ("Transcribe with Apple Speech", Action::Transcribe(SpeechEngine::Apple), if apple_available {
                        "Use the built-in on-device speech model"
                    } else {
                        "Apple Speech transcription requires macOS 26 or later"
                    }),
                    ("Transcribe with Soniox", Action::Transcribe(SpeechEngine::Soniox), "Send audio directly to Soniox with your API key"),
                )
            };
            let busy = state.meeting_processing.job.is_some()
                || m.document_id.as_ref().is_some_and(|id| state.meeting_processing.live.contains_key(id));
            let mut options = vec![(local, "local-meeting-process", ButtonVariant::Neutral, busy || (!transcribed && !apple_available))];
            if !transcribed && crate::fluid_speech::supported() && crate::fluid_speech::installed() {
                options.push((
                    ("Transcribe with Fluid Speech Pro", Action::Transcribe(SpeechEngine::Fluid), "Use the downloaded model on this Mac"),
                    "fluid-meeting-process",
                    if apple_available { ButtonVariant::Ghost } else { ButtonVariant::Neutral },
                    busy || state.meeting_processing.fluid.busy,
                ));
            }
            options.push((byok, "byok-meeting-process", ButtonVariant::Ghost, busy));
            for ((label, action, help), key, variant, disabled) in options {
                tools = tools.child(Button::new(label)
                    .variant(variant)
                    .control_size(ControlSize::Small)
                    .disabled(disabled)
                    .on_press(move |s: &mut State| s.start_meeting_processing(action))
                    .build(&t.kit)
                    .key(key)
                    .help(help));
            }
        }
        return tools;
    }
    if !m.phase.capturing() && !m.phase.working() && m.error.is_some() {
        tools = tools.child(
            Button::new("Retry audio processing")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.meeting_retry())
                .build(&t.kit)
                .key("meeting-reader-retry"),
        );
    }
    tools.children((selected == 0).then(|| {
        IconButton::new(&super::icons::REFRESH)
            .variant(IconButtonVariant::Ghost)
            .label(if m.ai_working {
                "Updating insights"
            } else {
                "Refresh insights"
            })
            .help(if m.phase.capturing() {
                "Refresh live notes · notes also update automatically"
            } else if m.final_note.is_none() {
                "Create a meeting summary"
            } else {
                "Refresh meeting summary"
            })
            .disabled(m.ai_working || m.document_id.is_none() || state.sync.offline)
            .on_press(|s: &mut State| s.meeting_refresh_ai(!s.meeting.phase.capturing()))
            .build(&t.kit)
            .key("meeting-ai-refresh")
    }))
}

fn recorder_visible(state: &State) -> bool {
    let card = rune::memo::window_layout("recording-hero");
    let viewport = rune::memo::window_layout(&state.selected_reader_key());
    card.zip(viewport).is_none_or(|(card, viewport)| {
        card[1] >= viewport[1] && card[1] + card[3] <= viewport[1] + viewport[3]
    })
}

fn document_sections(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let m = &state.meeting;
    if state.is_local_library() && !m.phase.capturing() && m.live_note.is_none()
        && m.transcript.is_empty() && m.transcript_text.is_empty() {
        return col()
            .key("recording-note-sections")
            .w_full()
            .children((m.phase == crate::meeting_view::MeetingPhase::Ready).then(|| {
                text("Audio saved on this Mac.")
                    .font(t.reader_body_style(state.appearance.reader))
                    .color(t.colors.muted)
                    .wrap()
            }));
    }
    let mut stack = col()
        .key("recording-note-sections")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .growth(GrowthSpec {
            spring: LAYOUT,
            edge: rune::growth::StreamEdge {
                // A disclosure reveals only the space it has opened. The
                // unmasked streaming variant otherwise lets new text paint
                // across the following insights while the row is still short.
                clip: true,
                ..rune::growth::edge::NO_MASK
            },
        });
    if m.ai_stale {
        stack = stack.child(
            text("New transcript is available. Refresh to update these notes.")
                .font(t.type_.caption)
                .color(t.colors.muted)
                .wrap(),
        );
    }
    if let Some(note) = m.displayed_note() {
        for (index, section) in note.sections.iter().enumerate() {
            let collapsed = !m.section_expanded(index);
            let notes = if super::annotation_margin::wide(state, t) {
                None
            } else {
                super::meeting_attached_notes::section_notes(state, &section.id, collapsed, t)
            };
            let id = section.id.clone();
            let card = if m.active_section_index() == Some(index) || state.find.open {
                document_section(state, section, index, t, reduced)
            } else {
                rune::memo(
                    format!("meeting-section-{}", m.section_key(index)),
                    section_version(state, section, index, t, reduced),
                    || document_section(state, section, index, t, reduced),
                )
            };
            let section_row = col()
                .key(format!("recording-section-row-{}", section.id))
                .w_full()
                .min_w(0.0)
                // The direct growth row owns the fold, including inline notes.
                // Sibling positions then follow its presented height, with no
                // separate layout spring chasing the disclosure.
                .fold_glide(DISCLOSURE)
                .fold_feather(0.0)
                .gap(10.0)
                .on_background_press(move |s: &mut State| s.meeting_note_select(id.clone()));
            let section_row = section_row.child(card).children(notes);
            stack = stack.child(section_row);
        }
        if note.sections.is_empty() {
            stack = stack.child(if state.is_local_library() {
                text("No meeting insights were found. The transcript is available.")
                    .font(t.reader_body_style(state.appearance.reader)).color(t.colors.muted).wrap()
            } else {
                waiting(state, t, reduced)
            });
        }
    } else if m.phase.capturing() || m.phase.working() {
        stack = stack.child(waiting(state, t, reduced));
    } else {
        stack = stack
            .child(
                text(if m.transcript.is_empty() && m.transcript_text.is_empty() {
                    "Your audio is saved. Notes will appear when a transcript is available."
                } else {
                    if state.is_local_library() {
                        "Generate insights to review key points and actions with their transcript sources."
                    } else {
                        "Create a summary to organize this recording into sections."
                    }
                })
                .font(t.reader_body_style(state.appearance.reader))
                .color(t.colors.muted)
                .wrap()
                .padding(18.0),
            )
            .children(if super::annotation_margin::wide(state, t) {
                None
            } else {
                super::meeting_attached_notes::section_notes(
                    state,
                    crate::meeting_notes::PENDING_SECTION_ID,
                    false,
                    t,
                )
            });
    }
    stack
}

fn waiting(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let local = state.is_local_library();
    let live = state.meeting.document_id.as_ref()
        .is_some_and(|id| state.meeting_processing.live.contains_key(id));
    col()
        .key("meeting-pending-section")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            text(if state.meeting.phase.capturing() {
                if local && live { "Live insights" } else if local { "Recording" } else { "Live note" }
            } else {
                "Preparing notes…"
            })
            .font(section_title(state, t))
            .color(t.colors.heading),
        )
        .child(
            text(if state.meeting.phase.capturing() {
                if local && live { "Listening for insights…" } else if local {
                    "Audio is being saved on this Mac."
                } else { "Listening and shaping your next section" }
            } else {
                state.meeting.phase.label()
            })
            .font(t.type_.caption)
            .color(t.colors.muted),
        )
        .children(
            (!local && state.meeting.phase.capturing())
                .then(|| super::meeting_credits::credits(state, t, "pending", 0.0, None, reduced)),
        )
        .children(if super::annotation_margin::wide(state, t) {
            None
        } else {
            super::meeting_attached_notes::section_notes(
                state,
                crate::meeting_notes::PENDING_SECTION_ID,
                false,
                t,
            )
        })
}

fn section_version(
    state: &State,
    section: &MeetingSection,
    index: usize,
    t: &ResolvedTheme,
    reduced: bool,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let m = &state.meeting;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    m.document_id.hash(&mut hash);
    // Settled cards do not rebuild on every transcript or playback-clock tick.
    (
        t as *const ResolvedTheme as usize,
        reduced,
        m.section_expanded(index),
        m.playback_available,
        m.phase.capturing(),
        m.ai_working,
        state.meeting_note_target(),
        state.appearance.reader.text_size.points().to_bits(),
        state.appearance.reader.line_spacing.factor().to_bits(),
        &m.expanded_evidence,
    )
        .hash(&mut hash);
    m.section_key(index).hash(&mut hash);
    m.section_span(index)
        .map(|(start, end)| (start.to_bits(), end.to_bits()))
        .hash(&mut hash);
    section.id.hash(&mut hash);
    section.heading.hash(&mut hash);
    for point in &section.points {
        point.id.hash(&mut hash);
        point.text.hash(&mut hash);
        point.kind.hash(&mut hash);
        for evidence in &point.evidence {
            evidence.quote.hash(&mut hash);
            evidence.start_seconds.map(f64::to_bits).hash(&mut hash);
            evidence.end_seconds.map(f64::to_bits).hash(&mut hash);
        }
    }
    hash.finish()
}

fn document_section(
    state: &State,
    section: &MeetingSection,
    index: usize,
    t: &ResolvedTheme,
    reduced: bool,
) -> El {
    let m = &state.meeting;
    let key = m.section_key(index);
    let expanded = m.section_expanded(index);
    let active = m.active_section_index() == Some(index);
    let span = m.section_span(index);
    let (start, end) = span.unwrap_or((0.0, 0.0));
    let toggle = key.clone();
    let header_key = format!("meeting-section-title-{key}");
    let id = section.id.clone();
    let mut header = row()
        .key(&header_key)
        .w_full()
        .min_w(0.0)
        .min_h(24.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label(format!(
            "{} {}",
            if expanded { "Collapse" } else { "Expand" },
            section.heading
        ))
        .expanded(expanded)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .radius(4.0)
        .hover(t.colors.hover)
        .press(t.colors.pressed)
        .token_motion(CONTROL)
        .focus_ring(2.0, 2.0, t.colors.focus)
        .on_press_tx(move |s: &mut State, tx| {
            s.meeting_note_select(id.clone());
            if expanded {
                s.meeting.expanded_sections.remove(&toggle);
                s.meeting.collapsed_sections.insert(toggle.clone());
            } else {
                s.meeting.collapsed_sections.remove(&toggle);
                s.meeting.expanded_sections.insert(toggle.clone());
            }
            tx.keep_on_screen(&header_key);
            if tx.by_keys() {
                tx.instant();
            } else {
                tx.animated();
            }
        })
        .child(
            state.find.plain(&format!("meeting-heading-{key}"), &section.heading, t)
                .font(section_title(state, t))
                .color(t.colors.heading)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        );
    header = header.child(
        icon(t.kit.glyph.chevron_down, 14.0)
            .rotate(if expanded {
                0.0
            } else {
                -std::f32::consts::FRAC_PI_2
            })
            .rotate_motion(DISCLOSURE)
            .color(t.colors.muted)
            .a11y_hidden(),
    );
    if state.is_local_library()
        && let Some(kind) = section.points.first().and_then(|point| point.kind.as_deref())
    {
        let kind = match kind {
            "decision" => "Decision",
            "action" => "Action item",
            "question" => "Question",
            _ => "Key point",
        };
        header = header.child(text(kind).font(t.type_.caption).color(t.colors.muted));
    }
    header = header.child(
        text(if span.is_none() {
            "--:--".into()
        } else if active {
            format!("{}–now", meeting_view::clock(start))
        } else {
            format!(
                "{}–{}",
                meeting_view::clock(start),
                meeting_view::clock(end)
            )
        })
        .key(format!("meeting-section-time-{key}"))
        .font(t.type_.caption.features("'tnum' 1"))
        .color(t.colors.muted),
    );
    let mut body = col()
        .key(format!("meeting-section-{key}"))
        .role("group")
        .label(format!("Insight: {}", section.heading))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .radius(10.0)
        .fill(if t.kit.dark {
            t.surface.panel
        } else {
            t.surface.inset
        })
        .border(0.5, t.surface.border)
        .gap(12.0)
        .child(header);
    if expanded {
        for (point_index, point) in section.points.iter().enumerate() {
            body = body.child(point_view(state, point, &key, point_index, t));
        }
        if active && !state.is_local_library() && state.meeting.transcription_error.is_none() {
            body = body.child(
                col()
                    .key("meeting-live-speech")
                    .w_full()
                    .min_w(0.0)
                    .pt(12.0)
                    .border_sides([0.5, 0.0, 0.0, 0.0], t.surface.border)
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .center_y()
                            .gap(8.0)
                            .child(
                                text("Live transcript")
                                    .font(t.type_.caption_medium)
                                    .color(t.colors.muted),
                            )
                            .child(el().grow(1.0))
                            .child(
                                text(if m.ai_working {
                                    "Updating notes…"
                                } else {
                                    "Listening"
                                })
                                .font(t.type_.caption)
                                .color(t.colors.muted),
                            ),
                    )
                    .child(super::meeting_credits::credits(
                        state,
                        t,
                        &section.id,
                        start,
                        None,
                        reduced,
                    )),
            );
        }
        let id = section.id.clone();
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(el().grow(1.0))
                .child(
                    Button::new("Add note")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Mini)
                        .on_press_tx(move |s: &mut State, tx| {
                            s.meeting_note_select(id.clone());
                            tx.focus("meeting-section-note-input", true);
                        })
                        .build(&t.kit)
                        .key(format!("meeting-section-note-{}", section.id)),
                ),
        );
    }
    body
}

fn kind_color(kind: Option<&str>, t: &ResolvedTheme) -> Color {
    let hex = match (kind.unwrap_or_default(), t.kit.dark) {
        ("decision", false) => "#43836e",
        ("decision", true) => "#7eb49e",
        ("action" | "follow_up", false) => "#587fa9",
        ("action" | "follow_up", true) => "#8daed3",
        ("question" | "risk" | "decision_signal", false) => "#a17b3e",
        ("question" | "risk" | "decision_signal", true) => "#cbae73",
        _ => return t.colors.muted.alpha(0.65),
    };
    rune::color::hex(hex).unwrap()
}

fn point_view(
    state: &State,
    point: &MeetingPoint,
    section_key: &str,
    index: usize,
    t: &ResolvedTheme,
) -> El {
    let point_key = format!(
        "{section_key}-{}",
        if point.id.is_empty() {
            index.to_string()
        } else {
            point.id.clone()
        }
    );
    let expanded = state.meeting.expanded_evidence.as_deref() == Some(point_key.as_str());
    let toggle = point_key.clone();
    let prose = t.reader_body_style(state.appearance.reader);
    let mut line = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_start()
        .child(
            row().w(14.0).h(prose.line_height).center().child(
                el().size(5.0, 5.0)
                    .radius(2.5)
                    .fill(kind_color(point.kind.as_deref(), t))
                    .a11y_hidden(),
            ),
        )
        .child(
            state.find.plain(&format!("meeting-point-{point_key}"), &point.text, t)
                .font(prose)
                .color(t.colors.text)
                .wrap()
                .selectable(true)
                .grow(1.0)
                .min_w(0.0),
        );
    if !point.evidence.is_empty() {
        line = line.child(
            Button::new(if expanded { "Hide" } else { "Source" })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press(move |s: &mut State| {
                    s.meeting.expanded_evidence =
                        if s.meeting.expanded_evidence.as_deref() == Some(toggle.as_str()) {
                            None
                        } else {
                            Some(toggle.clone())
                        }
                })
                .build(&t.kit)
                .key(format!("meeting-evidence-toggle-{point_key}"))
                .label(if expanded {
                    "Hide supporting transcript evidence"
                } else {
                    "Show supporting transcript evidence"
                }),
        );
    }
    let mut body = col()
        .key(format!("meeting-point-{point_key}"))
        .role("group")
        .label(point.kind.as_deref().unwrap_or("Note").replace('_', " "))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(line);
    if expanded {
        let mut source = col()
            .key(format!("meeting-evidence-{point_key}"))
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .padding(12.0)
            .radius(6.0)
            .fill(t.colors.code_bg)
            .child(
                text("Supporting source")
                    .font(t.type_.caption_medium)
                    .color(t.colors.muted),
            );
        for (evidence_index, evidence) in point.evidence.iter().enumerate() {
            let mut quote = col().w_full().min_w(0.0).gap(4.0).child(
                state.find.plain(&format!("meeting-evidence-{point_key}-{evidence_index}"), &evidence.quote, t)
                    .font(prose)
                    .color(t.colors.text)
                    .wrap()
                    .selectable(true),
            );
            if let Some(seconds) = evidence
                .start_seconds
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            {
                quote = quote.child(
                    Button::new(format!("Listen from {}", meeting_view::clock(seconds)))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .disabled(
                            !state.meeting.playback_available || state.meeting.phase.capturing(),
                        )
                        .on_press(move |s: &mut State| {
                            s.meeting_seek(seconds);
                            if !s.meeting.playing && !s.meeting.playback_loading {
                                s.meeting_toggle_playback();
                            }
                        })
                        .build(&t.kit),
                );
            }
            source = source.child(quote);
        }
        body = body.child(source.pl(22.0));
    }
    body
}
