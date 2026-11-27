//! Rune FX layers. Only visible import indicators animate autonomously;
//! gallery and navigation decoration remain static when idle.
use crate::State;
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune::{Color, El, effect};
use rune_fx::{
    DitherParams, DitherPattern, FillInput, Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot,
    GlowParams, GlowStyle, LensParams, Rgb, Shape, Stops, rgb,
};
use savit_desktop::savit_logo::{LogoColors, LogoProps, logo_id, logo_layers};

mod reader_crop;
use reader_crop::ReaderCrop;

const GLOW: u32 = 0x5341_0001;
const DITHER: u32 = 0x5341_0002;
const FOOTER_DITHER: u32 = 0x5341_0004;
const LOADING: u32 = 0x5341_0005;
const READER_NOTE_DITHER: u32 = 0x5341_0006;
const READER_MINIMAP_LENS: u32 = 0x5341_0007;
const READER_MINIMAP_CROP: u32 = 0x5341_0008;
// Shader support is radius × reach. Reserve another 2 pt for rasterization so
// the opacity layer cannot crop the halo while it eases in or out.
const GLOW_RADIUS: f32 = 3.0;
const GLOW_REACH: f32 = 2.0;
const GLOW_BLEED: f32 = GLOW_RADIUS * GLOW_REACH + 2.0;

/// Sample the reader's already-painted minimap ink as the glass widens.
pub(crate) fn reader_minimap_lens(rest_width: f32, drag_width: f32) -> El {
    effect(READER_MINIMAP_LENS)
        .effect_backdrop(true)
        .effect_data([rest_width, drag_width, 0.0, 0.0])
        .inert()
        .a11y_hidden()
}

pub(crate) fn reader_minimap_crop(paper: Color, inset: f32) -> El {
    effect(READER_MINIMAP_CROP)
        .effect_backdrop(true)
        .effect_data([paper.r, paper.g, paper.b, inset])
        .inert()
        .a11y_hidden()
}

/// A bounded glow following the parent card's `hover_group`, which also follows
/// keyboard focus. Keep this after the card's background and before its text.
/// There is no pulse or autonomous noise: at rest it draws no effect at all.
pub(crate) fn card_glow(accent: Color, dark: bool) -> El {
    effect(GLOW)
        .key("card-glow")
        .effect_data([
            accent.r,
            accent.g,
            accent.b,
            if dark { 0.065 } else { 0.035 },
        ])
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(12.0)
        .effect_bleed(GLOW_BLEED)
        .group_opacity(0.0, 1.0)
        .inert()
}

