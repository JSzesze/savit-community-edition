//! Audio activity only: capture and playback share this inert level display.
use crate::{
    State,
    recorder_motion::{COLUMNS, ROWS, RecorderMotion},
    theme::ResolvedTheme,
};
use rune::{El, Spring, el};

pub(super) fn build(state: &State, t: &ResolvedTheme, reduced: bool) -> El {
    let m = &state.meeting;
    let motion = &m.recorder_motion;
    let playback = !m.phase.capturing();
    let level = if playback {
        if m.playing { m.playback_level } else { 0.0 }
    } else {
        [&m.microphone, &m.system_audio]
            .into_iter()
            .filter(|source| source.available)
            .map(|source| source.level)
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max)
    };
    motion.mounted.set(true);
    motion.reduced.set(reduced);
    let signal = t.colors.accent.mix(t.colors.text, 0.25);
    motion.prime(level);
    let width = rune::memo::layout_size("recording-card-scope").map_or(320.0, |[w, _]| w);
    let mut field = el()
        .key("recorder-dot-field")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden();
    let mut halo = el()
        .key("recorder-dot-halo")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden();
    for (index, live) in motion.dots.iter().enumerate() {
        let x = (index / ROWS) as f32 / (COLUMNS - 1) as f32 * (width - 2.2).max(0.0);
        let y = (index % ROWS) as f32 * 5.5 + 5.0;
        let dot = || el().absolute(x, y).size(2.2, 2.2).radius(1.1).a11y_hidden();
        field = field.child(if reduced {
            dot()
                .key(format!("recorder-dot-{index}"))
                .fill(signal)
                .opacity(RecorderMotion::still(index, level))
        } else {
            dot()
                .key(format!("recorder-dot-{index}"))
                .fill(signal)
                .live_opacity(live.smooth(Spring::new(0.08, 0.0)))
        });
        if !reduced {
            halo = halo.child(
                dot()
                    .fill(signal)
                    .live_opacity(live.smooth(Spring::new(0.18, 0.0))),
            );
        }
    }
    el().key("recording-card-scope")
        .w(0.0)
        .grow(1.0)
        .max_w(360.0)
        .min_w(0.0)
        .h(56.0)
        .clip_fade_linear(18.0, 6.0, 18.0, 6.0)
        .inert()
        .a11y_hidden()
        .on_drawn_layout_tx(|s: &mut State, rect, tx| {
            s.meeting.recorder_motion.rect(rect);
            tx.live_only();
            tx.wake_after(std::time::Duration::from_millis(16));
        })
        .children((!reduced).then(|| halo.blur(3.5).opacity(if t.kit.dark { 0.65 } else { 0.3 })))
        .child(field)
}
