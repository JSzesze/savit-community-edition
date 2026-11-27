//! A flat picture of an already laid-out subtree, including content below a scroll edge.
use super::*;
use crate::render::{KIND_GLYPH, KIND_IMAGE, KIND_RECT, cpu_boot};

impl<S: 'static> Runtime<S> {
    /// Changes when the committed layout or its contents are updated, independent of scrolling.
    pub fn layout_revision(&self) -> u64 {
        self.commit_gen
    }

    /// Paint a small, noninteractive RGBA overview from the committed layout. `source` is in
    /// unscrolled layout points. Text, images and fills reuse the reader's existing layout and
    /// drawing data. For heavily compressed maps the caller can supply its own text density.
    pub fn subtree_thumbnail(
        &mut self,
        key: &str,
        source: [f32; 4],
        size: (u32, u32),
        include_text: bool,
    ) -> Option<Vec<u8>> {
        let root = key_index::scan_first(&self.nodes, key)?;
        let prefix = format!("{}/", self.nodes[root].path);
        let width = size.0 as f32;
        let height = size.1 as f32;
        let scale = self.env.scale;
        let xy = [width / source[2] / scale, height / source[3] / scale];
        let clip = [0.0, 0.0, source[2] * scale, source[3] * scale];
        let target = [0.0, 0.0, width, height];
        let previous = std::mem::take(&mut self.instances);
        let previous_wake = self.loop_wake;
        let mut glyph_count = 0;
        for i in root..self.nodes.len() {
            let node = &self.nodes[i];
            if i != root && !node.path.starts_with(&prefix) {
                continue;
            }
            if self.subtree_exiting(i) || node.input.is_some() || node.is_secure() {
                continue;
            }
            let [left, top, right, bottom] = node.target;
            let rect = [
                (left - source[0]) * scale,
                (top - source[1]) * scale,
                (right - source[0]) * scale,
                (bottom - source[1]) * scale,
            ];
            let raw_size = [right - left, bottom - top];
            let local_clip = intersect(clip, rect);
            if local_clip[2] <= local_clip[0] || local_clip[3] <= local_clip[1] {
                continue;
            }
            let (w, h) = (raw_size[0] * scale, raw_size[1] * scale);
            let radii = node.vis.radii().map(|r| (r * scale).min(w.min(h) * 0.5));
            if node.vis.fill.a > 0.0 {
                let mut fill = rect_inst(
                    [rect[0], rect[1], w, h],
                    node.vis.fill.premul_srgb(1.0),
                    0.0,
                    clip,
                    [0.0; 4],
                );
                fill.radii = radii;
                self.instances.push(fill);
            }
            let node = &self.nodes[i];
            if node.vis.pixels.is_none()
                && node.vis.shape.is_none()
                && (!include_text || (node.text.is_none() && node.vis.icon.is_none()))
            {
                continue;
            }
            self.paint_content(
                i,
                paint_content::LeafBox {
                    r: rect,
                    r_exact: rect,
                    raw_size,
                    radii,
                    sc: 1.0,
                    o: 1.0,
                    draw: 1.0,
                    clip: local_clip,
                    fade: [0.0; 4],
                    group: 0.0,
                    loop_value: None,
                    cover: None,
                    scale_motion: ScaleMotion::Still,
                    rest: 1.0,
                    gliding: false,
                    caret: None,
                },
                &[],
                &[],
                &mut glyph_count,
            );
        }
        let mut projected = std::mem::replace(&mut self.instances, previous);
        self.loop_wake = previous_wake;
        projected.retain(|item| matches!(item.params[1], KIND_RECT | KIND_IMAGE | KIND_GLYPH));
        for item in &mut projected {
            let [x, y, w, h] = item.rect;
            let glyph = item.params[1] == KIND_GLYPH;
            if glyph && item.radii[3] == 0.0 && item.uv[2] == 0.0 {
                // Project the whole mask, including the three texels per LCD pixel.
                item.uv[2] = if item.radii[0] > 0.5 { w * 3.0 } else { w };
                item.uv[3] = h;
            }
            // Keep the ink and pictures from stretching when the rail has extra vertical space.
            let stamp_height = if glyph || item.params[1] == KIND_IMAGE {
                h * xy[0].min(xy[1])
            } else {
                h * xy[1]
            };
            item.rect = [
                x * xy[0],
                (y + h * 0.5) * xy[1] - stamp_height * 0.5,
                w * xy[0],
                stamp_height,
            ];
            item.clip = intersect(
                target,
                [
                    item.clip[0] * xy[0],
                    item.clip[1] * xy[1],
                    item.clip[2] * xy[0],
                    item.clip[3] * xy[1],
                ],
            );
            if !glyph {
                item.radii = item.radii.map(|r| r * xy[0].min(xy[1]));
            }
            if item.params[1] == KIND_RECT {
                item.params[0] *= xy[0].min(xy[1]);
            }
        }
        let scene =
            cpu_boot::Scene::new(&projected, &self.text.atlas, &self.images, size, [0.0; 4]);
        let mut pixels = vec![0; size.0 as usize * size.1 as usize * 4];
        cpu_boot::paint(
            &scene,
            &mut cpu_boot::Target::new(&mut pixels, size.0, size.1),
            1,
        )
        .ok()?;
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            let alpha = u32::from(pixel[3]);
            if alpha > 0 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        Some(pixels)
    }
}
