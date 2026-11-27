//! Copied from `~/src/rune-segmented/src/lib.rs`; app integration adds transaction
//! callbacks and native focus-group behavior.
//!
//! A reusable segmented control for Rune, generalised from the spring picker in
//! `examples/web-showcase/src/lib.rs` (`picker()`): a track, a thumb that springs to the selected
//! segment with `El::motion`, and a row of equal-width segments on top.
//!
//! ```ignore
//! use rune_segmented::{Segmented, SegmentedMaterial};
//!
//! Segmented::new("range", ["Day", "Week", "Month"], s.range, |s: &mut State, i| s.range = i)
//!     .material(SegmentedMaterial::Frosted)
//!     .spring(Spring::new(0.5, 0.3))
//!     .build()
//! ```
//!
//! # Materials
//!
//! | Material  | Backed by                                                                 | Needs a compositor |
//! |-----------|---------------------------------------------------------------------------|--------------------|
//! | `Solid`   | Plain opaque fills (`El::fill`).                                          | no                 |
//! | `Frosted` | `El::backdrop_blur(σ)` + a translucent tint fill: Rune core, every platform. | no             |
//! | `Glass`   | rune-fx `Fx::lens(LensParams)`: refraction, dispersion, rim light and frost, at an `El::effect` slot with `effect_backdrop(true)`. | **yes** ([`SegmentedFx`]) |
//! | `Glowing` | rune-fx `Fx::glow(GlowParams { style: Neon, .. })` around the thumb, plus a coloured `El::shadow` bloom. | for the neon rim ([`SegmentedFx`]) |
//!
//! `Glass` and `Glowing` draw through rune-fx, which Rune only runs inside a compositor. Attach
//! [`SegmentedFx`] with `App::new(spec).compositor(SegmentedFx::default())`, or, if the app already
//! has its own compositor, call [`fx_layer`] for each `KIND_EFFECT` instance whose mark is
//! [`MARK_GLASS`] or [`MARK_GLOW`]. Without one, `Glass` shows only its tint and rim (no
//! refraction) and `Glowing` shows only its shadow bloom.
//!
//! Rune's native macOS Liquid Glass (`El::system_material(SystemMaterial::Glass)`,
//! `NSGlassEffectView`) is a different thing: it blurs what is *behind the window* and only works
//! in transparent windows, so it is not used here. It is a good fit for a control floating in a
//! transparent overlay window; see `examples/glass-card` in the Rune repo.

use std::rc::Rc;

use rune::{Color, El, Key, KeyEvent, Spring, TextStyle, Tx, el, oklch, oklcha, row, text};

/// `El::effect` mark of a `Glass` track's lens slot.
pub const MARK_GLASS: u32 = 0x5E6_0001;
/// `El::effect` mark of a `Glowing` thumb's glow slot.
pub const MARK_GLOW: u32 = 0x5E6_0002;

/// What the track and thumb are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SegmentedMaterial {
    /// Opaque track and thumb. Works anywhere.
    #[default]
    Solid,
    /// Blurs what Rune drew behind the track (`El::backdrop_blur`), under a translucent tint.
    Frosted,
    /// A rune-fx refracting glass lens (`Fx::lens`) over what is behind the track. Needs
    /// [`SegmentedFx`] (or [`fx_layer`] in your own compositor) for the refraction.
    Glass,
    /// A dark track with a thumb lit in the accent colour: a rune-fx neon glow (`Fx::glow`) plus
    /// a coloured shadow bloom. The neon rim needs [`SegmentedFx`].
    Glowing,
}

/// The default spring: web-showcase's "Bouncy".
pub const BOUNCY: Spring = Spring::new(0.5, 0.3);

