/// A per-instance animation clock. Copy this value into [`super::LogoProps`].
/// Use these methods with `Tx::clock()` to preserve position when controls change.
#[derive(Clone, Copy, Debug)]
pub struct LogoPlayback {
    anchor_clock: f64,
    anchor_time: f64,
    playing: bool,
    speed: f64,
}
impl Default for LogoPlayback {
    fn default() -> Self {
        Self {
            anchor_clock: 0.0,
            anchor_time: 0.0,
            playing: true,
            speed: 1.0,
        }
    }
}
impl LogoPlayback {
    /// A controlled, paused pose in seconds. Resume with `toggle(clock)`.
    pub fn paused(time: f64) -> Self {
        let mut playback = Self::default();
        playback.seek(0.0, time);
        playback
    }
    pub fn is_playing(&self) -> bool {
        self.playing
    }
    pub fn speed(&self) -> f64 {
        self.speed
    }
    pub fn time(&self, clock: f64) -> f64 {
        let elapsed = if clock.is_finite() {
            (clock - self.anchor_clock).max(0.0)
        } else {
            0.0
        };
        self.anchor_time
            + if self.playing {
                elapsed * self.speed
            } else {
                0.0
            }
    }
    pub fn toggle(&mut self, clock: f64) {
        self.anchor_time = self.time(clock);
        self.anchor_clock = clock;
        self.playing = !self.playing;
    }
    pub fn replay(&mut self, clock: f64) {
        self.anchor_time = 0.0;
        self.anchor_clock = clock;
        self.playing = true;
    }
    /// Change speed without jumping. Valid speeds are clamped to 0.05–8×.
    pub fn set_speed(&mut self, clock: f64, speed: f64) {
        self.anchor_time = self.time(clock);
        self.anchor_clock = clock;
        self.speed = if speed.is_finite() {
            speed.clamp(0.05, 8.0)
        } else {
            1.0
        };
    }
    /// Seek and pause, allowing the parent to control the exact pose.
    pub fn seek(&mut self, clock: f64, time: f64) {
        self.anchor_time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        self.anchor_clock = clock;
        self.playing = false;
    }
}
