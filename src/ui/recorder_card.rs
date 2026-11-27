//! One instrument from capture through playback: stable geometry, shared audio
//! light, and a single transport control that changes its role in place.
use crate::{
    State,
    meeting_view::{self, MeetingPhase, SourceHealth},
    theme::ResolvedTheme,
};
use rune::{Cursor, El, Spring, SpringPair, TextStyle, Transition, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, RollingText};

const CONTROL: Spring = Spring::new(0.18, 0.0);
static PLAY: rune::Icon = rune::Icon {
    name: "recorder-play",
    view: 16.0,
    body: r#"<path d="M5 3.4a.6.6 0 0 1 .9-.52l7 4.08a1.2 1.2 0 0 1 0 2.08l-7 4.08a.6.6 0 0 1-.9-.52z" fill="currentColor"/>"#,
};
static PAUSE: rune::Icon = rune::Icon {
    name: "recorder-pause",
    view: 16.0,
    body: r#"<g fill="currentColor"><rect x="4" y="3" width="3" height="10" rx=".7"/><rect x="9" y="3" width="3" height="10" rx=".7"/></g>"#,
};
static STOP: rune::Icon = rune::Icon {
    name: "recorder-stop",
    view: 16.0,
    body: r#"<rect x="3" y="3" width="10" height="10" rx="2" fill="currentColor"/>"#,
};

fn swap(reduced: bool) -> Transition {
    let fade = Transition::opacity();
    let incoming = if reduced {
        fade
    } else {
        fade.combined(Transition::scale(0.92))
            .combined(Transition::blur(2.0))
    };
    Transition::asymmetric(
        incoming,
        Transition::opacity().combined(Transition::blur(if reduced { 0.0 } else { 2.0 })),
    )
    .springs(SpringPair::new(
        Spring::new(0.18, 0.0),
        Spring::new(0.12, 0.0),
    ))
}

pub(super) fn build(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let m = &state.meeting;
    let capturing = m.phase.capturing();
    let ink = t.colors.text;
    let status = if capturing {
        m.phase.label()
    } else if m.playback_loading {
        "Loading audio…"
    } else if m.playing {
        "Playing"
    } else if m.phase.working() {
        m.phase.label()
    } else {
        "Recorded audio"
    };
    let time = if capturing {
        meeting_view::clock(m.elapsed)
    } else {
        meeting_view::clock(if m.playback_position.is_finite() {
            m.playback_position.max(0.0)
        } else {
            0.0
        })
    };
    let detail = if capturing {
        "Live audio".into()
    } else if m.duration.is_finite() && m.duration > 0.0 {
        format!("of {}", meeting_view::clock(m.duration))
    } else {
        "of --:--".into()
    };
    let status_tone = if capturing {
        t.colors.danger
    } else if m.playing {
        t.colors.accent
    } else {
        t.colors.muted
    };
    let footer = if capturing {
        row()
            .key("meeting-source-health")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .gap(12.0)
            .flex_wrap()
            .child(
                source(
                    &m.microphone,
                    "Microphone",
                    m.phase == MeetingPhase::Recording,
                    t,
                )
                .key("meeting-microphone-health"),
            )
            .child(
                source(
                    &m.system_audio,
                    "Mac audio",
                    m.phase == MeetingPhase::Recording,
                    t,
                )
                .key("meeting-system-health"),
            )
    } else {
        row()
            .key("meeting-playback-controls")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .center_y()
            .child(skip("−15", -15.0, state, t))
            .child(skip("+15", 15.0, state, t))
            .child(super::recorder_timeline::build(state, t))
    };
    col()
        .key("recording-hero")
        .role("group")
        .label("Recorder")
        .w_full()
        .min_w(0.0)
        .h(156.0)
        .padding(16.0)
        .gap(8.0)
        .justify_between()
        .radius(12.0)
        .border(0.5, t.surface.border)
        .motion(CONTROL)
        .on_drawn_layout_tx(|s: &mut State, rect, tx| {
            s.meeting.recorder_motion.card(rect);
            tx.live_only();
        })
        .child(crate::effects::recorder_dither(
            t.colors.accent,
            t.colors.reader_bg,
            t.kit.dark,
        ))
        .child(
            row()
                .key("recorder-status")
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(7.0)
                .child(
                    el().size(6.0, 6.0)
                        .radius(3.0)
                        .fill(status_tone)
                        .token_motion(CONTROL)
                        .a11y_hidden(),
                )
                .child(
                    el().h(16.0).min_w(0.0).child(
                        text(status)
                            .key(format!("recorder-status-{status}"))
                            .font(t.type_.caption_medium)
                            .color(ink)
                            .transition(swap(reduced)),
                    ),
                ),
        )
        .child(
            row()
                .key("meeting-audio-transport")
                .w_full()
                .min_w(0.0)
                .h(52.0)
                .center_y()
                .gap(20.0)
                .justify_between()
                .child(
                    col()
                        .key("recorder-time-column")
                        .w(136.0)
                        .gap(0.0)
                        .child(timer(state, t, reduced, time))
                        .child(
                            text(detail)
                                .key("recorder-time-detail")
                                .font(t.type_.caption)
                                .color(t.colors.muted),
                        ),
                )
                .child(super::recorder_scope::build(state, t, reduced)),
        )
        .child(
            row()
                .key("recorder-footer")
                .w_full()
                .min_w(0.0)
                .h(36.0)
                .center_y()
                .gap(12.0)
                .child(footer)
                .child(transport(state, t, reduced)),
        )
}