/// A segmented control builder. `S` is the app state its handler changes.
pub struct Segmented<S: 'static> {
    key: String,
    labels: Vec<String>,
    selected: usize,
    on_change: Rc<dyn Fn(&mut S, usize, &mut Tx)>,
    spring: Spring,
    height: f32,
    segment_width: f32,
    pad: f32,
    font_size: f32,
    material: SegmentedMaterial,
    dark: bool,
    accent: Color,
    a11y_label: Option<String>,
    enabled: bool,
}

impl<S: 'static> Segmented<S> {
    /// `key` must be unique among siblings (element keys inside are derived from it).
    /// `on_change(state, index)` runs when the user picks a different segment, by pointer or
    /// with the arrow keys.
    pub fn new<L: Into<String>>(
        key: impl Into<String>,
        labels: impl IntoIterator<Item = L>,
        selected: usize,
        on_change: impl Fn(&mut S, usize) + 'static,
    ) -> Self {
        let labels: Vec<String> = labels.into_iter().map(Into::into).collect();
        Segmented {
            key: key.into(),
            selected: selected.min(labels.len().saturating_sub(1)),
            labels,
            on_change: Rc::new(move |state, index, _| on_change(state, index)),
            spring: BOUNCY,
            height: 32.0,
            segment_width: 88.0,
            pad: 3.0,
            font_size: 13.0,
            material: SegmentedMaterial::Solid,
            dark: true,
            accent: oklch(0.74, 0.14, 245.0),
            a11y_label: None,
            enabled: true,
        }
    }
    /// Transaction-aware app integration, preserving focus and reader reflow requests.
    pub fn new_tx<L: Into<String>>(
        key: impl Into<String>,
        labels: impl IntoIterator<Item = L>,
        selected: usize,
        on_change: impl Fn(&mut S, usize, &mut Tx) + 'static,
    ) -> Self {
        let mut control = Self::new(key, labels, selected, |_, _| {});
        control.on_change = Rc::new(on_change);
        control
    }
    /// The spring the thumb glides on (default [`BOUNCY`]).
    pub fn spring(mut self, spring: Spring) -> Self {
        self.spring = spring;
        self
    }
    /// Track height in points (default 32).
    pub fn height(mut self, h: f32) -> Self {
        self.height = h.max(12.0);
        self
    }
    /// Width of each segment in points (default 88). The track is `n * w + 2 * pad` wide.
    pub fn segment_width(mut self, w: f32) -> Self {
        self.segment_width = w.max(1.0);
        self
    }
    /// Inset of the thumb inside the track (default 3).
    pub fn pad(mut self, pad: f32) -> Self {
        self.pad = pad.max(0.0);
        self
    }
    /// Label size in points (default 13).
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }
    /// Track and thumb material (default `Solid`).
    pub fn material(mut self, material: SegmentedMaterial) -> Self {
        self.material = material;
        self
    }
    /// Dark or light palette (default dark, as in web-showcase).
    pub fn dark(mut self, dark: bool) -> Self {
        self.dark = dark;
        self
    }
    /// Accent colour: the `Glowing` thumb and glow (default web-showcase's blue).
    pub fn accent(mut self, accent: Color) -> Self {
        self.accent = accent;
        self
    }
    /// Accessible name of the whole group (a `radiogroup`); each segment is labelled by its text.
    pub fn a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }
    /// A disabled control takes no input and leaves the Tab order.
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    /// The control's total size in points.
    pub fn size(&self) -> (f32, f32) {
        (
            self.segment_width * self.labels.len() as f32 + 2.0 * self.pad,
            self.height,
        )
    }

    pub fn build(self) -> El {
        let n = self.labels.len();
        let (w, h) = self.size();
        let (seg, pad) = (self.segment_width, self.pad);
        let inner_h = h - 2.0 * pad;
        let k = |part: &str| format!("{}-{part}", self.key);
        let look = Look::of(self.material, self.dark, self.accent);
        let thumb_x = pad + seg * self.selected as f32;

        // The track.
        let mut track = el()
            .key(self.key.clone())
            .role("radiogroup")
            .focus_group()
            .size(w, h)
            .radius(h / 2.0);
        if let Some(label) = &self.a11y_label {
            track = track.label(label.clone());
        }
        track = match self.material {
            SegmentedMaterial::Solid => track.fill(look.track).border(1.0, look.edge),
            SegmentedMaterial::Frosted => track
                .backdrop_blur(14.0)
                .fill(look.track)
                .border(1.0, look.edge),
            SegmentedMaterial::Glass => track
                // The lens slot goes first so the thumb and labels draw over the refraction.
                .child(
                    el().key(k("lens"))
                        .absolute(0.0, 0.0)
                        .size(w, h)
                        .radius(h / 2.0)
                        .effect(MARK_GLASS)
                        .effect_backdrop(true)
                        .effect_data([0.06, h, 0.0, 0.0])
                        .a11y_hidden(),
                )
                .fill(look.track)
                .border_gradient(1.0, look.edge, look.edge.alpha(0.06)),
            SegmentedMaterial::Glowing => track.fill(look.track).border(1.0, look.edge),
        };

        // A glow slot under the thumb, gliding on the same spring.
        if self.material == SegmentedMaterial::Glowing && n > 0 {
            let c = self.accent;
            track = track.child(
                el().key(k("glow"))
                    .size(seg, inner_h)
                    .radius(inner_h / 2.0)
                    .absolute(thumb_x, pad)
                    .motion(self.spring)
                    .effect(MARK_GLOW)
                    .effect_bleed(28.0)
                    .effect_data([c.r, c.g, c.b, 0.9])
                    .a11y_hidden(),
            );
        }

        // The thumb.
        if n > 0 {
            let mut thumb = el()
                .key(k("thumb"))
                .size(seg, inner_h)
                .radius(inner_h / 2.0)
                .absolute(thumb_x, pad)
                .fill(look.thumb)
                .motion(self.spring)
                .a11y_hidden();
            thumb = match self.material {
                SegmentedMaterial::Solid => thumb.shadow(1.0, 3.0, oklcha(0.0, 0.0, 0.0, 0.35)),
                SegmentedMaterial::Frosted => thumb
                    .border(0.5, oklcha(1.0, 0.0, 0.0, 0.25))
                    .shadow(1.0, 4.0, oklcha(0.0, 0.0, 0.0, 0.18)),
                SegmentedMaterial::Glass => thumb
                    .border_gradient(
                        1.0,
                        oklcha(1.0, 0.0, 0.0, 0.55),
                        oklcha(1.0, 0.0, 0.0, 0.08),
                    )
                    .shadow(2.0, 8.0, oklcha(0.0, 0.0, 0.0, 0.22)),
                SegmentedMaterial::Glowing => thumb.border(1.0, self.accent.alpha(0.9)).shadow(
                    0.0,
                    18.0,
                    self.accent.alpha(0.55),
                ),
            };
            track = track.child(thumb);
        }

        // The segments.
        let mut segs = row().key(k("segs"));
        for (i, name) in self.labels.iter().enumerate() {
            let selected = i == self.selected;
            let on_change = self.on_change.clone();
            let already = self.selected;
            let mut s = el()
                .key(k(&format!("seg-{i}")))
                .role("segment")
                .label(name.clone())
                .checked(selected)
                .focusable(self.enabled)
                .focus_selected(selected)
                .position_in_set(i + 1, n)
                .disabled(!self.enabled)
                .focus_ring(2.0, 2.0, self.accent)
                .size(seg, inner_h)
                .center()
                .child(
                    text(name.clone())
                        .font(TextStyle::new(
                            self.font_size,
                            if selected { 600.0 } else { 500.0 },
                        ))
                        .color(if selected {
                            look.text_on
                        } else {
                            look.text_off
                        }),
                );
            if self.enabled {
                s = s.on_press_tx(move |st: &mut S, tx| {
                    if i != already {
                        on_change(st, i, tx)
                    }
                });
            }
            segs = segs.child(s);
        }
        track = track.child(segs.absolute(pad, pad));

        // Arrow keys move the selection, as in a native segmented control.
        if self.enabled && n > 1 {
            let (on_change, sel) = (self.on_change.clone(), self.selected);
            let key = self.key.clone();
            track = track.on_key(move |st: &mut S, e: &KeyEvent, tx: &mut Tx| {
                let to = match e.key {
                    Key::Left | Key::Up => sel.checked_sub(1),
                    Key::Right | Key::Down => (sel + 1 < n).then_some(sel + 1),
                    Key::Home => Some(0),
                    Key::End => Some(n - 1),
                    _ => return false,
                };
                if let Some(to) = to.filter(|t| *t != sel) {
                    on_change(st, to, tx);
                    tx.focus(format!("{key}-seg-{to}"), true);
                }
                true
            });
        }
        track
    }
}

