//! Prop-driven Savit logo with the approved concurrent dither sweep.
//!
//! ```no_run
//! use rune::{App, AppSpec, Cx, El};
//! use savit_desktop::savit_logo::{LogoCompositor, LogoProps, SavitLogo};
//!
//! #[derive(Default)]
//! struct State { logo: LogoProps }
//! fn view(s: &State, _: &mut Cx<State>) -> El {
//!     SavitLogo::new(0, s.logo).build()
//! }
//! App::new(AppSpec::new("Logo", (320.0, 320.0), State::default, view))
//!     .compositor(LogoCompositor::new(|s: &State, id| (id == 0).then_some(s.logo)))
//!     .run();
//! ```
//!
//! Use stable, unique ids for simultaneously visible instances. The resolver
//! supplies the same props used by the view, without coupling the renderer to
//! an application's state type. Existing compositors can use [`logo_layers`].
mod animation;
mod compositor;
mod playback;

pub use compositor::LogoCompositor;
pub use playback::LogoPlayback;
use rune::{El, effect, el};
pub use rune_fx::DitherPattern;
use rune_fx::FxLayer;

pub type LogoId = u16;
pub(crate) const MARK_BASE: u32 = 0x534c_0000;
pub const LOOP_SECONDS: f32 = 7.2;