fn timer(state: &State, t: &ResolvedTheme, reduced: bool, time: String) -> El {
    let m = &state.meeting;
    let capturing = m.phase.capturing();
    let value = if capturing {
        m.elapsed
    } else {
        m.playback_position
    };
    let font = TextStyle::new(28.0, 550.0).lh(34.0).features("'tnum' 1");
    let label = if reduced {
        text(time).font(font).color(t.colors.heading)
    } else {
        RollingText::new(
            format!(
                "recorder-clock-{}",
                m.document_id.as_deref().unwrap_or("new")
            ),
            time,
        )
        .value(if value.is_finite() {
            value.max(0.0).floor()
        } else {
            0.0
        })
        .font(font)
        .color(t.colors.heading)
        .spring(Spring::new(0.28, 0.0))
        .build(&t.kit)
    };
    label.key(if capturing {
        "meeting-elapsed"
    } else {
        "meeting-playback-time"
    })
}

fn transport(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let m = &state.meeting;
    let capturing = m.phase.capturing();
    let (glyph, caption, name) = if capturing {
        (
            &STOP,
            if m.phase.can_stop() {
                "Stop recording"
            } else {
                "Saving…"
            },
            "stop",
        )
    } else if m.playback_loading {
        (&PLAY, "Loading…", "loading")
    } else if m.playing {
        (&PAUSE, "Pause", "pause")
    } else {
        (&PLAY, "Play", "play")
    };
    let enabled = if capturing {
        m.phase.can_stop()
    } else {
        m.playback_available && !m.playback_loading
    };
    let background = if capturing {
        t.colors.text
    } else {
        t.colors.hover
    };
    let foreground = if capturing {
        t.colors.reader_bg
    } else {
        t.colors.text
    };
    let hover = if capturing {
        background.mix(foreground, 0.12)
    } else {
        t.colors.pressed
    };
    let pressed = if capturing {
        background.mix(foreground, 0.2)
    } else {
        t.colors.pressed.mix(t.colors.text, 0.04)
    };
    let action = row()
        .key("recorder-transport")
        .role("button")
        .label(if capturing {
            "Stop recording"
        } else if m.playing {
            "Pause recording"
        } else {
            "Play recording"
        })
        .help(if capturing {
            "Stop and save this recording"
        } else {
            "Play or pause recording"
        })
        .w(148.0)
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center()
        .radius(18.0)
        .fill(background)
        .hover(hover)
        .press(pressed)
        .press_scale(if reduced {
            1.0
        } else if capturing {
            0.97
        } else {
            0.985
        })
        .token_motion(CONTROL)
        .focus_ring(2.0, 3.0, t.colors.focus)
        .cursor(Cursor::Pointer)
        .focusable(enabled)
        .disabled(!enabled)
        .on_press(|s: &mut State| {
            if s.meeting.phase.can_stop() {
                s.meeting_stop();
            } else if !s.meeting.phase.capturing() {
                s.meeting_toggle_playback();
            }
        })
        .child(
            el().key("recorder-transport-symbol")
                .size(18.0, 18.0)
                .center()
                .child(
                    icon(glyph, 15.0)
                        .key(format!("recorder-symbol-{name}"))
                        .color(foreground)
                        .transition(swap(reduced))
                        .a11y_hidden(),
                ),
        )
        .child(
            el().key("recorder-transport-caption")
                .min_w(0.0)
                .h(16.0)
                .child(
                    text(caption)
                        .key(format!("recorder-caption-{name}"))
                        .font(t.type_.caption_medium)
                        .color(foreground)
                        .transition(swap(reduced))
                        .a11y_hidden(),
                ),
        );
    action
}

fn source(source: &SourceHealth, name: &str, recording: bool, t: &ResolvedTheme) -> El {
    let unavailable = recording && !source.available;
    row()
        .min_w(0.0)
        .gap(5.0)
        .center_y()
        .role(if unavailable { "status" } else { "group" })
        .label(meeting_view::source_label(name, &source.label))
        .help(&source.label)
        .child(
            el().size(4.0, 4.0)
                .radius(2.0)
                .fill(if unavailable {
                    t.colors.danger
                } else if source.available {
                    t.colors.accent
                } else {
                    t.colors.muted
                })
                .a11y_hidden(),
        )
        .child(
            text(if unavailable {
                format!("{name} unavailable")
            } else {
                name.into()
            })
            .font(t.type_.caption)
            .color(if unavailable {
                t.colors.danger
            } else {
                t.colors.muted
            })
            .wrap(),
        )
}

fn skip(label: &str, seconds: f64, state: &State, t: &ResolvedTheme) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .disabled(!state.meeting.playback_available || state.meeting.duration <= 0.0)
        .on_press(move |s: &mut State| s.meeting_seek(s.meeting.playback_position + seconds))
        .build(&t.kit)
        .key(if seconds < 0.0 {
            "recorder-skip-back"
        } else {
            "recorder-skip-forward"
        })
        .label(format!(
            "Skip {} 15 seconds",
            if seconds < 0.0 { "back" } else { "forward" }
        ))
}
