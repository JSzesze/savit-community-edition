//! Canned playground transport. This advances a supplied timeline; it plays no audio.

const RATES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];

#[derive(Debug)]
pub(super) struct Playback {
    position_ms: u64,
    exact_position_ms: f64,
    anchor_position_ms: f64,
    anchor_time: f64,
    last_time: Option<f64>,
    playing: bool,
    rate_index: usize,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            position_ms: 0,
            exact_position_ms: 0.0,
            anchor_position_ms: 0.0,
            anchor_time: 0.0,
            last_time: None,
            playing: false,
            rate_index: 0,
        }
    }
}

impl Playback {
    pub(super) fn position_ms(&self) -> u64 {
        self.position_ms
    }

    pub(super) fn playing(&self) -> bool {
        self.playing
    }

    pub(super) fn rate(&self) -> f64 {
        RATES[self.rate_index]
    }

    pub(super) fn toggle(&mut self, now: f64, duration_ms: u64) {
        self.tick(now, duration_ms);
        if self.playing {
            self.playing = false;
        } else if duration_ms > 0 {
            if self.position_ms >= duration_ms {
                self.set_position(0, duration_ms);
            }
            self.playing = true;
        }
        self.reanchor(self.clock(now));
    }

    pub(super) fn play_from(&mut self, position_ms: u64, now: f64, duration_ms: u64) {
        self.tick(now, duration_ms);
        self.set_position(position_ms, duration_ms);
        // Starting playback at the end replays from the beginning.
        if duration_ms > 0 && self.position_ms >= duration_ms {
            self.set_position(0, duration_ms);
        }
        self.playing = duration_ms > 0;
        self.reanchor(self.clock(now));
    }

    pub(super) fn seek(&mut self, position_ms: u64, now: f64, duration_ms: u64) {
        self.tick(now, duration_ms);
        self.set_position(position_ms, duration_ms);
        if self.position_ms >= duration_ms {
            self.playing = false;
        }
        self.reanchor(self.clock(now));
    }

    pub(super) fn pause(&mut self, now: f64, duration_ms: u64) {
        self.tick(now, duration_ms);
        self.playing = false;
        self.reanchor(self.clock(now));
    }

    pub(super) fn cycle_rate(&mut self, now: f64, duration_ms: u64) {
        self.tick(now, duration_ms);
        self.rate_index = (self.rate_index + 1) % RATES.len();
        self.reanchor(self.clock(now));
    }

    /// Update from the logical clock. Fractional milliseconds remain in the anchor,
    /// so the number and frequency of ticks cannot accumulate rounding losses.
    pub(super) fn tick(&mut self, now: f64, duration_ms: u64) -> bool {
        let before = (self.position_ms, self.playing);
        let now = self.clock(now);
        if self.playing {
            if self.last_time.is_some_and(|previous| now < previous) {
                // A reset clock starts a new anchor without rewinding the transport.
                self.reanchor(now);
            } else {
                self.exact_position_ms = self.anchor_position_ms
                    + (now - self.anchor_time).max(0.0) * 1_000.0 * self.rate();
            }
        }
        self.exact_position_ms = self.exact_position_ms.min(duration_ms as f64);
        self.position_ms = (self.exact_position_ms as u64).min(duration_ms);
        if duration_ms == 0 || self.exact_position_ms >= duration_ms as f64 {
            self.playing = false;
            self.set_position(duration_ms, duration_ms);
            self.reanchor(now);
        }
        self.last_time = Some(now);
        before != (self.position_ms, self.playing)
    }

    fn clock(&self, now: f64) -> f64 {
        if now.is_finite() {
            now
        } else {
            self.last_time.unwrap_or(0.0)
        }
    }

    fn set_position(&mut self, position_ms: u64, duration_ms: u64) {
        self.position_ms = position_ms.min(duration_ms);
        self.exact_position_ms = self.position_ms as f64;
    }