/// Identify a logo effect when integrating [`logo_layers`] with an existing
/// application compositor. Other effect families never resolve to a logo slot.
pub fn logo_id(effect_mark: u32) -> Option<LogoId> {
    (effect_mark & 0xffff_0000 == MARK_BASE).then_some(effect_mark as LogoId)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogoMode {
    /// Fill, hold, and unfill every row from left to right.
    #[default]
    Sweep,
    /// Keep the S solid while the surrounding rows fill and unfill.
    KeepS,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Palette {
    #[default]
    Paper,
    Dark,
    Original,
}

impl Palette {
    pub fn background(self) -> u32 {
        match self {
            Self::Paper => 0xf4f1eb,
            Self::Dark => 0x171817,
            Self::Original => 0xcac7b8,
        }
    }
    pub fn ink(self) -> u32 {
        match self {
            Self::Dark => 0xd5d2c7,
            _ => 0x1a1a1a,
        }
    }
}

/// Opaque sRGB colors encoded as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogoColors {
    pub background: u32,
    pub noise: u32,
    pub signal: u32,
}
impl LogoColors {
    pub fn for_palette(palette: Palette) -> Self {
        Self {
            background: palette.background(),
            noise: palette.ink(),
            signal: 0xf4332c,
        }
    }
}
impl Default for LogoColors {
    fn default() -> Self {
        Self::for_palette(Palette::Original)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogoDither {
    pub pattern: DitherPattern,
    /// Pixel size relative to the approved 1× grain; clamped to 0.25–4.
    pub pixel_scale: f32,
    /// Width of the dithered edge in grid modules; clamped to 0.5–6.
    pub band_units: f32,
}
impl Default for LogoDither {
    fn default() -> Self {
        Self {
            pattern: DitherPattern::Bayer4,
            pixel_scale: 1.0,
            band_units: 3.0,
        }
    }
}

/// Seconds for each stage. `pause` appears before fill and after unfill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogoTiming {
    pub pause: f32,
    pub fill: f32,
    pub hold: f32,
    pub unfill: f32,
}
impl Default for LogoTiming {
    fn default() -> Self {
        Self {
            pause: 0.25,
            fill: 2.55,
            hold: 1.6,
            unfill: 2.55,
        }
    }
}
impl LogoTiming {
    pub fn duration(self) -> f32 {
        let t = self.normalized();
        t.pause * 2.0 + t.fill + t.hold + t.unfill
    }
    fn normalized(self) -> Self {
        let valid = |v: f32, default: f32, min: f32| {
            if v.is_finite() {
                v.clamp(min, 300.0)
            } else {
                default
            }
        };
        Self {
            pause: valid(self.pause, 0.25, 0.0),
            fill: valid(self.fill, 2.55, 0.01),
            hold: valid(self.hold, 1.6, 0.0),
            unfill: valid(self.unfill, 2.55, 0.01),
        }
    }
}

/// Complete per-instance component props. Sweep remains the default.
#[derive(Clone, Copy, Debug)]
pub struct LogoProps {
    pub size: f32,
    pub colors: LogoColors,
    pub mode: LogoMode,
    pub dither: LogoDither,
    pub timing: LogoTiming,
    pub playback: LogoPlayback,
    /// A still, completely resolved logo. System Reduce Motion also applies.
    pub reduced_motion: bool,
    /// Hidden instances reserve their size but create no shader slot or clock work.
    pub visible: bool,
}
impl Default for LogoProps {
    fn default() -> Self {
        Self {
            size: 96.0,
            colors: LogoColors::default(),
            mode: LogoMode::Sweep,
            dither: LogoDither::default(),
            timing: LogoTiming::default(),
            playback: LogoPlayback::default(),
            reduced_motion: false,
            visible: true,
        }
    }
}

/// Build a logo element. Mount [`LogoCompositor`] once on the Rune app.
pub struct SavitLogo {
    id: LogoId,
    props: LogoProps,
}
impl SavitLogo {
    pub fn new(id: LogoId, props: LogoProps) -> Self {
        Self { id, props }
    }
    pub fn build(self) -> El {
        let size = if self.props.size.is_finite() {
            self.props.size.max(0.0)
        } else {
            96.0
        };
        let root = el().key(format!("savit-logo-{}", self.id)).size(size, size);
        if !self.props.visible || size == 0.0 {
            return root.a11y_hidden();
        }
        let bg = self.props.colors.background & 0xffffff;
        root.fill(rune::color::hex(&format!("#{bg:06x}")).unwrap())
            .role("img")
            .label("Savit — the bits worth saving")
            .inert()
            .child(
                effect(MARK_BASE | u32::from(self.id))
                    .key("savit-mark")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .inert()
                    .a11y_hidden(),
            )
    }
}

/// Shader layers for hosts that already own a compositor. `clock` uses Rune's
/// logical seconds. Pass the runtime's reduced-motion setting as the last argument.
pub fn logo_layers(
    rect: [f32; 4],
    props: LogoProps,
    clock: f64,
    system_reduced: bool,
) -> Vec<FxLayer> {
    if !props.visible || rect[2] <= 0.0 || rect[3] <= 0.0 {
        return Vec::new();
    }
    let mut dither = props.dither;
    if !dither.pixel_scale.is_finite() {
        dither.pixel_scale = 1.0;
    }
    if !dither.band_units.is_finite() {
        dither.band_units = 3.0;
    }
    animation::layers(
        rect,
        props
            .playback
            .time(clock)
            .rem_euclid(f64::from(props.timing.duration())) as f32,
        props.colors,
        props.mode,
        system_reduced || props.reduced_motion,
        dither,
        props.timing,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune_fx::{FillStyle, Fx};

    fn fill(layer: &FxLayer) -> rune_fx::DitherParams {
        let Fx::Fill(p) = layer.fx else {
            panic!("logo fill")
        };
        let FillStyle::Dither(p) = p.style else {
            panic!("dither fill")
        };
        p
    }

    #[test]
    fn sweep_is_default_and_keep_s_is_explicit() {
        let props = LogoProps::default();
        assert_eq!(props.mode, LogoMode::Sweep);
        let sweep = logo_layers([0.0, 0.0, 128.0, 128.0], props, 0.0, false);
        let keep = logo_layers(
            [0.0, 0.0, 128.0, 128.0],
            LogoProps {
                mode: LogoMode::KeepS,
                ..props
            },
            0.0,
            false,
        );
        for ((s, k), bar) in sweep.iter().zip(&keep).zip(animation::BARS) {
            assert!((0.5 + fill(s).bias * 0.5) <= 0.0);
            if bar.signal {
                assert!((0.5 + fill(k).bias * 0.5) >= 1.0);
            } else {
                assert!((0.5 + fill(k).bias * 0.5) <= 0.0);
            }
        }
    }

    #[test]
    fn custom_timing_and_controlled_playback_resolve_and_clear() {
        let timing = LogoTiming {
            pause: 0.1,
            fill: 0.4,
            hold: 0.8,
            unfill: 0.6,
        };
        let props = LogoProps {
            timing,
            ..LogoProps::default()
        };
        let hold = logo_layers([0.0, 0.0, 128.0, 128.0], props, 0.9, false);
        assert!(hold.iter().all(|l| 0.5 + fill(l).bias * 0.5 >= 1.0));
        let clear = logo_layers(
            [0.0, 0.0, 128.0, 128.0],
            props,
            f64::from(timing.duration()) - 0.05,
            false,
        );
        assert!(clear.iter().all(|l| 0.5 + fill(l).bias * 0.5 <= 0.0));
        let paused = LogoProps {
            playback: LogoPlayback::paused(0.9),
            ..props
        };
        let still = logo_layers([0.0, 0.0, 128.0, 128.0], paused, 100.0, false);
        for (a, b) in hold.iter().zip(&still) {
            assert_eq!(fill(a), fill(b));
        }
    }

    #[test]
    fn independently_configured_instances_do_not_share_props() {
        let a = LogoProps {
            playback: LogoPlayback::paused(1.5),
            ..LogoProps::default()
        };
        let b = LogoProps {
            mode: LogoMode::KeepS,
            colors: LogoColors {
                background: 0x171817,
                noise: 0xd5d2c7,
                signal: 0x2563eb,
            },
            dither: LogoDither {
                pattern: DitherPattern::BlueNoise,
                pixel_scale: 2.0,
                band_units: 5.0,
            },
            ..a
        };
        let rect = [0.0, 0.0, 256.0, 256.0];
        let first = logo_layers(rect, a, 5.0, false);
        let second = logo_layers(rect, b, 5.0, false);
        assert_ne!(fill(&first[0]), fill(&second[0]));
        assert_eq!(fill(&second[0]).pattern, DitherPattern::BlueNoise);
        assert_eq!(fill(&second[0]).pixel, fill(&first[0]).pixel * 2.0);
        let again = logo_layers(rect, a, 10.0, false);
        for (a, b) in first.iter().zip(&again) {
            assert_eq!(fill(a), fill(b));
        }
    }

    #[test]
    fn visibility_and_system_reduce_motion_override_animation_props() {
        let props = LogoProps::default();
        assert!(
            logo_layers(
                [0.0, 0.0, 100.0, 100.0],
                LogoProps {
                    visible: false,
                    ..props
                },
                0.0,
                false
            )
            .is_empty()
        );
        let still = logo_layers([0.0, 0.0, 100.0, 100.0], props, 0.0, true);
        assert!(
            still
                .iter()
                .all(|l| 0.5 + fill(l).bias * 0.5 >= 1.0 && !l.is_animating())
        );
        assert!(
            LogoTiming {
                fill: f32::NAN,
                unfill: -1.0,
                ..LogoTiming::default()
            }
            .duration()
            .is_finite()
        );
    }
}
