use super::{LogoId, LogoProps, logo_id, logo_layers};
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectSite, KIND_EFFECT};
use rune_fx::{FxFrame, FxOptions, FxRenderer, FxSlot};
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

/// Mount once on the Rune app. Resolves each visible id to its own props.
/// Last props are retained only while a removed slot is playing its exit transition.
pub struct LogoCompositor<S, F> {
    resolve: F,
    props: HashMap<LogoId, LogoProps>,
    renderer: Option<(DeviceKey, FxRenderer)>,
    animating: bool,
    draws_own: bool,
    state: PhantomData<fn(&S)>,
}
impl<S, F> LogoCompositor<S, F>
where
    F: FnMut(&S, LogoId) -> Option<LogoProps>,
{
    pub fn new(resolve: F) -> Self {
        Self {
            resolve,
            props: HashMap::new(),
            renderer: None,
            animating: false,
            draws_own: false,
            state: PhantomData,
        }
    }
}
impl<S: 'static, F: FnMut(&S, LogoId) -> Option<LogoProps> + 'static> Compositor<S>
    for LogoCompositor<S, F>
{
    fn animating(&self) -> bool {
        self.animating
    }
    fn draws_own(&self) -> bool {
        self.draws_own
    }
    fn render(&mut self, frame: &mut Frame<'_, S>) {
        let reduced = frame.rt.reduced_motion || frame.rt.system_reduced_motion();
        let mut layers = Vec::new();
        let mut slots = Vec::new();
        let mut ranges = Vec::new();
        let mut seen = HashSet::new();
        self.animating = false;
        for (i, instance) in frame.rt.instances.iter().enumerate() {
            let mark = frame.rt.marks.get(i).copied().unwrap_or(0);
            if instance.params[1] != KIND_EFFECT {
                continue;
            }
            let Some(id) = logo_id(mark) else {
                continue;
            };
            seen.insert(id);
            if let Some(props) = (self.resolve)(&frame.rt.state, id) {
                self.props.insert(id, props);
            }
            let Some(props) = self.props.get(&id).copied() else {
                continue;
            };
            let scale = instance.params[3];
            if !props.visible || scale <= 0.0 {
                continue;
            }
            let [x, y, w, h] = instance.rect;
            if w <= 0.0
                || h <= 0.0
                || x + w <= 0.0
                || y + h <= 0.0
                || x >= frame.size.0 as f32
                || y >= frame.size.1 as f32
            {
                continue;
            }
            let start = layers.len();
            layers.extend(logo_layers(
                instance.rect.map(|v| v / scale),
                props,
                frame.rt.t,
                reduced,
            ));
            slots.resize(
                layers.len(),
                FxSlot::default()
                    .scale(scale)
                    .clip(instance.clip, instance.fade),
            );
            ranges.push((i as u32, start..layers.len()));
            self.animating |= props.playback.is_playing() && !props.reduced_motion && !reduced;
        }
        self.props.retain(|id, _| seen.contains(id));
        self.draws_own = !layers.is_empty();
        if !self.draws_own {
            frame.draw_ui();
            return;
        }
        let key = frame.device_key();
        if self.renderer.as_ref().is_none_or(|(old, _)| *old != key) {
            self.renderer = Some((
                key,
                FxRenderer::new(frame.device, frame.format, FxOptions { dither: false }),
            ));
        }
        let renderer = &mut self.renderer.as_mut().unwrap().1;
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
        frame.ui.prepare(
            frame.device,
            frame.queue,
            &mut frame.rt.text.atlas,
            &frame.rt.instances,
            frame.size,
        );
        let clear = frame.rt.clear_color();
        frame.ui.draw_with(
            frame.encoder,
            frame.target,
            clear,
            &mut |pass, site: &EffectSite<'_>| {
                if let Some((_, range)) = ranges.iter().find(|(i, _)| *i == site.index) {
                    for layer in range.clone() {
                        renderer.draw_layer_in(pass, site.format, site.origin, layer);
                    }
                }
            },
        );
    }
}
