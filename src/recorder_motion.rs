//! A level-driven dot field, inspired by Hex's dot scope. This is an input
//! activity indicator, not a PCM waveform or spectrum. Live opacity bindings
//! keep its frame clock out of document layout and text shaping.
use rune::Live;
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
};

pub(crate) const COLUMNS: usize = 49;
pub(crate) const ROWS: usize = 9;
pub(crate) const DOTS: usize = COLUMNS * ROWS;
const HISTORY: usize = 25;
const STEP: f32 = 1.0 / 120.0;
const SAMPLE: f32 = 1.0 / 40.0;

pub(crate) struct RecorderMotion {
    pub dots: [Live<f32>; DOTS],
    pub playhead: Live<[f32; 4]>,
    pub progress: Live<[f32; 4]>,
    pub seek_start: Cell<Option<f64>>,
    pub mounted: Cell<bool>,
    pub reduced: Cell<bool>,
    viewport: Cell<[f32; 4]>,
    rect: Cell<[f32; 4]>,
    card: Cell<[f32; 4]>,
    timeline: Cell<[f32; 4]>,
    simulation: RefCell<Simulation>,
    primed: Cell<bool>,
    playback: RefCell<Playback>,
}

impl Default for RecorderMotion {
    fn default() -> Self {
        Self {
            dots: std::array::from_fn(|i| Live::new(brightness(i, 0.0, 0.0))),
            playhead: Live::new([-4.0, 10.0, 8.0, 8.0]),
            progress: Live::new([0.0, 13.0, 0.0, 2.0]),
            seek_start: Cell::new(None),
            mounted: Cell::new(false),
            reduced: Cell::new(false),
            viewport: Cell::new([0.0; 4]),
            rect: Cell::new([0.0; 4]),
            card: Cell::new([0.0; 4]),
            timeline: Cell::new([0.0; 4]),
            simulation: RefCell::new(Simulation::default()),
            primed: Cell::new(false),
            playback: RefCell::new(Playback::default()),
        }
    }
}

#[derive(Default)]
struct Playback {
    sample: Option<(f64, f64, bool)>,
    at: f64,
    fraction: f32,
}

#[derive(Default)]
struct Simulation {
    last: Option<f64>,
    remainder: f32,
    sample: f32,
    level: f32,
    phase: f32,
    history: [f32; HISTORY],
}

fn input(level: f32) -> f32 {
    if level.is_finite() {
        ((level.clamp(0.0, 1.0) - 0.012).max(0.0) * 2.4)
            .min(1.0)
            .sqrt()
    } else {
        0.0
    }
}

/// The newest amplitude is in the middle and recent activity travels outward.
/// Two independent traces light the same grid; the grid stays put throughout.
fn brightness(index: usize, level: f32, phase: f32) -> f32 {
    let x = (index / ROWS) as f32 / (COLUMNS - 1) as f32 * 2.0 - 1.0;
    let y = (index % ROWS) as f32 - (ROWS - 1) as f32 * 0.5;
    let taper = (1.0 - x.abs().powf(3.0)).max(0.0);
    let amplitude = level * 3.3 * (0.5 + 0.5 * taper);
    let a = amplitude * ((x * 1.55 - phase) * TAU).sin();
    let b = amplitude * 0.72 * ((x * 1.9 + phase * 0.83) * TAU + 1.2).sin();
    let trace = (-((y - a) / 0.65).powi(2))
        .exp()
        .max(0.7 * (-((y - b) / 0.65).powi(2)).exp());
    let alpha = 0.045 + trace * (0.16 + 0.78 * level) * (0.3 + 0.7 * taper);
    (alpha.clamp(0.0, 1.0) * 128.0).round() / 128.0
}

impl Simulation {
    fn step(&mut self, raw: f32) {
        let time = if raw > self.level { 0.04 } else { 0.16 };
        self.level += (raw - self.level) * (1.0 - (-STEP / time).exp());
        if self.level < 0.001 && raw == 0.0 {
            self.level = 0.0;
        }
        self.sample += STEP;
        if self.sample + 1e-6 >= SAMPLE {
            self.sample -= SAMPLE;
            self.history.rotate_right(1);
            self.history[0] = self.level;
        }
        if self.history.iter().any(|v| *v > 0.001) {
            self.phase = (self.phase + STEP * (0.18 + 0.3 * self.level)) % 1.0;
        }
    }

