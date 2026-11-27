//! The actual reusable Savit identity, played on Rune's isolated native stage.
use crate::theme::{Accent, Appearance, ResolvedTheme, ThemeSettings, ThemeVariant};
use rune::{Cx, Drag, El, Phase, Playground, Runtime, Story, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, Placement, SegmentedControl, Select, SelectAppearance,
};
use savit_desktop::savit_logo::{
    DitherPattern, LogoColors, LogoDither, LogoMode, LogoPlayback, LogoProps, Palette, SavitLogo,
};
use std::cell::Cell;

pub(crate) const INVENTORY: &[(&str, &[&str])] = &[(
    "Identity/Savit logo",
    &[
        "Sweep",
        "Keep S",
        "Paused",
        "Hidden",
        "Reduced motion",
        "Blue noise",
    ],
)];

struct Fixture {
    theme: ThemeSettings,
    logo: LogoProps,
    painted: Cell<LogoProps>,
    palette: Option<Palette>,
    menu: Option<&'static str>,
    position: f64,
}

impl Fixture {
    fn from_app(real: &crate::State) -> Self {
        // Start at a visible pose. Native Replay restores this selected variant;
        // playing and restarting are explicit controls, never an automatic timer.
        let logo = LogoProps {
            size: 192.0,
            dither: LogoDither::default(),
            playback: LogoPlayback::paused(3.6),
            ..LogoProps::default()
        };
        Self {
            theme: ThemeSettings {
                appearance: Appearance::System,
                ..real.appearance.settings
            },
            logo,
            painted: Cell::new(logo),
            palette: None,
            menu: None,
            position: 3.6,
        }
    }

    fn theme(&self, cx: &Cx<Self>) -> &'static ResolvedTheme {
        ResolvedTheme::get(self.theme, cx.system_dark())
    }

    fn seek(&mut self, clock: f64, position: f64) {
        self.position = position.clamp(0.0, f64::from(self.logo.timing.duration()));
        self.logo.playback.seek(clock, self.position);
    }

    fn pause_or_play(&mut self, clock: f64) {
        self.position = self
            .logo
            .playback
            .time(clock)
            .rem_euclid(f64::from(self.logo.timing.duration()));
        self.logo.playback.toggle(clock);
    }

    fn restart(&mut self, clock: f64) {
        self.position = 0.0;
        self.logo.playback.replay(clock);
    }
}

/// Only this current, isolated story can resolve its logo slot. The Cell records
/// the theme and Reduce Motion actually used by the most recent stage view.
pub(crate) fn props(rt: &Runtime<crate::State>, id: u16) -> Option<LogoProps> {
    (id == 0)
        .then(|| rt.playground_state::<Fixture>().map(|s| s.painted.get()))
        .flatten()
}

pub(crate) fn register(p: Playground<crate::State>) -> Playground<crate::State> {
    p.story(
        Story::from_real(INVENTORY[0].0, Fixture::from_app, view)
            .variant("Sweep", |_| {})
            .variant("Keep S", |s| s.logo.mode = LogoMode::KeepS)
            .variant("Paused", |s| s.seek(0.0, 1.8))
            .variant("Hidden", |s| s.logo.visible = false)
            .variant("Reduced motion", |s| s.logo.reduced_motion = true)
            .variant("Blue noise", |s| {
                s.logo.dither.pattern = DitherPattern::BlueNoise
            })
            .side(controls)
            .trigger('p', "Play / pause", |s, play| {
                play.clear();
                s.pause_or_play(play.now());
                play.instant();
            })
            .trigger('a', "Restart animation", |s, play| {
                play.clear();
                s.restart(play.now());
                play.instant();
            })
            .trigger('n', "Step 0.1 seconds", |s, play| {
                play.clear();
                let position = s
                    .logo
                    .playback
                    .time(play.now())
                    .rem_euclid(f64::from(s.logo.timing.duration()));
                s.seek(play.now(), position + 0.1);
                play.instant();
            }),
    )
}

