//! Position native reader content within the presented Rune viewport.
use crate::State;
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use rune::Runtime;

#[derive(Clone, Copy)]
pub(crate) struct Position {
    pub(crate) full: [f32; 4],
    pub(crate) visible: [f32; 4],
}

impl Position {
    pub(crate) fn reader(runtime: &Runtime<State>, slot: &str, minimum_size: f32) -> Option<Self> {
        let (full, opacity) = runtime.presented(slot)?;
        let (viewport, _) = runtime.presented(&runtime.state.selected_reader_key())?;
        if opacity < 0.99 {
            return None;
        }
        let [x, y, width, height] = full;
        let [vx, vy, vw, vh] = viewport;
        let left = x.max(vx);
        let top = y.max(vy);
        let w = (x + width).min(vx + vw) - left;
        let h = (y + height).min(vy + vh) - top;
        let zoom = runtime.zoom();
        if w <= 0.0 || h <= 0.0 || width * zoom < minimum_size || height * zoom < minimum_size {
            return None;
        }
        // The AppKit child paints above Rune. Hide it while a Rune overlay
        // occupies the same area.
        let dx = (w * 0.25).min(12.0);
        let dy = (h * 0.25).min(12.0);
        let sample = [
            (left + w / 2.0, top + h / 2.0),
            (left + dx, top + dy),
            (left + w - dx, top + dy),
            (left + dx, top + h - dy),
            (left + w - dx, top + h - dy),
        ];
        if sample.iter().any(|&(x, y)| {
            !runtime.element_at(x, y).is_some_and(|hit| {
                hit.key() == Some("reader-panel-border")
                    || hit.path().split('/').any(|key| key == slot)
            })
        }) {
            return None;
        }
        Some(Self {
            full: full.map(|point| point * zoom),
            visible: [left, top, w, h].map(|point| point * zoom),
        })
    }
}

pub(crate) fn appkit_rect(parent: &NSView, [x, y, w, h]: [f32; 4]) -> NSRect {
    let bounds = parent.bounds();
    let y = if parent.isFlipped() {
        y as f64
    } else {
        bounds.size.height - (y + h) as f64
    };
    NSRect::new(
        NSPoint::new(bounds.origin.x + x as f64, bounds.origin.y + y),
        NSSize::new(w as f64, h as f64),
    )
}
