//! Playback time belongs to its own rail, separate from live audio activity.
use crate::{State, theme::ResolvedTheme};
use rune::{Cursor, El, Phase, el};

pub(super) fn build(state: &State, t: &ResolvedTheme) -> El {
    let m = &state.meeting;
    let motion = &m.recorder_motion;
    let enabled = m.playback_available && m.duration.is_finite() && m.duration > 0.0;
    let signal = t.colors.accent.mix(t.colors.text, 0.25);
    el().key("meeting-playback-position")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .mx(12.0)
        .radius(6.0)
        .role("slider")
        .label("Recording playback position")
        .help("Drag to seek · arrow keys skip 5 seconds")
        .range_value(m.playback_position, 0.0, m.duration.max(0.0))
        .range_step(5.0)
        .cursor(Cursor::Pointer)
        .focus_ring(2.0, 3.0, t.colors.focus)
        .on_drawn_layout_tx(|s: &mut State, rect, tx| {
            s.meeting.recorder_motion.timeline(rect);
            tx.live_only();
        })
        .on_drag(|s: &mut State, drag, _| {
            if drag.phase == Phase::Down {
                s.meeting
                    .recorder_motion
                    .seek_start
                    .set(Some(s.meeting.playback_position));
            }
            if drag.cancelled() {
                if let Some(start) = s.meeting.recorder_motion.seek_start.take() {
                    s.meeting_seek(start);
                }
            } else if s.meeting.duration > 0.0
                && matches!(drag.phase, Phase::Down | Phase::Move | Phase::Up)
            {
                s.meeting_seek(
                    (drag.x / drag.w.max(1.0)).clamp(0.0, 1.0) as f64 * s.meeting.duration,
                );
                if drag.phase == Phase::Up {
                    s.meeting.recorder_motion.seek_start.set(None);
                }
            }
        })
        .on_step(|s: &mut State, steps, _| {
            s.meeting_seek(s.meeting.playback_position + steps as f64 * 5.0)
        })
        .on_step_limit(|s: &mut State, end, _| {
            s.meeting_seek(if end { s.meeting.duration } else { 0.0 })
        })
        .focusable(enabled)
        .disabled(!enabled)
        .child(
            el().key("recorder-seek-track")
                .absolute(0.0, 13.0)
                .w_full()
                .h(2.0)
                .radius(1.0)
                .fill(t.colors.muted.alpha(0.22))
                .inert()
                .a11y_hidden(),
        )
        .child(
            el().key("recorder-seek-progress")
                .absolute(0.0, 13.0)
                .size(0.0, 2.0)
                .radius(1.0)
                .fill(signal)
                .live_rect(&motion.progress)
                .inert()
                .a11y_hidden(),
        )
        .child(
            el().key("recorder-playhead")
                .absolute(-4.0, 10.0)
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(signal)
                .live_rect(&motion.playhead)
                .inert()
                .a11y_hidden(),
        )
}