impl<S: 'static> From<Segmented<S>> for El {
    fn from(s: Segmented<S>) -> El {
        s.build()
    }
}

struct Look {
    track: Color,
    edge: Color,
    thumb: Color,
    text_on: Color,
    text_off: Color,
}

impl Look {
    fn of(m: SegmentedMaterial, dark: bool, accent: Color) -> Look {
        let (text_on, text_off) = if dark {
            (oklch(0.97, 0.0, 0.0), oklcha(1.0, 0.0, 0.0, 0.66))
        } else {
            (oklch(0.2, 0.006, 265.0), oklcha(0.2, 0.006, 265.0, 0.62))
        };
        match (m, dark) {
            (SegmentedMaterial::Solid, true) => Look {
                track: oklch(0.22, 0.006, 265.0),
                edge: oklcha(1.0, 0.0, 0.0, 0.07),
                thumb: oklch(0.36, 0.008, 265.0),
                text_on,
                text_off,
            },
            (SegmentedMaterial::Solid, false) => Look {
                track: oklch(0.92, 0.004, 265.0),
                edge: oklcha(0.0, 0.0, 0.0, 0.08),
                thumb: oklch(1.0, 0.0, 0.0),
                text_on,
                text_off,
            },
            (SegmentedMaterial::Frosted, true) => Look {
                track: oklcha(0.2, 0.005, 265.0, 0.3),
                edge: oklcha(1.0, 0.0, 0.0, 0.12),
                thumb: oklcha(1.0, 0.0, 0.0, 0.16),
                text_on,
                text_off,
            },
            (SegmentedMaterial::Frosted, false) => Look {
                track: oklcha(0.98, 0.003, 265.0, 0.5),
                edge: oklcha(1.0, 0.0, 0.0, 0.5),
                thumb: oklcha(1.0, 0.0, 0.0, 0.85),
                text_on,
                text_off,
            },
            (SegmentedMaterial::Glass, _) => Look {
                track: oklcha(1.0, 0.0, 0.0, 0.04),
                edge: oklcha(1.0, 0.0, 0.0, 0.5),
                thumb: oklcha(1.0, 0.0, 0.0, if dark { 0.2 } else { 0.55 }),
                text_on,
                text_off,
            },
            (SegmentedMaterial::Glowing, _) => Look {
                track: oklch(0.15, 0.01, 265.0),
                edge: accent.alpha(0.18),
                thumb: accent.alpha(0.32),
                text_on: oklch(0.98, 0.0, 0.0),
                text_off: oklcha(1.0, 0.0, 0.0, 0.55),
            },
        }
    }
}