fn rgb(color: rune::Color) -> u32 {
    let channel = |v| (rune::color::srgb_encode(v).clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
}

fn view(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let colors = s
        .palette
        .map(LogoColors::for_palette)
        .unwrap_or(LogoColors {
            background: rgb(t.colors.page),
            noise: rgb(t.colors.muted),
            signal: rgb(t.colors.accent),
        });
    let props = LogoProps {
        colors,
        reduced_motion: s.logo.reduced_motion || cx.is_reduced_motion(),
        ..s.logo
    };
    s.painted.set(props);
    col()
        .key("identity-logo-story")
        .w_full()
        .h_full()
        .min_w(0.0)
        .padding(24.0)
        .fill(t.colors.page)
        .center()
        .gap(20.0)
        .child(
            text("Savit logo")
                .font(t.type_.page_title)
                .color(t.colors.heading)
                .wrap(),
        )
        .child(SavitLogo::new(0, props).build())
        .child(
            text(if !props.visible {
                "Hidden · size is reserved, with no shader work"
            } else if props.reduced_motion {
                "Still · reduced motion"
            } else if props.playback.is_playing() {
                "Playing · native logo clock"
            } else {
                "Paused · play or seek to inspect the sweep"
            })
            .key("identity-logo-status")
            .font(t.type_.body)
            .color(t.colors.muted)
            .wrap(),
        )
}

fn label(name: &str, body: El, t: &ResolvedTheme) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(text(name).font(t.type_.label).color(t.colors.heading))
        .child(body)
}

fn picker(
    s: &Fixture,
    key: &'static str,
    name: &str,
    options: &[&str],
    current: &str,
    choose: fn(&mut Fixture, &str),
    t: &ResolvedTheme,
    layers: &mut Vec<El>,
) -> El {
    Select::new(key, options)
        .label(name)
        .appearance(SelectAppearance::Field)
        .width(216.0)
        .current(Some(current))
        .open(s.menu == Some(key))
        .placement(Placement::BottomStart)
        .on_toggle(move |s: &mut Fixture| {
            s.menu = if s.menu == Some(key) { None } else { Some(key) }
        })
        .on_close(|s: &mut Fixture| s.menu = None)
        .on_choose(move |s: &mut Fixture, value, tx| {
            choose(s, value);
            s.menu = None;
            tx.instant();
        })
        .build(&t.kit, layers)
}