/// A bounded Rune FX backplate for an actual matched word. Its caller supplies
/// the shaped glyph rectangle; this never paints a result row or hover state.
pub(crate) fn search_match(accent: Color, base: Color, dark: bool) -> El {
    rune::el()
        .key("search-match-fx")
        .radius(3.0)
        .fill(accent.alpha(if dark { 0.18 } else { 0.12 }))
        .border(0.5, accent.alpha(if dark { 0.32 } else { 0.24 }))
        .clip_rounded(3.0)
        .inert()
        .a11y_hidden()
        .child(
            effect(GLOW)
                .effect_data([accent.r, accent.g, accent.b, if dark { 0.065 } else { 0.04 }])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(3.0)
                .inert()
                .a11y_hidden(),
        )
        .child(
            effect(DITHER)
                .effect_data([pack_color(accent) as f32, pack_color(base) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .opacity(if dark { 0.09 } else { 0.06 })
                .inert()
                .a11y_hidden(),
        )
}

/// A small ordered print texture pinned to the card's top right. The source is
/// a static ramp, never the backdrop or an article image, so no framebuffer copy
/// or extra image decoding is needed. The wrapper masks the shader to the card's
/// corner and fades the texture toward the middle of the card.
pub(crate) fn dither_corner(accent: Color, base: Color, radius: f32) -> El {
    rune::el()
        .key("card-dither")
        .w(112.0)
        .h(80.0)
        .pin(None, Some(0.0), Some(0.0), None)
        .clip_corners([0.0, radius, 0.0, 0.0])
        .clip_fade_linear(36.0, 0.0, 0.0, 28.0)
        .group_opacity(0.08, 0.22)
        .inert()
        .a11y_hidden()
        .child(
            effect(DITHER)
                .effect_data([pack_color(accent) as f32, pack_color(base) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert()
                .a11y_hidden(),
        )
}

/// A still print accent for the Overview header's reserved corner. Its mask
/// belongs to a wrapper: clipping an effect leaf cannot mask its own shader.
/// Keep the card's controls and prose outside this small 144 × 64 point area.
pub(crate) fn reader_overview_corner(accent: Color, base: Color) -> El {
    rune::el()
        .key("reader-overview-dither")
        .w(144.0)
        .h(64.0)
        .pin(None, Some(0.0), Some(0.0), None)
        .clip_fade_linear(56.0, 8.0, 0.0, 32.0)
        .opacity(0.14)
        .inert()
        .a11y_hidden()
        .child(
            effect(DITHER)
                .effect_data([pack_color(accent) as f32, pack_color(base) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert()
                .a11y_hidden(),
        )
}

/// A narrow fringe outside an active note's colored rule. The texture ends at
/// the rule and dissolves into the empty margin, leaving the note text clear.
pub(crate) fn reader_note_edge(color: Color, base: Color) -> El {
    rune::el()
        .key("reader-note-dither")
        .w(14.0)
        .pin(Some(-14.0), Some(0.0), None, Some(0.0))
        .clip_fade_linear(8.0, 12.0, 0.0, 12.0)
        .opacity(0.24)
        .inert()
        .a11y_hidden()
        .child(
            effect(READER_NOTE_DITHER)
                .effect_data([pack_color(color) as f32, pack_color(base) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert()
                .a11y_hidden(),
        )
}

/// A still print texture behind the workspace switcher.
pub(crate) fn sidebar_footer(accent: Color, base: Color, width: f32) -> El {
    rune::el()
        .key("sidebar-footer-dither")
        .w(width)
        .h(84.0)
        .clip_fade(9.0, 66.0, width * 0.66, 0.0)
        .group_opacity(0.14, 0.19)
        .inert()
        .a11y_hidden()
        // Rune clips descendants. Applying the fade directly to the effect
        // only clips its empty child list and leaves the shader unmasked.
        .child(
            effect(FOOTER_DITHER)
                .effect_data([pack_color(accent) as f32, pack_color(base) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert(),
        )
}

/// Dither rises from the bottom in uneven patches. The rounded corner mask
/// clips the same vertical fade at the sides.
pub(crate) fn search_footer_dither(
    accent: Color,
    size: [f32; 2],
    radius: f32,
    scale: f32,
    dark: bool,
) -> El {
    const BAYER: [[u8; 8]; 8] = [
        [0, 32, 8, 40, 2, 34, 10, 42],
        [48, 16, 56, 24, 50, 18, 58, 26],
        [12, 44, 4, 36, 14, 46, 6, 38],
        [60, 28, 52, 20, 62, 30, 54, 22],
        [3, 35, 11, 43, 1, 33, 9, 41],
        [51, 19, 59, 27, 49, 17, 57, 25],
        [15, 47, 7, 39, 13, 45, 5, 37],
        [63, 31, 55, 23, 61, 29, 53, 21],
    ];
    // Position across the footer, rise in points, and density at the bottom.
    const PROFILE: [(f32, f32, f32); 8] = [
        (0.00, 21.0, 0.66),
        (0.12, 28.0, 0.83),
        (0.27,  8.0, 0.16),
        (0.41, 22.0, 0.64),
        (0.55,  5.0, 0.08),
        (0.68, 10.0, 0.29),
        (0.86, 31.0, 0.94),
        (1.00, 17.0, 0.60),
    ];
    let [width, height] = size.map(|points| (points * scale).round() as u32);
    let radius = radius * scale;
    let key = rune::memo::digest(&(width, height, radius.to_bits(), scale.to_bits(), accent, dark));
    rune::memo::cached(key, || {
        let pixels = rune::Pixels::new();
        let [_, red, green, blue] = pack_color(accent).to_be_bytes();
        let cell = scale.round().max(1.0) as usize;
        let strength = if dark { 0.18 } else { 0.12 };
        let columns: Vec<_> = (0..width)
            .map(|x| {
                let position = (x as f32 + 0.5) / width as f32;
                let next = PROFILE.partition_point(|(at, _, _)| *at < position);
                let (left, low, sparse) = PROFILE[next - 1];
                let (right, high, dense) = PROFILE[next];
                let t = (position - left) / (right - left);
                let blend = t * t * (3.0 - 2.0 * t);
                let rise = (low + (high - low) * blend) * scale;
                let density = sparse + (dense - sparse) * blend;
                let side = x.min(width - 1 - x) as f32 + 0.5;
                (rise, density, side)
            })
            .collect();
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height as usize {
            let bottom = height as f32 - y as f32 - 0.5;
            let thresholds = &BAYER[y / cell % 8];
            for (x, &(rise, density, side)) in columns.iter().enumerate() {
                let fade = (1.0 - bottom / rise).max(0.0);
                let threshold = (f32::from(thresholds[x / cell % 8]) + 0.5) / 64.0;
                let mut alpha = 0;
                if density * fade * fade > threshold {
                    let coverage = if side < radius && bottom < radius {
                        (radius - (radius - side).hypot(radius - bottom) + 0.5).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    alpha = (coverage * strength * (0.6 + 0.4 * density) * 255.0).round() as u8;
                }
                rgba.extend_from_slice(&[red, green, blue, alpha]);
            }
        }
        pixels.set(width, height, rgba);
        rune::el()
            .key("search-footer-dither")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .pixels(&pixels)
            .inert()
            .a11y_hidden()
    })
}

/// The reusable Savit sweep while a new item is being saved or processed.
/// The center S uses the active accent; surrounding noise stays neutral.
pub(crate) fn loading(accent: Color, noise: Color, base: Color) -> El {
    effect(LOADING)
        .key("import-loading-shader")
        .effect_data([
            pack_color(accent) as f32,
            pack_color(base) as f32,
            pack_color(noise) as f32,
            0.0,
        ])
        .size(32.0, 32.0)
        .inert()
        .a11y_hidden()
}

/// A still print texture across the transparent recorder. Matching the reader
/// canvas keeps the shader's base invisible; only its colored grain shows.
pub(crate) fn recorder_dither(accent: Color, canvas: Color, dark: bool) -> El {
    let spread = accent.r.max(accent.g).max(accent.b) - accent.r.min(accent.g).min(accent.b);
    let pigment = if spread < 0.025 {
        rune::color::oklch(if dark { 0.72 } else { 0.50 }, 0.16, 260.0)
    } else {
        accent
    };
    rune::el()
        .key("recorder-dither")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_rounded(12.0)
        .opacity(if dark { 0.035 } else { 0.065 })
        .inert()
        .a11y_hidden()
        .child(
            effect(DITHER)
                .effect_data([pack_color(pigment) as f32, pack_color(canvas) as f32, 0.0, 0.0])
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert()
                .a11y_hidden(),
        )
}

/// 24-bit sRGB integers round-trip through the four-float slot payload exactly.
fn pack_color(c: Color) -> u32 {
    let channel = |v| (rune::color::srgb_encode(v).clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(c.r) << 16) | (channel(c.g) << 8) | channel(c.b)
}

fn layer(mark: u32, data: [f32; 4], shape: Shape, reduced: bool) -> Option<FxLayer> {
    let fx = match mark {
        GLOW => Fx::glow(GlowParams {
            style: GlowStyle::Soft,
            color: Rgb([data[0], data[1], data[2]]),
            core: Rgb([data[0], data[1], data[2]]),
            intensity: data[3],
            radius: GLOW_RADIUS,
            inner: 0.08,
            hot: 0.0,
            breathe: 0.0,
            aura_speed: 0.0,
            reach: GLOW_REACH,
            ..Default::default()
        }),
        DITHER | FOOTER_DITHER | READER_NOTE_DITHER => Fx::fill(DitherParams {
            pattern: DitherPattern::Bayer8,
            input: FillInput::Linear,
            colors: Stops::new(&[rgb(data[1] as u32), rgb(data[0] as u32)]),
            pixel: 1.5,
            angle: match mark {
                FOOTER_DITHER => std::f32::consts::FRAC_PI_2,
                READER_NOTE_DITHER => 0.0,
                _ => -0.62,
            },
            bias: if mark == READER_NOTE_DITHER {
                -0.40
            } else {
                -0.55
            },
            contrast: 1.2,
            speed: 0.0,
            ..DitherParams::bayer()
        }),
        READER_MINIMAP_LENS => {
            let expansion =
                ((shape.rect.w - data[0]) / (data[1] - data[0]).max(1.0)).clamp(0.0, 1.0);
            Fx::lens(LensParams {
                bevel: 3.5,
                depth: 1.2,
                dispersion: 0.0,
                magnification: 1.08,
                presence: expansion,
                shadow: 0.0,
                rim: 0.45,
                ..Default::default()
            })
        }
        _ => return None,
    };
    Some(fx.on(shape).reduced(reduced))
}

fn loading_layers(data: [f32; 4], rect: [f32; 4], time: f64, reduced: bool) -> Vec<FxLayer> {
    let accent = data[0] as u32;
    logo_layers(
        rect,
        LogoProps {
            colors: LogoColors {
                background: data[1] as u32,
                noise: data[2] as u32,
                signal: accent,
            },
            ..LogoProps::default()
        },
        time,
        reduced,
    )
}

/// The UI shader families, in the frame and isolated-opacity formats.
/// `prepare` warms the frame-format pipelines; one tiny private render pass warms
/// their F16 counterparts. Nothing from this pass reaches the window. Without
/// it, the first hover could compile a glow pipeline during pointer feedback.
fn warm_card_pipelines(renderer: &mut FxRenderer, device: &wgpu::Device, queue: &wgpu::Queue) {
    let shape = Shape::rounded(0.0, 0.0, 1.0, 1.0, 0.0);
    let layers = [
        layer(GLOW, [0.2, 0.4, 0.6, 0.24], shape, true).unwrap(),
        layer(
            DITHER,
            [0x70a0ff as f32, 0x171717 as f32, 0.0, 0.0],
            shape,
            true,
        )
        .unwrap(),
    ];
    renderer.prepare(
        device,
        queue,
        &FxFrame {
            viewport: [1, 1],
            scale: 1.0,
            layers: &layers,
            backdrop: None,
            sources: &[],
        },
    );
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Savit card shader warmup"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Savit card shader warmup"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            ..Default::default()
        });
        for index in 0..layers.len() {
            renderer.draw_layer_in(&mut pass, wgpu::TextureFormat::Rgba16Float, [0.0; 2], index);
        }
    }
    queue.submit([encoder.finish()]);
}

/// One renderer for all visible UI effects. It is allocated only when an effect
/// actually appears and replaced if Rune moves the window to another device.
#[derive(Default)]
pub(crate) struct GalleryFx {
    renderer: Option<(DeviceKey, FxRenderer)>,
    reader_crop: Option<(DeviceKey, wgpu::TextureFormat, ReaderCrop)>,
    reader_overview_revision: Option<u64>,
    draws_own: bool,
    animating: bool,
}

impl Compositor<State> for GalleryFx {
    fn animating(&self) -> bool {
        self.animating
    }

    fn draws_own(&self) -> bool {
        self.draws_own
    }

    fn render(&mut self, frame: &mut Frame<'_, State>) {
        let revision = frame.rt.layout_revision();
        if self.reader_overview_revision != Some(revision) {
            self.reader_overview_revision = Some(revision);
            let map = frame.rt.state.reader.minimap.clone();
            if let Some((source, size, include_text)) = map.overview() {
                if let Some(pixels) =
                    frame.rt.subtree_thumbnail("source-article", source, size, include_text)
                {
                    map.set_overview(size, pixels, include_text);
                } else {
                    map.clear_overview();
                }
            }
        }
        let mut ranges = Vec::new();
        let mut loading_active = false;
        let mut logo_active = false;
        let mut crop_visible = false;
        let reduced = frame.rt.reduced_motion || frame.rt.system_reduced_motion();
        let mut layers = Vec::new();
        let mut slots = Vec::new();
        for (index, instance) in frame.rt.instances.iter().enumerate() {
            if instance.params[1] != KIND_EFFECT {
                continue;
            }
            let scale = instance.params[3];
            if scale <= 0.0 {
                continue;
            }
            let [x, y, w, h] = instance.rect.map(|v| v / scale);
            let radius = instance.radii.iter().fold(0.0_f32, |r, v| r.max(v.abs())) / scale;
            let mark = frame.rt.marks.get(index).copied().unwrap_or(0);
            if mark == READER_MINIMAP_CROP {
                crop_visible = true;
                continue;
            }
            let start = layers.len();
            if mark == LOADING {
                let [px, py, pw, ph] = instance.rect;
                if pw <= 0.0
                    || ph <= 0.0
                    || px + pw <= 0.0
                    || py + ph <= 0.0
                    || px >= frame.size.0 as f32
                    || py >= frame.size.1 as f32
                {
                    continue;
                }
                layers.extend(loading_layers(
                    instance.uv,
                    [x, y, w, h],
                    frame.rt.t,
                    reduced,
                ));
                loading_active = true;
            } else if let Some(props) =
                logo_id(mark).and_then(|id| crate::playground_identity::props(frame.rt, id))
            {
                let [px, py, pw, ph] = instance.rect;
                if pw <= 0.0
                    || ph <= 0.0
                    || px + pw <= 0.0
                    || py + ph <= 0.0
                    || px >= frame.size.0 as f32
                    || py >= frame.size.1 as f32
                {
                    continue;
                }
                layers.extend(logo_layers([x, y, w, h], props, frame.rt.t, reduced));
                logo_active |=
                    props.visible && props.playback.is_playing() && !props.reduced_motion;
            } else if let Some(effect) = layer(
                mark,
                instance.uv,
                Shape::rounded(x, y, w, h, radius),
                reduced,
            ) {
                layers.push(effect.at(frame.rt.t as f32));
            } else {
                continue;
            }
            ranges.push((index as u32, start..layers.len()));
            slots.resize(
                layers.len(),
                FxSlot::default()
                    .scale(scale)
                    .clip(instance.clip, instance.fade),
            );
        }
        self.animating = (!reduced && (loading_active || logo_active))
            || layers.iter().any(FxLayer::is_animating);
        self.draws_own = crop_visible || !layers.is_empty();
        if !self.draws_own {
            frame.draw_ui();
            return;
        }
        let device_key = frame.device_key();
        if crop_visible
            && self.reader_crop.as_ref().is_none_or(|(key, format, _)| {
                *key != device_key || *format != frame.format
            })
        {
            self.reader_crop = Some((
                device_key,
                frame.format,
                ReaderCrop::new(frame.device, frame.format),
            ));
        }
        let mut crop = self.reader_crop.as_mut().filter(|_| crop_visible).map(|(_, _, crop)| crop);
        let crop_source = frame.rt.state.reader.minimap.crop_source();
        let scale = frame.rt.env.scale;
        if self
            .renderer
            .as_ref()
            .is_none_or(|(key, _)| *key != device_key)
        {
            let mut renderer =
                FxRenderer::new(frame.device, frame.format, FxOptions { dither: true });
            renderer.add_format(frame.device, wgpu::TextureFormat::Rgba16Float);
            renderer.set_srgb_blend(frame.srgb_blend());
            warm_card_pipelines(&mut renderer, frame.device, frame.queue);
            self.renderer = Some((device_key, renderer));
        }
        let (_, renderer) = self.renderer.as_mut().expect("renderer was initialized");
        renderer.add_format(frame.device, frame.format);
        renderer.add_format(frame.device, wgpu::TextureFormat::Rgba16Float);
        renderer.set_srgb_blend(frame.srgb_blend());
        renderer.prepare_with_slots(
            frame.device,
            frame.queue,
            &FxFrame {
                viewport: [frame.size.0, frame.size.1],
                scale: 1.0,
                layers: &layers,
                backdrop: None,
                sources: &[],
            },
            &slots,
        );
        let clear = frame.rt.clear_color();
        frame.ui.prepare(
            frame.device,
            frame.queue,
            &mut frame.rt.text.atlas,
            &frame.rt.instances,
            frame.size,
        );
        frame.ui.draw_with_backdrop(
            frame.encoder,
            frame.target,
            clear,
            &mut |mut phase, site: &EffectSite<'_>| {
                if site.mark == READER_MINIMAP_CROP {
                    if let (EffectPhase::Draw(pass), Some(crop), Some(backdrop)) =
                        (phase, crop.as_deref_mut(), site.backdrop)
                    {
                        crop.draw(frame.device, frame.queue, pass, site, backdrop, crop_source, scale);
                    }
                    return;
                }
                if let Some((_, range)) = ranges.iter().find(|(index, _)| *index == site.index) {
                    for layer in range.clone() {
                        match &mut phase {
                            EffectPhase::Backdrop(_) => {
                                if let Some(backdrop) = site.backdrop {
                                    renderer.set_layer_backdrop(frame.device, backdrop, layer);
                                }
                            }
                            EffectPhase::Draw(pass) => {
                                renderer.draw_layer_in(pass, site.format, site.origin, layer);
                            }
                        }
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_effects_are_static_and_do_not_read_the_backdrop() {
        let shape = Shape::rounded(0.0, 0.0, 240.0, 260.0, 12.0);
        for reduced in [false, true] {
            for mark in [GLOW, DITHER, FOOTER_DITHER, READER_NOTE_DITHER] {
                let effect = layer(mark, [0.2, 0.4, 0.6, 0.24], shape, reduced).unwrap();
                assert!(!effect.is_animating());
                assert!(!effect.fx.cost().backdrop);
            }
        }
        let host = GalleryFx::default();
        assert!(!host.animating());
        assert!(!host.draws_own());
    }

    #[test]
    fn theme_colors_keep_exact_srgb_in_effect_payloads() {
        for hex in ["#000000", "#ffffff", "#8cc79b", "#315b49", "#f8f6f2"] {
            let packed = pack_color(rune::color::hex(hex).unwrap());
            assert_eq!(packed as f32 as u32, packed);
            assert_eq!(format!("#{packed:06x}"), hex);
        }
    }

    #[test]
    fn card_effects_pass_clicks_and_settle_for_pointer_and_keyboard_focus() {
        fn view(_: &State, _: &mut rune::Cx<State>) -> El {
            rune::el().w_full().h_full().child(
                rune::el()
                    .key("fx-card")
                    .w(240.0)
                    .h(180.0)
                    .focusable(true)
                    .hover_group()
                    .fill(Color::BLACK)
                    .child(card_glow(Color::WHITE, true))
                    .child(dither_corner(Color::WHITE, Color::BLACK, 12.0))
                    .on_press(|state: &mut State| state.info.open = true),
            )
        }
        for reduced in [false, true] {
            let mut rt = rune::Runtime::new(
                State::default(),
                view,
                (360.0, 240.0),
                rune::Env::new(true, 1.0),
            );
            rt.set_system_reduced_motion(reduced);
            rt.frame(0.0);
            rt.pointer_move(220.0, 20.0); // Inside the dither overlay.
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(!rt.animating, "hover effects must settle");
            rt.pointer_down(220.0, 20.0);
            rt.pointer_up(220.0, 20.0);
            rt.frame(0.0);
            assert!(
                rt.state.info.open,
                "effects must pass clicks to the card"
            );
            rt.pointer_leave();
            rt.update(|_, tx| tx.focus("fx-card", true));
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(!rt.animating, "keyboard-focus effects must settle");
            assert!(
                rt.elements()
                    .iter()
                    .any(|el| el.key.as_deref() == Some("fx-card") && el.focused)
            );
        }
    }

    #[test]
    fn compositor_obeys_card_opacity_focus_and_rounded_clip() {
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        fn view(_: &State, _: &mut rune::Cx<State>) -> El {
            let accent = rune::color::hex("#70a0ff").unwrap();
            let paper = rune::color::hex("#171717").unwrap();
            rune::el()
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .child(
                    rune::el()
                        .key("fx-card")
                        .focusable(true)
                        .hover_group()
                        .on_press(|_: &mut State| {})
                        .absolute(24.0, 24.0)
                        .w(200.0)
                        .h(152.0)
                        .radius(12.0)
                        .clip_rounded(12.0)
                        .fill(paper)
                        .child(card_glow(accent, true))
                        .child(dither_corner(accent, paper, 12.0)),
                )
                // Gallery faces leave clipping to the accent itself.
                .child(
                    rune::el()
                        .absolute(248.0, 24.0)
                        .w(200.0)
                        .h(152.0)
                        .radius(12.0)
                        .fill(paper)
                        .child(dither_corner(accent, paper, 12.0)),
                )
        }
        let width = 472;
        let gpu = Gpu::headless();
        let target = Offscreen::new(&gpu.device, width, 200);
        let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut fx = GalleryFx::default();
        let mut rt = rune::Runtime::new(
            State::default(),
            view,
            (width as f32, 200.0),
            rune::Env::new(true, 1.0),
        );
        // App::compositor enables this for both native and headless hosts.
        rt.track_marks = true;
        rt.frame(0.0);
        let mut snap = |rt: &mut rune::Runtime<State>| {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            fx.render(&mut Frame {
                device: &gpu.device,
                queue: &gpu.queue,
                encoder: &mut encoder,
                target: &target.view,
                format: OFFSCREEN_FORMAT,
                size: (width, 200),
                dt: 0.0,
                update_ms: 0.0,
                rt,
                ui: &mut ui,
            });
            target.copy(&mut encoder);
            gpu.queue.submit([encoder.finish()]);
            let pixels = target.read(&gpu.device);
            let pipeline_count = fx.renderer.as_ref().unwrap().1.built_pipelines();
            (pixels, pipeline_count)
        };
        let (idle, idle_pipelines) = snap(&mut rt);
        rt.pointer_move(110.0, 90.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let (hovered, hover_pipelines) = snap(&mut rt);
        rt.pointer_leave();
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let (unhovered, _) = snap(&mut rt);
        rt.update(|_, tx| tx.focus("fx-card", true));
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let (focused, focus_pipelines) = snap(&mut rt);
        assert_eq!(
            idle_pipelines, 4,
            "warm only Glow and Fill in the two target formats"
        );
        assert_eq!(
            hover_pipelines, idle_pipelines,
            "first hover must not compile shaders"
        );
        assert_eq!(
            focus_pipelines, idle_pipelines,
            "keyboard focus must not compile shaders"
        );
        let pixel = |image: &[u8], x: usize, y: usize| {
            let index = (y * width as usize + x) * 4;
            [image[index], image[index + 1], image[index + 2]]
        };
        // The left rim is outside the dither: any accent here comes from glow.
        let glow_idle = pixel(&idle, 25, 100);
        let glow_hover = pixel(&hovered, 25, 100);
        let glow_focus = pixel(&focused, 25, 100);
        assert_eq!(
            glow_idle[0], glow_idle[2],
            "idle group opacity must suppress glow"
        );
        assert!(
            glow_hover[2] > glow_idle[2],
            "pointer hover must light the rim"
        );
        assert!(
            glow_focus[2] > glow_idle[2],
            "keyboard focus must light the rim"
        );
        assert_eq!(
            pixel(&unhovered, 25, 100),
            glow_idle,
            "leaving must fully cool the rim"
        );
        // Static print is visible at its low idle opacity, and strengthens on hover.
        let tint = |image: &[u8]| -> u64 {
            (30..90)
                .flat_map(|y| (145..215).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let p = pixel(image, x, y);
                    p[2].saturating_sub(p[0]) as u64
                })
                .sum()
        };
        assert!(tint(&idle) > 0, "idle print texture remains visible");
        assert!(
            tint(&hovered) > tint(&idle) * 5 / 4,
            "slot opacity must reach the renderer"
        );
        for image in [&idle, &hovered, &focused] {
            for (x, y) in [(0, 0), (23, 24), (224, 100), (100, 177)] {
                assert_eq!(pixel(image, x, y), [0, 0, 0], "FX must obey the card clip");
            }
        }
        assert_eq!(
            pixel(&idle, 447, 24),
            [0, 0, 0],
            "the accent must leave the top-right corner clear without a parent clip"
        );
    }

    #[test]
    fn small_halo_fades_before_its_opacity_layer_boundary() {
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        fn view(state: &State, _: &mut rune::Cx<State>) -> El {
            let accent = rune::color::hex("#70a0ff").unwrap();
            let fade = if state.info.open { 0.5 } else { 1.0 };
            let halo = card_glow(accent, true);
            rune::el().w_full().h_full().fill(Color::BLACK).child(
                rune::el()
                    .absolute(24.0, 24.0)
                    .w(200.0)
                    .h(152.0)
                    .radius(12.0)
                    .fill(rune::color::hex("#171717").unwrap())
                    // The card and its glow share a transform, but the parent
                    // stays unclipped; only the cover inside it needs a mask.
                    .child(halo.group_opacity(fade, fade)),
            )
        }
        let gpu = Gpu::headless();
        let target = Offscreen::new(&gpu.device, 248, 200);
        let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut fx = GalleryFx::default();
        let mut rt = rune::Runtime::new(
            State::default(),
            view,
            (248.0, 200.0),
            rune::Env::new(true, 1.0),
        );
        rt.track_marks = true;
        rt.frame(0.0);
        assert!(
            rt.instances
                .iter()
                .any(|i| i.params[1] == KIND_EFFECT && i.params[2] == 8.0)
        );
        let mut snap = |rt: &mut rune::Runtime<State>| {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            fx.render(&mut Frame {
                device: &gpu.device,
                queue: &gpu.queue,
                encoder: &mut encoder,
                target: &target.view,
                format: OFFSCREEN_FORMAT,
                size: (248, 200),
                dt: 0.0,
                update_ms: 0.0,
                rt,
                ui: &mut ui,
            });
            target.copy(&mut encoder);
            gpu.queue.submit([encoder.finish()]);
            target.read(&gpu.device)
        };
        let full = snap(&mut rt);
        rt.update(|state, tx| {
            state.info.open = true;
            tx.instant();
        });
        rt.frame(0.0);
        let half = snap(&mut rt);
        let blue = |image: &[u8], x: usize| image[(100 * 248 + x) * 4 + 2];
        let full_edge: Vec<_> = (224..234).map(|x| blue(&full, x)).collect();
        let half_edge: Vec<_> = (224..234).map(|x| blue(&half, x)).collect();
        assert!(full_edge[0] > full_edge[2] && full_edge[2] > full_edge[5]);
        assert!(half_edge[0] > half_edge[2] && half_edge[2] > half_edge[5]);
        for edge in [&full_edge, &half_edge] {
            assert!(
                edge.windows(2).all(|p| p[1] <= p[0].saturating_add(1)),
                "halo must taper, not form another ring: {edge:?}"
            );
            assert!(
                edge[6..].iter().all(|v| *v <= 1),
                "halo must reach black before the 8 pt allocation ends: {edge:?}"
            );
        }
        assert!(
            half_edge[0] < full_edge[0],
            "opacity isolation must preserve the halo's fade"
        );
        assert!(
            full_edge[0] < 80,
            "the accent remains a quiet light, not a broad neon border"
        );
        for x in [232, 233, 234, 235, 240, 247] {
            assert!(
                blue(&full, x) <= 1 && blue(&half, x) <= 1,
                "no light beyond the allocated halo"
            );
        }
    }

    #[test]
    fn footer_shader_draws_across_the_width_with_soft_edges() {
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        fn view(state: &State, _: &mut rune::Cx<State>) -> El {
            rune::el()
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .child(
                    sidebar_footer(
                        rune::color::hex("#70a0ff").unwrap(),
                        Color::BLACK,
                        state.shell.width,
                    )
                    .pin(Some(0.0), None, Some(0.0), Some(0.0)),
                )
        }
        let gpu = Gpu::headless();
        let mut fx = GalleryFx::default();
        for width in [56u32, 184, 280] {
            let mut state = State::default();
            state.shell.width = width as f32;
            let mut rt = rune::Runtime::new(
                state,
                view,
                (width as f32, 240.0),
                rune::Env::new(true, 1.0),
            );
            rt.track_marks = true;
            rt.frame(0.0);
            let target = Offscreen::new(&gpu.device, width, 240);
            let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            fx.render(&mut Frame {
                device: &gpu.device,
                queue: &gpu.queue,
                encoder: &mut encoder,
                target: &target.view,
                format: OFFSCREEN_FORMAT,
                size: (width, 240),
                dt: 0.0,
                update_ms: 0.0,
                rt: &mut rt,
                ui: &mut ui,
            });
            target.copy(&mut encoder);
            gpu.queue.submit([encoder.finish()]);
            let pixels = target.read(&gpu.device);
            let energy = |left: u32, right: u32| {
                let mut sum = 0u64;
                for y in 205..238 {
                    for x in left..right {
                        let offset = ((y * width + x) * 4) as usize;
                        sum += pixels[offset..offset + 3]
                            .iter()
                            .map(|v| u64::from(*v))
                            .sum::<u64>();
                    }
                }
                sum as f64 / f64::from((right - left) * 33)
            };
            let middle = energy(width * 6 / 10, width * 7 / 10);
            let left = energy(0, 3);
            let right = energy(width - 3, width);
            assert!(
                middle > 0.0,
                "footer must draw across the {width}-point width"
            );
            assert!(
                left < middle * 0.5,
                "shader must fade on the left at width {width}: left={left}, middle={middle}"
            );
            assert!(
                right < middle * 0.5,
                "shader must fade on the right at width {width}: right={right}, middle={middle}"
            );
            assert!(!rt.animating, "the footer remains static");
        }
    }

    #[test]
    fn footer_overlay_preserves_controls_and_stays_idle() {
        fn view(_: &State, _: &mut rune::Cx<State>) -> El {
            let accent = rune::color::hex("#70a0ff").unwrap();
            rune::col()
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .child(
                    sidebar_footer(accent, Color::BLACK, 184.0)
                        .pin(Some(0.0), None, Some(0.0), Some(0.0)),
                )
                .child(
                    rune::el()
                        .key("list-control")
                        .w_full()
                        .h(52.0)
                        .focusable(true)
                        .on_press(|state: &mut State| state.connection.busy = true),
                )
                .child(rune::el().grow(1.0))
                .child(
                    rune::text("Settings")
                        .key("settings-control")
                        .w_full()
                        .h(36.0)
                        .on_press(|state: &mut State| state.info.open = true),
                )
        }
        let mut rt = rune::Runtime::new(
            State::default(),
            view,
            (184.0, 240.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        for target in ["settings-control", "list-control"] {
            let (x, y) = rt.find(target).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
        }
        assert!(rt.state.connection.busy && rt.state.info.open);
        rt.pointer_leave();
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert!(!rt.animating);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("sidebar-footer-dither")
                    && (e.opacity - 0.14).abs() < 0.001)
        );
    }
    #[test]
    fn processing_logo_accents_only_the_s_and_keeps_noise_neutral() {
        let data = [0x315b49 as f32, 0xf8f6f2 as f32, 0x6b6b63 as f32, 0.0];
        for reduced in [false, true] {
            let layers = loading_layers(data, [0.0, 0.0, 64.0, 64.0], 1.5, reduced);
            assert_eq!(layers.len(), 50);
            let mut signal_count = 0;
            let mut noise_count = 0;
            for layer in layers {
                assert!(!layer.fx.cost().backdrop);
                let Fx::Fill(fill) = layer.fx else {
                    panic!("logo fill")
                };
                let rune_fx::FillStyle::Dither(fill) = fill.style else {
                    panic!("logo dither")
                };
                if fill.colors == Stops::new(&[rgb(0xf8f6f2), rgb(0x315b49)]) {
                    signal_count += 1;
                } else {
                    assert_eq!(fill.colors, Stops::new(&[rgb(0xf8f6f2), rgb(0x6b6b63)]));
                    noise_count += 1;
                }
            }
            assert_eq!(signal_count, 14, "only S capsules receive the accent");
            assert_eq!(noise_count, 36, "surrounding capsules remain neutral");
        }
    }
    #[test]
    fn loading_shader_changes_pixels_and_stops_after_work_finishes() {
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        fn view(s: &State, _: &mut rune::Cx<State>) -> El {
            rune::el()
                .w_full()
                .h_full()
                .fill(Color::BLACK)
                .children(s.capture.busy.then(|| {
                    loading(
                        rune::color::hex("#45d4b8").unwrap(),
                        Color::WHITE,
                        Color::BLACK,
                    )
                    .absolute(12.0, 12.0)
                }))
        }
        let gpu = Gpu::headless();
        for reduced in [false, true] {
            let target = Offscreen::new(&gpu.device, 48, 48);
            let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
            let mut fx = GalleryFx::default();
            let mut state = State::default();
            state.capture.busy = true;
            let mut rt = rune::Runtime::new(state, view, (48.0, 48.0), rune::Env::new(true, 1.0));
            rt.set_system_reduced_motion(reduced);
            rt.track_marks = true;
            rt.frame(0.0);
            let mut render = |rt: &mut rune::Runtime<State>, fx: &mut GalleryFx| {
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                fx.render(&mut Frame {
                    device: &gpu.device,
                    queue: &gpu.queue,
                    encoder: &mut encoder,
                    target: &target.view,
                    format: OFFSCREEN_FORMAT,
                    size: (48, 48),
                    dt: 0.0,
                    update_ms: 0.0,
                    rt,
                    ui: &mut ui,
                });
                target.copy(&mut encoder);
                gpu.queue.submit([encoder.finish()]);
                target.read(&gpu.device)
            };
            let before = render(&mut rt, &mut fx);
            assert_eq!(fx.animating(), !reduced);
            rt.frame(0.7);
            let after = render(&mut rt, &mut fx);
            assert_eq!(
                before == after,
                reduced,
                "only normal motion changes the shader pixels"
            );
            rt.update(|s, tx| {
                s.capture.busy = false;
                tx.instant();
            });
            rt.frame(0.0);
            render(&mut rt, &mut fx);
            assert!(
                !fx.animating() && !fx.draws_own(),
                "completed imports leave no animation running"
            );
        }
    }
}