// ------------------------------------------------------------------ rune-fx compositor

use rune::compose::{Compositor, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{
    Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, GlowParams, GlowStyle, LensParams, Rgb,
    Shape,
};

fn srgb_decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The rune-fx layer for one of this crate's effect slots: `mark` and `data` from the slot,
/// `shape` its presented rect in points, `t` Rune's clock. `None` for any other mark, so this
/// can sit inside an app's own compositor beside its other effects.
pub fn fx_layer(mark: u32, data: [f32; 4], shape: Shape, t: f32) -> Option<FxLayer> {
    let fx = match mark {
        MARK_GLASS => {
            let h = data[1].max(12.0);
            Fx::lens(LensParams {
                bevel: h * 0.42,
                depth: h * 0.5,
                dispersion: 0.18,
                magnification: 1.06,
                frost: data[0],
                shadow: 0.25,
                rim: 1.8,
                ..Default::default()
            })
        }
        MARK_GLOW => {
            let c = Rgb([
                srgb_decode(data[0]),
                srgb_decode(data[1]),
                srgb_decode(data[2]),
            ]);
            Fx::glow(GlowParams {
                style: GlowStyle::Neon,
                color: c,
                radius: 12.0,
                intensity: data[3],
                ..Default::default()
            })
        }
        _ => return None,
    };
    Some(fx.on(shape).at(t))
}

/// A compositor that draws every Rune frame as usual and paints the rune-fx layers of `Glass`
/// and `Glowing` segmented controls at their effect slots. Other effect slots draw nothing.
#[derive(Default)]
pub struct SegmentedFx {
    fx: Option<FxRenderer>,
}

impl<S: 'static> Compositor<S> for SegmentedFx {
    fn render(&mut self, f: &mut Frame<'_, S>) {
        let (device, queue, size) = (f.device, f.queue, f.size);
        let t = f.rt.t as f32;
        let mut at: Vec<u32> = Vec::new();
        let mut layers: Vec<FxLayer> = Vec::new();
        let mut slots: Vec<FxSlot> = Vec::new();
        for (n, i) in f.rt.instances.iter().enumerate() {
            if i.params[1] != KIND_EFFECT {
                continue;
            }
            let mark = f.rt.marks.get(n).copied().unwrap_or(0);
            let k = i.params[3];
            let [x, y, w, h] = i.rect.map(|v| v / k);
            let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
            let Some(l) = fx_layer(mark, i.uv, Shape::rounded(x, y, w, h, r), t) else {
                continue;
            };
            at.push(n as u32);
            layers.push(l);
            slots.push(FxSlot::default().scale(k).clip(i.clip, i.fade));
        }
        let fx = self
            .fx
            .get_or_insert_with(|| FxRenderer::new(device, f.format, FxOptions { dither: true }));
        fx.set_srgb_blend(f.srgb_blend());
        fx.add_format(device, wgpu::TextureFormat::Rgba16Float);
        fx.prepare_with_slots(
            device,
            queue,
            &FxFrame {
                viewport: [size.0, size.1],
                scale: 1.0,
                layers: &layers,
                backdrop: None,
                sources: &[],
            },
            &slots,
        );
        let clear = f.rt.clear_color();
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(
            f.encoder,
            f.target,
            clear,
            &mut |phase, s: &EffectSite<'_>| {
                let Some(k) = at.iter().position(|n| *n == s.index) else {
                    return;
                };
                match phase {
                    EffectPhase::Backdrop(enc) => {
                        if let Some(bd) = s.backdrop {
                            fx.blur_backdrop(device, queue, enc, bd, k);
                        }
                    }
                    EffectPhase::Draw(pass) => fx.draw_layer_in(pass, s.format, s.origin, k),
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    struct St {
        i: usize,
    }

    fn view(s: &St, _: &mut Cx<St>) -> El {
        el().w_full().h_full().child(
            Segmented::new("t", ["A", "B", "C"], s.i, |s: &mut St, i| s.i = i)
                .material(SegmentedMaterial::Glass)
                .build(),
        )
    }

    #[test]
    fn press_picks_a_segment() {
        let mut rt = Runtime::new(St { i: 0 }, view, (400.0, 100.0), Env::new(true, 2.0));
        rt.frame(0.0);
        let (x, y) = rt.find("t-seg-2").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.i, 2);
        let (x, y) = rt.find("t-seg-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        assert_eq!(rt.state.i, 1);
    }
}