fn controls(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let mut layers = Vec::new();
    let playback = row()
        .gap(8.0)
        .child(
            Button::new(if s.logo.playback.is_playing() {
                "Pause"
            } else {
                "Play"
            })
            .on_press_tx(|s: &mut Fixture, tx| {
                s.pause_or_play(tx.clock());
                tx.instant();
            })
            .build(&t.kit)
            .key("identity-logo-play"),
        )
        .child(
            Button::new("Restart")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(|s: &mut Fixture, tx| {
                    s.restart(tx.clock());
                    tx.instant();
                })
                .build(&t.kit)
                .key("identity-logo-restart"),
        )
        .child(
            Button::new("+0.1s")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(|s: &mut Fixture, tx| {
                    let position = s
                        .logo
                        .playback
                        .time(tx.clock())
                        .rem_euclid(f64::from(s.logo.timing.duration()));
                    s.seek(tx.clock(), position + 0.1);
                    tx.instant();
                })
                .build(&t.kit)
                .key("identity-logo-step"),
        );
    let speed = SegmentedControl::new(
        &["0.5×", "1×", "2×"],
        [0.5, 1.0, 2.0]
            .iter()
            .position(|v| *v == s.logo.playback.speed()),
    )
    .label("Logo playback speed")
    .width(None)
    .on_pick(|s: &mut Fixture, index, tx| {
        s.logo
            .playback
            .set_speed(tx.clock(), [0.5, 1.0, 2.0][index]);
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-speed");
    let mode = SegmentedControl::new(
        &["Sweep", "Keep S"],
        Some(usize::from(s.logo.mode == LogoMode::KeepS)),
    )
    .label("Logo mode")
    .width(None)
    .on_pick(|s: &mut Fixture, i, tx| {
        s.logo.mode = if i == 0 {
            LogoMode::Sweep
        } else {
            LogoMode::KeepS
        };
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-mode");
    let pattern = pattern_name(s.logo.dither.pattern);
    let patterns = picker(
        s,
        "identity-logo-pattern",
        "Dither pattern",
        &["Bayer 2", "Bayer 4", "Bayer 8", "Blue noise", "Random"],
        pattern,
        |s, name| {
            s.logo.dither.pattern = match name {
                "Bayer 2" => DitherPattern::Bayer2,
                "Bayer 8" => DitherPattern::Bayer8,
                "Blue noise" => DitherPattern::BlueNoise,
                "Random" => DitherPattern::White,
                _ => DitherPattern::Bayer4,
            }
        },
        t,
        &mut layers,
    );
    let grain = SegmentedControl::new(
        &["0.5×", "1×", "2×"],
        [0.5, 1.0, 2.0]
            .iter()
            .position(|v| *v == s.logo.dither.pixel_scale),
    )
    .label("Logo grain")
    .width(None)
    .on_pick(|s: &mut Fixture, i, tx| {
        s.logo.dither.pixel_scale = [0.5, 1.0, 2.0][i];
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-grain");
    let edge = SegmentedControl::new(
        &["Narrow", "Default", "Wide"],
        [1.0, 3.0, 5.0]
            .iter()
            .position(|v| *v == s.logo.dither.band_units),
    )
    .label("Logo dither edge")
    .width(None)
    .on_pick(|s: &mut Fixture, i, tx| {
        s.logo.dither.band_units = [1.0, 3.0, 5.0][i];
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-edge");
    let palette_name = match s.palette {
        None => "Savit theme",
        Some(Palette::Original) => "Original",
        Some(Palette::Paper) => "Paper",
        Some(Palette::Dark) => "Dark",
    };
    let colors = picker(
        s,
        "identity-logo-colors",
        "Logo colors",
        &["Savit theme", "Original", "Paper", "Dark"],
        palette_name,
        |s, name| {
            s.palette = match name {
                "Original" => Some(Palette::Original),
                "Paper" => Some(Palette::Paper),
                "Dark" => Some(Palette::Dark),
                _ => None,
            }
        },
        t,
        &mut layers,
    );
    let palettes = SegmentedControl::new(
        &["Savit", "Paper", "Slate"],
        ThemeVariant::ALL.iter().position(|v| *v == s.theme.variant),
    )
    .label("Fixture palette")
    .width(None)
    .on_pick(|s: &mut Fixture, index, tx| {
        s.theme.variant = ThemeVariant::ALL[index];
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-palette");
    let accents: Vec<_> = Accent::ALL.iter().map(|v| v.label()).collect();
    let accent = picker(
        s,
        "identity-logo-accent",
        "Fixture accent",
        &accents,
        s.theme.accent.label(),
        |s, label| {
            if let Some(accent) = Accent::ALL.iter().find(|v| v.label() == label) {
                s.theme.accent = *accent;
            }
        },
        t,
        &mut layers,
    );
    let sizes = SegmentedControl::new(
        &["96", "192", "288"],
        [96.0, 192.0, 288.0].iter().position(|v| *v == s.logo.size),
    )
    .label("Logo size in points")
    .width(None)
    .on_pick(|s: &mut Fixture, i, tx| {
        s.logo.size = [96.0, 192.0, 288.0][i];
        tx.instant();
    })
    .build(&t.kit)
    .key("identity-logo-size");
    let body = col().key("identity-logo-controls").w_full().min_w(0.0).gap(14.0)
        .child(label("Playback", playback, t))
        .child(label("Speed", speed, t))
        .child(label("Seek target · pauses playback", seek_slider(s, t), t))
        .child(label("Mode", mode, t))
        .child(label("Dither pattern", patterns, t))
        .child(label("Grain", grain, t))
        .child(label("Dither edge", edge, t))
        .child(label("Size · points", sizes, t))
        .child(label("Logo colors", colors, t))
        .child(label("Fixture palette", palettes, t))
        .children(s.palette.is_none().then(|| label("Accent", accent, t)))
        .child(Checkbox::new(s.logo.visible).label("Visible").on_toggle_tx(|s: &mut Fixture, tx| { s.logo.visible = !s.logo.visible; tx.instant(); }).build(&t.kit).key("identity-logo-visible"))
        .child(Checkbox::new(s.logo.reduced_motion).label("Still logo").on_toggle_tx(|s: &mut Fixture, tx| { s.logo.reduced_motion = !s.logo.reduced_motion; tx.instant(); }).build(&t.kit).key("identity-logo-still"))
        .child(text("Source").font(t.type_.label).color(t.colors.heading))
        .child(text("src/savit_logo · SavitLogo / LogoProps").font(t.type_.small).color(t.colors.muted).wrap())
        .child(text("The same prop-driven component used by the import mark. No fixture timer or separate shader.").font(t.type_.small).color(t.colors.muted).wrap())
        .child(text("Standalone controls: scripts/run-logo-fixture.sh").font(t.type_.small).color(t.colors.muted).wrap());
    el().key("identity-logo-side")
        .w_full()
        .child(body)
        .children(layers)
}

fn pattern_name(pattern: DitherPattern) -> &'static str {
    match pattern {
        DitherPattern::Bayer2 => "Bayer 2",
        DitherPattern::Bayer8 => "Bayer 8",
        DitherPattern::BlueNoise => "Blue noise",
        DitherPattern::White => "Random",
        _ => "Bayer 4",
    }
}

fn seek_slider(s: &Fixture, t: &ResolvedTheme) -> El {
    const WIDTH: f32 = 200.0;
    let duration = f64::from(s.logo.timing.duration());
    let progress = (s.position / duration).clamp(0.0, 1.0) as f32;
    col()
        .gap(4.0)
        .child(
            text(format!("{:.1} / {duration:.1} seconds", s.position))
                .font(t.type_.caption)
                .color(t.colors.muted),
        )
        .child(
            el().key("identity-logo-seek")
                .size(WIDTH, 24.0)
                .role("slider")
                .label("Seek logo animation; pauses playback")
                .focusable(true)
                .range_value(s.position, 0.0, duration)
                .range_step(0.1)
                .on_step(|s: &mut Fixture, steps, tx| {
                    let position = s
                        .logo
                        .playback
                        .time(tx.clock())
                        .rem_euclid(f64::from(s.logo.timing.duration()));
                    s.seek(tx.clock(), position + steps as f64 * 0.1);
                    tx.instant();
                })
                .on_drag(|s: &mut Fixture, drag: &mut Drag, tx| {
                    match drag.phase {
                        Phase::Down => {
                            drag.data = s.position as f32;
                            s.seek(
                                tx.clock(),
                                f64::from((drag.x / WIDTH).clamp(0.0, 1.0))
                                    * f64::from(s.logo.timing.duration()),
                            );
                        }
                        Phase::Move => s.seek(
                            tx.clock(),
                            f64::from((drag.x / WIDTH).clamp(0.0, 1.0))
                                * f64::from(s.logo.timing.duration()),
                        ),
                        Phase::Up if drag.cancelled() => s.seek(tx.clock(), f64::from(drag.data)),
                        Phase::Up => {}
                    }
                    tx.instant();
                })
                .child(
                    el().size(WIDTH, 4.0)
                        .absolute(0.0, 10.0)
                        .radius(2.0)
                        .fill(t.colors.border)
                        .a11y_hidden(),
                )
                .child(
                    el().size(WIDTH * progress, 4.0)
                        .absolute(0.0, 10.0)
                        .radius(2.0)
                        .fill(t.colors.accent)
                        .a11y_hidden(),
                )
                .child(
                    el().size(12.0, 12.0)
                        .absolute(progress * (WIDTH - 12.0), 6.0)
                        .radius(6.0)
                        .fill(t.colors.accent)
                        .a11y_hidden(),
                )
                .instant_changes(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_controls_preserve_pose_and_seek_pauses() {
        let mut s = Fixture::from_app(&crate::State::default());
        assert!(!s.logo.playback.is_playing());
        assert_eq!(s.logo.playback.time(99.0), 3.6);
        s.pause_or_play(100.0);
        assert!(s.logo.playback.is_playing());
        assert!((s.logo.playback.time(100.5) - 4.1).abs() < 0.001);
        s.pause_or_play(100.5);
        assert!((s.logo.playback.time(200.0) - 4.1).abs() < 0.001);
        s.seek(201.0, 2.5);
        assert!(!s.logo.playback.is_playing());
        assert_eq!(s.logo.playback.time(300.0), 2.5);
        s.restart(301.0);
        assert_eq!(s.logo.playback.time(301.0), 0.0);
        assert!(s.logo.playback.is_playing());
    }
}