    fn light(&self, index: usize) -> f32 {
        let column = index / ROWS;
        let distance = column.abs_diff(COLUMNS / 2);
        brightness(index, self.history[distance], self.phase)
    }
}

impl RecorderMotion {
    pub fn prime(&self, level: f32) {
        if !self.primed.replace(true) {
            let mut simulation = self.simulation.borrow_mut();
            simulation.level = input(level);
            simulation.history.fill(input(level));
            self.publish(&simulation);
        }
    }

    pub fn viewport(&self, rect: [f32; 4]) {
        self.viewport.set(rect);
    }
    pub fn rect(&self, rect: [f32; 4]) {
        self.rect.set(rect);
    }
    pub fn card(&self, rect: [f32; 4]) {
        self.card.set(rect);
    }

    pub fn timeline(&self, rect: [f32; 4]) {
        self.timeline.set(rect);
        self.paint_progress();
    }

    /// Interpolate only between provider receipts, bounded to one receipt's
    /// useful lifetime. A stalled helper must not invent ongoing playback.
    pub fn playback(&self, now: f64, position: f64, duration: f64, playing: bool) {
        let mut playback = self.playback.borrow_mut();
        let sample = (position, duration, playing);
        if playback.sample != Some(sample) {
            playback.sample = Some(sample);
            playback.at = now;
        }
        let extra = if playing {
            (now - playback.at).clamp(0.0, 0.25)
        } else {
            0.0
        };
        playback.fraction = fraction(position + extra, duration);
        drop(playback);
        self.paint_progress();
    }

    pub fn seek(&self, position: f64, duration: f64) {
        let mut playback = self.playback.borrow_mut();
        playback.fraction = fraction(position, duration);
        playback.sample = None;
        drop(playback);
        self.paint_progress();
    }

    fn paint_progress(&self) {
        let fraction = self.playback.borrow().fraction;
        let width = self.timeline.get()[2].max(0.0);
        self.playhead.set([width * fraction - 4.0, 10.0, 8.0, 8.0]);
        self.progress.set([0.0, 13.0, width * fraction, 2.0]);
    }

    pub fn visible(&self) -> bool {
        let card = self.card.get();
        let a = if card[2] > 0.0 { card } else { self.rect.get() };
        let b = self.viewport.get();
        a[2] > 0.0
            && a[3] > 0.0
            && b[2] > 0.0
            && b[3] > 0.0
            && a[0] < b[0] + b[2]
            && a[0] + a[2] > b[0]
            && a[1] < b[1] + b[3]
            && a[1] + a[3] > b[1]
    }

    /// Returns whether the visible indicator needs another frame. It sleeps
    /// once silence has drained, while hidden, or under Reduce Motion. Capture
    /// and playback both cool to silence when their transport stops.
    pub fn advance(&self, now: f64, level: f32, running: bool) -> bool {
        let mut simulation = self.simulation.borrow_mut();
        if !self.mounted.get() || !self.visible() {
            simulation.last = None;
            return false;
        }
        if self.reduced.get() {
            simulation.last = None;
            return false;
        }
        let dt = simulation
            .last
            .replace(now)
            .map_or(0.0, |last| (now - last).clamp(0.0, 0.1) as f32);
        simulation.remainder += dt;
        let raw = if running { input(level) } else { 0.0 };
        while simulation.remainder + 1e-6 >= STEP {
            simulation.step(raw);
            simulation.remainder -= STEP;
        }
        self.publish(&simulation);
        raw > 0.0
            || simulation.level > 0.0
            || simulation.history.iter().any(|v| *v > 0.0)
            || (running
                && self
                    .playback
                    .borrow()
                    .sample
                    .is_some_and(|(_, _, playing)| playing))
    }

    fn publish(&self, simulation: &Simulation) {
        for (index, dot) in self.dots.iter().enumerate() {
            dot.set(simulation.light(index));
        }
    }

    pub fn still(index: usize, level: f32) -> f32 {
        brightness(index, input(level), 0.0)
    }
}