    fn reanchor(&mut self, now: f64) {
        self.anchor_position_ms = self.exact_position_ms;
        self.anchor_time = now;
        self.last_time = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_pause_and_resume_exclude_time_spent_paused() {
        let mut p = Playback::default();
        assert_eq!((p.position_ms(), p.playing(), p.rate()), (0, false, 1.0));
        assert!(!p.tick(10.0, 20_000));
        p.toggle(10.0, 20_000);
        assert!(p.playing());
        assert!(p.tick(11.25, 20_000));
        assert_eq!(p.position_ms(), 1_250);
        p.pause(12.0, 20_000);
        assert_eq!((p.position_ms(), p.playing()), (2_000, false));
        assert!(!p.tick(100.0, 20_000));
        p.toggle(100.0, 20_000);
        p.tick(100.5, 20_000);
        assert_eq!(p.position_ms(), 2_500);
        p.toggle(101.0, 20_000);
        assert_eq!((p.position_ms(), p.playing()), (3_000, false));
    }

    #[test]
    fn seeking_keeps_the_transport_mode_and_clamps_the_end() {
        let mut p = Playback::default();
        p.seek(2_000, 0.0, 10_000);
        assert_eq!((p.position_ms(), p.playing()), (2_000, false));
        p.toggle(1.0, 10_000);
        p.seek(6_000, 2.0, 10_000);
        assert!(p.playing());
        p.tick(2.5, 10_000);
        assert_eq!(p.position_ms(), 6_500);
        p.seek(u64::MAX, 3.0, 10_000);
        assert_eq!((p.position_ms(), p.playing()), (10_000, false));
    }

    #[test]
    fn end_stops_once_and_play_restarts_from_zero() {
        let mut p = Playback::default();
        p.play_from(9_500, 4.0, 10_000);
        assert!(p.tick(8.0, 10_000));
        assert_eq!((p.position_ms(), p.playing()), (10_000, false));
        assert!(!p.tick(50.0, 10_000));
        p.toggle(50.0, 10_000);
        assert_eq!((p.position_ms(), p.playing()), (0, true));
        p.tick(50.25, 10_000);
        assert_eq!(p.position_ms(), 250);
        p.play_from(u64::MAX, 51.0, 10_000);
        assert_eq!((p.position_ms(), p.playing()), (0, true));
    }

    #[test]
    fn rate_changes_account_for_elapsed_time_at_the_previous_rate() {
        let mut p = Playback::default();
        p.toggle(0.0, 100_000);
        for (now, expected_position, expected_rate) in [
            (1.0, 1_000, 1.25),
            (2.0, 2_250, 1.5),
            (3.0, 3_750, 2.0),
            (4.0, 5_750, 1.0),
        ] {
            p.cycle_rate(now, 100_000);
            assert_eq!(p.position_ms(), expected_position);
            assert_eq!(p.rate(), expected_rate);
            assert!(p.playing());
        }
        p.pause(5.0, 100_000);
        p.cycle_rate(50.0, 100_000);
        assert_eq!(
            (p.position_ms(), p.rate(), p.playing()),
            (6_750, 1.25, false)
        );
    }

    #[test]
    fn backward_and_invalid_clocks_do_not_rewind_or_jump() {
        let mut p = Playback::default();
        p.toggle(10.0, 20_000);
        p.tick(11.0, 20_000);
        assert!(!p.tick(2.0, 20_000));
        assert_eq!(p.position_ms(), 1_000);
        p.tick(2.25, 20_000);
        assert_eq!(p.position_ms(), 1_250);
        for now in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!p.tick(now, 20_000));
        }
        p.tick(2.5, 20_000);
        assert_eq!(p.position_ms(), 1_500);
    }

    #[test]
    fn tick_frequency_and_fractional_pause_boundaries_do_not_lose_time() {
        let mut dense = Playback::default();
        let mut sparse = Playback::default();
        dense.toggle(0.0, 100_000);
        sparse.toggle(0.0, 100_000);
        dense.cycle_rate(0.0, 100_000);
        sparse.cycle_rate(0.0, 100_000);
        for frame in 1..=10_000 {
            dense.tick(frame as f64 / 144.0, 100_000);
        }
        sparse.tick(10_000.0 / 144.0, 100_000);
        assert_eq!(dense.position_ms(), sparse.position_ms());

        let mut p = Playback::default();
        p.toggle(0.0, 1_000);
        p.pause(0.0006, 1_000);
        assert_eq!(p.position_ms(), 0);
        p.toggle(10.0, 1_000);
        p.tick(10.0006, 1_000);
        assert_eq!(p.position_ms(), 1);
    }

    #[test]
    fn empty_or_shortened_timelines_cannot_leave_playback_running() {
        let mut p = Playback::default();
        p.toggle(0.0, 0);
        p.play_from(100, 1.0, 0);
        p.seek(1_000, 2.0, 0);
        assert_eq!((p.position_ms(), p.playing()), (0, false));
        p.play_from(8_000, 3.0, 10_000);
        assert!(p.tick(3.0, 5_000));
        assert_eq!((p.position_ms(), p.playing()), (5_000, false));
    }
}