fn fraction(position: f64, duration: f64) -> f32 {
    if position.is_finite() && duration.is_finite() && duration > 0.0 {
        (position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible() -> RecorderMotion {
        let motion = RecorderMotion::default();
        motion.mounted.set(true);
        motion.viewport([0.0, 0.0, 640.0, 600.0]);
        motion.rect([200.0, 100.0, 300.0, 60.0]);
        motion
    }

    fn run(motion: &RecorderMotion, start: f64, end: f64, fps: usize, level: f32) {
        for frame in 0..=((end - start) * fps as f64).round() as usize {
            motion.advance(start + frame as f64 / fps as f64, level, true);
        }
    }

    #[test]
    fn silence_rests_and_voice_releases_without_invented_activity() {
        let motion = visible();
        assert!(!motion.advance(0.0, 0.0, true));
        let resting: Vec<_> = motion.dots.iter().map(Live::get).collect();
        run(&motion, 0.0, 0.2, 120, 0.5);
        assert!(motion.simulation.borrow().level > 0.9);
        assert_ne!(
            resting,
            motion.dots.iter().map(Live::get).collect::<Vec<_>>()
        );
        run(&motion, 0.2, 0.3, 120, 0.0);
        assert!(
            motion.simulation.borrow().level > 0.2,
            "release must soften the end of a syllable"
        );
        run(&motion, 0.3, 3.0, 120, 0.0);
        assert!(!motion.advance(3.1, 0.0, true));
        assert_eq!(
            resting,
            motion.dots.iter().map(Live::get).collect::<Vec<_>>()
        );
    }

    #[test]
    fn frame_rate_changes_do_not_change_the_voice_envelope() {
        let a = visible();
        let b = visible();
        run(&a, 0.0, 1.0, 30, 0.4);
        run(&b, 0.0, 1.0, 120, 0.4);
        for (a, b) in a.dots.iter().zip(&b.dots) {
            assert!((a.get() - b.get()).abs() < 0.02);
        }
    }

    #[test]
    fn hidden_and_reduced_indicators_rest_and_stopping_cools_to_silence() {
        let motion = visible();
        run(&motion, 0.0, 0.2, 60, 0.5);
        let dots: Vec<_> = motion.dots.iter().map(Live::get).collect();
        motion.reduced.set(true);
        assert!(!motion.advance(1.0, 0.8, true));
        motion.reduced.set(false);
        motion.rect([200.0, -100.0, 300.0, 60.0]);
        assert!(!motion.advance(2.0, 0.8, true));
        motion.rect([200.0, 100.0, 300.0, 60.0]);
        assert!(motion.advance(3.0, 0.8, false));
        assert_eq!(dots, motion.dots.iter().map(Live::get).collect::<Vec<_>>());
        for frame in 0..360 {
            motion.advance(3.0 + frame as f64 / 120.0, 0.8, false);
        }
        assert!(!motion.advance(6.0, 0.8, false));
        assert_eq!(motion.simulation.borrow().level, 0.0);
        assert_eq!(input(f32::NAN), 0.0);
        assert_eq!(input(f32::INFINITY), 0.0);
    }

    #[test]
    fn playback_interpolates_receipts_seeks_directly_and_bounds_stalled_progress() {
        let motion = visible();
        // The timeline has its own measure, independent of the activity field.
        motion.timeline([100.0, 180.0, 200.0, 28.0]);
        let dots: Vec<_> = motion.dots.iter().map(Live::get).collect();
        motion.playback(0.0, 10.0, 100.0, true);
        let first = motion.playhead.get()[0];
        motion.playback(0.1, 10.0, 100.0, true);
        assert!(motion.playhead.get()[0] > first);
        motion.playback(10.0, 10.0, 100.0, true);
        let stalled = motion.playhead.get()[0];
        motion.playback(20.0, 10.0, 100.0, true);
        assert_eq!(motion.playhead.get()[0], stalled);
        motion.playback(20.0, 10.0, 100.0, false);
        assert_eq!(motion.playhead.get()[0], first);
        motion.seek(70.0, 100.0);
        assert!((motion.progress.get()[2] - 140.0).abs() < 0.01);
        assert_eq!(dots, motion.dots.iter().map(Live::get).collect::<Vec<_>>());
        motion.seek(f64::NAN, 100.0);
        assert_eq!(motion.progress.get()[2], 0.0);
    }
}
