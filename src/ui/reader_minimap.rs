//! A measured document rail. Scroll frames publish paint values, never a second
//! Markdown tree or a rebuild of the reading surface.
use crate::{
    State,
    book_outline::{Anchor, Kind},
    theme::ResolvedTheme,
};
use rune::{Color, Cursor, El, Key, Live, LiveText, Phase, Pixels, ScrollPos, Spring, Tx, col, el, text};
use rune_kit::{
    Placement,
    markdown::{Block, parse_cached},
    popover,
};
use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

pub(crate) fn review_scene(state: &mut State) {
    crate::scenes::library_scene(state);
    let document = &mut state.library.documents[0];
    document.title = "The Reader minimap".into();
    document.source_url = Some(
        "https://github.com/JSzesze/savit-offline/blob/main/fixtures/reader-minimap.md".into(),
    );
    state.insert_source(
        "one".into(),
        "preview".into(),
        include_str!("../../fixtures/reader-minimap.md").into(),
    );
    state.update_source();
    use sha2::Digest;
    let source = &state.reader.sources["one"].1;
    let hash: String = sha2::Sha256::digest(source.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    state.annotations.loaded = true;
    state.annotations.source_ready = true;
    state.annotations.source_hash = hash.clone();
    state.annotations.items = [
        (
            "map-first",
            "Click a position on the minimap to jump straight there.",
            "yellow",
            None,
        ),
        (
            "map-last",
            "Hover over a highlight marker to read a preview of the passage.",
            "blue",
            Some("Preview the passage first, then jump to it when you’re ready to read more."),
        ),
    ]
    .into_iter()
    .map(|(id, quote, color, note)| {
        let start = source.find(quote).unwrap();
        crate::client::Annotation {
            id: id.into(),
            client_id: id.into(),
            source_key: "preview".into(),
            source_hash: hash.clone(),
            anchor: crate::client::AnnotationAnchor {
                start,
                end: start + quote.len(),
                order: start,
                exact: quote.into(),
                quote: quote.into(),
                block_id: "source".into(),
                ..Default::default()
            },
            color: color.into(),
            revision: 1,
            notes: note
                .into_iter()
                .map(|text| crate::client::AnnotationNote {
                    id: "map-note".into(),
                    client_id: "map-note".into(),
                    text: text.into(),
                    revision: 1,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    })
    .collect();
}

const WIDTH: f32 = 28.0;
const MARKER_LANE: f32 = 16.0;
const CHAPTER_HIT_LEFT: f32 = 6.0;
const INSET: f32 = 24.0;
pub(super) const READING_GUTTER: f32 = 56.0;
const FOOTER: f32 = 24.0;
pub(super) const LOUPE_HEIGHT: f32 = 28.0;
const BRACKET_LEFT: f32 = 2.5;
const BRACKET_WIDTH: f32 = 3.0;
const LOUPE_RADIUS: f32 = 7.0;
const LOUPE_WIDTH: f32 = WIDTH - 2.0;
const LOUPE_OPEN_WIDTH: f32 = 48.0;
const BOOK_LOUPE_OPEN_WIDTH: f32 = 38.0;
const LOUPE_RESIZE: Spring = Spring::new(0.24, 0.32);
const INK_INSET: f32 = 4.0;
const INK_WIDTH: f32 = WIDTH - 2.0 * INK_INSET;
const OVERVIEW_INK_SPACING: f32 = 3.5;
const LOUPE_INK_SPACING: f32 = 2.0;
const LABEL_GAP: f32 = 7.0;
const DRAG_PROGRESS_WIDTH: f32 = 34.0;
const DRAG_PROGRESS_HEIGHT: f32 = 16.0;
const CROP_WIDTH: f32 = 72.0;
const MIN_CROP_WIDTH: f32 = 36.0;
const CROP_READER_GAP: f32 = 6.0;
const CROP_INSET: f32 = 4.0;
const MAX_BARS: usize = 1536;

#[derive(Clone)]
enum Part {
    Markdown {
        root: String,
        blocks: Rc<Vec<Block>>,
    },
    Block {
        key: String,
        label: String,
    },
}
#[derive(Clone)]
struct Span {
    top: f32,
    height: f32,
    heading: Option<String>,
}
#[derive(Clone)]
struct Region {
    name: &'static str,
    top: f32,
    bottom: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct InkLine {
    rect: [f32; 4],
    heading: bool,
    filler: bool,
}
impl InkLine {
    fn priority(self) -> u8 {
        u8::from(self.heading) * 2 + u8::from(!self.filler)
    }
}

/// Thin the busiest parts of the projection while leaving kept marks in place.
/// A heading can replace nearby body ink, and real lines win over filler.
fn spaced_ink(lines: &[InkLine], spacing: f32) -> Vec<InkLine> {
    let mut spaced: Vec<InkLine> = Vec::new();
    for &line in lines {
        match spaced.last_mut() {
            Some(last) if line.rect[1] - last.rect[1] < spacing => {
                if line.priority() > last.priority() {
                    *last = line;
                }
            }
            _ => spaced.push(line),
        }
    }
    spaced
}
#[derive(Default)]
struct Ink {
    lines: Vec<InkLine>,
    height: f32,
    color: Color,
    pixels: Pixels,
    focused: Pixels,
}
impl Ink {
    fn update(&mut self, lines: Vec<InkLine>, height: f32, color: Color) {
        if self.height == height && self.color == color && self.lines == lines {
            return;
        }
        Self::rasterize(
            &self.pixels,
            &spaced_ink(&lines, OVERVIEW_INK_SPACING),
            height,
            color,
            WIDTH,
            [0.48, 0.24, 0.13],
        );
        Self::rasterize(
            &self.focused,
            &spaced_ink(&lines, LOUPE_INK_SPACING),
            height,
            color,
            LOUPE_OPEN_WIDTH,
            [0.82, 0.54, 0.28],
        );
        self.height = height;
        self.color = color;
        self.lines = lines;
    }

    fn rasterize(
        texture: &Pixels,
        lines: &[InkLine],
        height: f32,
        color: Color,
        width: f32,
        [heading, body, filler]: [f32; 3],
    ) {
        const SCALE: f32 = 2.0;
        let w = (width * SCALE) as usize;
        let h = (height * SCALE).ceil() as usize;
        let zoom = (width - 2.0 * INK_INSET) / INK_WIDTH;
        let rgb = [color.r, color.g, color.b]
            .map(|channel| (rune::color::srgb_encode(channel) * 255.0).round() as u8);
        let mut pixels = vec![0; w * h * 4];
        for line in lines {
            let [left, y, width, height] = line.rect;
            let x = (INK_INSET + (left - INK_INSET) * zoom) * SCALE;
            let (y, width, height) = (y * SCALE, width * zoom * SCALE, height * SCALE);
            let alpha = if line.heading {
                heading
            } else if line.filler {
                filler
            } else {
                body
            };
            for py in y.floor() as usize..((y + height).ceil() as usize).min(h) {
                for px in x.floor() as usize..((x + width).ceil() as usize).min(w) {
                    let coverage = |start: f32, end: f32, p: usize| {
                        (end.min(p as f32 + 1.0) - start.max(p as f32)).max(0.0)
                    };
                    let opacity =
                        (alpha * coverage(x, x + width, px) * coverage(y, y + height, py) * 255.0)
                            .round() as u8;
                    let at = (py * w + px) * 4;
                    pixels[at..at + 3].copy_from_slice(&rgb);
                    pixels[at + 3] = pixels[at + 3].max(opacity);
                }
            }
        }
        texture.set(w as u32, h as u32, pixels);
    }
}
#[derive(Clone)]
struct ChapterMark {
    anchor: Anchor,
    top: f32,
}
#[derive(Default)]
struct Model {
    context: String,
    parts: Vec<Part>,
    spans: Vec<Span>,
    regions: Vec<Region>,
    chapters: Vec<ChapterMark>,
    content: Option<[f32; 2]>,
    total: f32,
    viewport: f32,
    maximum: f32,
    offset: f32,
    track: f32,
    crop_origin: [f32; 2],
    crop_column_width: f32,
    crop_width: f32,
    overview: Option<([f32; 4], f32)>,
    drag_start: f32,
    drag_y: f32,
    drag_bracket: bool,
    dragging: bool,
    drag_expanded: bool,
    loupe_hovered: bool,
    preview: Option<String>,
}
impl Model {
    fn label_left(&self) -> f32 {
        loupe_open_edge(!self.chapters.is_empty()) + LABEL_GAP
    }
}

fn expanded_loupe_width(has_chapters: bool) -> f32 {
    if has_chapters {
        BOOK_LOUPE_OPEN_WIDTH
    } else {
        LOUPE_OPEN_WIDTH
    }
}

fn loupe_open_edge(has_chapters: bool) -> f32 {
    MARKER_LANE + (WIDTH + expanded_loupe_width(has_chapters)) * 0.5
}

fn loupe_open_left(has_chapters: bool) -> f32 {
    MARKER_LANE + (WIDTH - expanded_loupe_width(has_chapters)) * 0.5
}
#[derive(Clone)]
pub(crate) struct Minimap {
    model: Rc<RefCell<Model>>,
    ink: Rc<RefCell<Ink>>,
    overview_pixels: Pixels,
    overview_ink: Live<f32>,
    window: Live<[f32; 4]>,
    viewport_bracket: Live<[f32; 4]>,
    loupe_offset: Live<[f32; 2]>,
    loupe_ink_rect: Live<[f32; 4]>,
    loupe_ink_offset: Live<[f32; 2]>,
    lens_opacity: Live<f32>,
    crop_source: Live<[f32; 4]>,
    crop_opacity: Live<f32>,
    glass_opacity: Live<f32>,
    grip: Live<[f32; 4]>,
    drag_progress_rect: Live<[f32; 4]>,
    drag_opacity: Live<f32>,
    active_chapter: Live<[f32; 4]>,
    progress: LiveText,
    hint: LiveText,
    hint_rect: Live<[f32; 4]>,
    hint_opacity: Live<f32>,
}
impl Default for Minimap {
    fn default() -> Self {
        Self {
            model: Rc::new(RefCell::new(Model::default())),
            ink: Rc::new(RefCell::new(Ink::default())),
            overview_pixels: Pixels::new(),
            overview_ink: Live::new(1.0),
            window: Live::new([0.0; 4]),
            viewport_bracket: Live::new([0.0; 4]),
            loupe_offset: Live::new([0.0; 2]),
            loupe_ink_rect: Live::new([0.0; 4]),
            loupe_ink_offset: Live::new([0.0; 2]),
            lens_opacity: Live::new(0.0),
            crop_source: Live::new([0.0; 4]),
            crop_opacity: Live::new(0.0),
            glass_opacity: Live::new(1.0),
            grip: Live::new([0.0; 4]),
            drag_progress_rect: Live::new([0.0; 4]),
            drag_opacity: Live::new(0.0),
            active_chapter: Live::new([0.0; 4]),
            progress: LiveText::new("0%"),
            hint: LiveText::new(""),
            hint_rect: Live::new([0.0; 4]),
            hint_opacity: Live::new(0.0),
        }
    }
}

#[derive(Default)]
struct ViewportGeometry {
    range: [f32; 2],
    loupe: [f32; 2],
}

fn viewport_geometry(offset: f32, maximum: f32, viewport: f32, track: f32) -> ViewportGeometry {
    if !track.is_finite() || track <= 0.0 {
        return ViewportGeometry::default();
    }
    let total = (maximum + viewport).max(1.0);
    let range_height = (viewport / total * track).clamp(0.0, track);
    let loupe_height = LOUPE_HEIGHT.min(track);
    let fraction = if maximum > 0.0 {
        (offset / maximum).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ViewportGeometry {
        range: [fraction * (track - range_height), range_height],
        loupe: [fraction * (track - loupe_height), loupe_height],
    }
}

/// The body alone owns reading progress. Header, controls, related links and
/// bottom padding cannot change the denominator. Finish when its end is visible.
fn content_percent(offset: f32, viewport: f32, bounds: Option<[f32; 2]>) -> f32 {
    let Some([start, end]) = bounds.filter(|[start, end]| end > start) else {
        return 0.0;
    };
    let finish = (end - viewport).max(start);
    if offset + viewport >= end - 0.5 {
        return 100.0;
    }
    if finish <= start || offset <= start {
        return 0.0;
    }
    ((offset - start) / (finish - start) * 100.0).clamp(0.0, 100.0)
}
impl Minimap {
    pub(crate) fn overview(&self) -> Option<([f32; 4], (u32, u32), bool)> {
        let (source, track) = self.model.borrow().overview?;
        let size = ((INK_WIDTH * 4.0) as u32, (track * 4.0).ceil() as u32);
        let include_text = (track / source[3]) * 20.0 >= 0.8;
        Some((source, size, include_text))
    }

    pub(crate) fn set_overview(&self, size: (u32, u32), pixels: Vec<u8>, include_text: bool) {
        self.overview_pixels.set(size.0, size.1, pixels);
        self.overview_ink.snap(if include_text { 0.0 } else { 1.0 });
    }

    pub(crate) fn clear_overview(&self) {
        self.overview_pixels.set(0, 0, Vec::new());
        self.overview_ink.snap(1.0);
    }

    pub(crate) fn crop_source(&self) -> [f32; 4] {
        self.crop_source.get()
    }

    #[cfg(test)]
    pub(super) fn ink_rects(&self) -> Vec<[f32; 4]> {
        spaced_ink(&self.ink.borrow().lines, OVERVIEW_INK_SPACING)
            .into_iter()
            .map(|line| line.rect)
            .collect()
    }

    pub(super) fn begin(&self, context: &str) {
        let mut model = self.model.borrow_mut();
        if model.context != context {
            *model = Model {
                context: context.into(),
                ..Default::default()
            };
            self.window.snap([0.0; 4]);
            self.viewport_bracket.snap([0.0; 4]);
            self.lens_opacity.snap(0.0);
            self.crop_opacity.snap(0.0);
            self.glass_opacity.snap(1.0);
            self.drag_opacity.snap(0.0);
            self.active_chapter.snap([0.0; 4]);
            self.progress.set("0%");
            self.hint_opacity.snap(0.0);
            self.clear_overview();
        }
        model.overview = None;
        model.parts.clear();
    }
    pub(super) fn markdown(&self, root: &str, source: &str) {
        self.model.borrow_mut().parts.push(Part::Markdown {
            root: root.into(),
            blocks: parse_cached(source),
        });
    }
    pub(super) fn block(&self, key: &str, label: &str) {
        self.model.borrow_mut().parts.push(Part::Block {
            key: key.into(),
            label: label.into(),
        });
    }
    pub(super) fn follow(&self, context: &str, position: ScrollPos) {
        let mut model = self.model.borrow_mut();
        if model.context != context {
            return;
        }
        model.offset = position.offset[1];
        model.maximum = position.max[1];
        model.viewport = position.viewport[1];
        model.total = (model.maximum + model.viewport).max(1.0);
        self.publish(&model);
    }
    fn publish_loupe(&self, model: &Model) {
        let geometry = viewport_geometry(model.offset, model.maximum, model.viewport, model.track);
        let [y, height] = geometry.loupe;
        let center = MARKER_LANE + WIDTH * 0.5;
        let expanded = model.loupe_hovered || model.drag_expanded;
        let has_chapters = !model.chapters.is_empty();
        let show_crop = expanded
            && model.preview.is_none()
            && model.crop_width >= MIN_CROP_WIDTH
            && model.track > 0.0;
        let ink_width = if expanded {
            expanded_loupe_width(has_chapters)
        } else {
            LOUPE_WIDTH
        };
        let rect = if show_crop {
            [loupe_open_left(has_chapters), 0.0, model.crop_width, height]
        } else {
            [center - ink_width * 0.5, 0.0, ink_width, height]
        };
        let ink_rect = [0.0, 0.0, ink_width, model.track];
        // Width springs while vertical tracking stays immediate.
        if self.window.get()[3] != height || self.loupe_ink_rect.get()[3] != model.track {
            self.window.snap(rect);
            self.loupe_ink_rect.snap(ink_rect);
        } else {
            self.window.set(rect);
            self.loupe_ink_rect.set(ink_rect);
        }
        self.loupe_offset.snap([0.0, y]);
        self.loupe_ink_offset.snap([0.0, -y]);
        if show_crop {
            self.lens_opacity.snap(0.0);
        } else if expanded {
            self.lens_opacity.snap(1.0);
        } else if self.lens_opacity.get() > 0.0 {
            // Keep the backdrop while the displayed width eases the refraction out.
            self.lens_opacity.pulse(1.0, 0.0, Duration::from_secs_f32(LOUPE_RESIZE.duration));
        }
        self.grip.snap([center - 5.0, y + (height - 4.0).max(0.0), 10.0, 1.5]);
        self.publish_crop(model, y, height, show_crop);
    }
    fn publish_crop(&self, model: &Model, y: f32, height: f32, show: bool) {
        let edge = super::reader::EDGE_FADE;
        if show {
            let [left, top] = model.crop_origin;
            let inner_width = model.crop_width - 2.0 * CROP_INSET;
            let inner_height = height - 2.0 * CROP_INSET;
            let visible_height = model.viewport - 2.0 * edge;
            let source_height =
                (inner_height * model.crop_column_width / inner_width).min(visible_height);
            let focus = y + height * 0.5;
            let focus_in_view = focus / model.track * model.total - model.offset;
            let source_y = (focus_in_view - source_height * 0.5)
                .clamp(edge, edge + (visible_height - source_height));
            self.crop_source.snap([
                left,
                top + source_y,
                model.crop_column_width,
                source_height,
            ]);
            self.hint_opacity.snap(0.0);
        }
        self.crop_opacity.snap(if show { 1.0 } else { 0.0 });
        self.glass_opacity.snap(if show { 0.0 } else { 1.0 });
        if model.dragging {
            let progress_top = if !show {
                model.drag_y - DRAG_PROGRESS_HEIGHT * 0.5
            } else if y >= DRAG_PROGRESS_HEIGHT + 4.0 {
                y - DRAG_PROGRESS_HEIGHT - 4.0
            } else {
                y + height + 4.0
            };
            self.drag_progress_rect.snap([
                model.label_left(),
                progress_top.clamp(0.0, (model.track - DRAG_PROGRESS_HEIGHT).max(0.0)),
                DRAG_PROGRESS_WIDTH,
                DRAG_PROGRESS_HEIGHT,
            ]);
        }
    }
    fn publish(&self, model: &Model) {
        self.publish_loupe(model);
        let geometry = viewport_geometry(model.offset, model.maximum, model.viewport, model.track);
        let [top, height] = geometry.range;
        // Ranges smaller than the stroke render as a single tick.
        let height = height.max(1.0).min(model.track);
        self.viewport_bracket.snap([
            BRACKET_LEFT,
            top.min(model.track - height),
            BRACKET_WIDTH,
            height,
        ]);
        let percent = content_percent(model.offset, model.viewport, model.content);
        self.progress.set(format!("{percent:.0}%"));
        let active = model
            .chapters
            .iter()
            .rfind(|mark| mark.top <= model.offset + super::reader::EDGE_FADE + 1.0);
        self.active_chapter.snap(active.map_or([0.0; 4], |mark| {
            [
                CHAPTER_HIT_LEFT,
                (mark.top / model.total * model.track - 1.5).max(0.0),
                4.5,
                3.0,
            ]
        }));
    }
    fn track(&self, context: &str, height: f32) {
        let mut model = self.model.borrow_mut();
        if model.context != context {
            return;
        }
        model.track = height.max(0.0);
        self.publish(&model);
    }
    fn hover_loupe(&self, context: &str, inside: bool) {
        let mut model = self.model.borrow_mut();
        if model.context == context && model.loupe_hovered != inside {
            model.loupe_hovered = inside;
            self.publish_loupe(&model);
        }
    }
    fn hover(&self, y: f32) {
        let model = self.model.borrow();
        if model.preview.is_some() || model.dragging {
            self.hint_opacity.snap(0.0);
            return;
        }
        if model.track <= 0.0 {
            return;
        }
        let position = (y / model.track).clamp(0.0, 1.0) * model.total;
        let region = model
            .regions
            .iter()
            .find(|r| position >= r.top && position < r.bottom);
        let chapter = (!model.chapters.is_empty() && region.is_some_and(|r| r.name != "Links"))
            .then(|| {
                model
                    .chapters
                    .iter()
                    .find(|mark| (mark.top / model.total * model.track - y).abs() <= 3.0)
                    .or_else(|| model.chapters.iter().rfind(|mark| mark.top <= position))
            })
            .flatten();
        if let Some(chapter) = chapter {
            self.show_hint(&chapter_label(&chapter.anchor), y, model.track);
            return;
        }
        let heading = model
            .spans
            .iter()
            .filter(|span| span.top <= position && region.is_some_and(|r| span.top >= r.top))
            .filter_map(|span| span.heading.as_deref())
            .next_back()
            .unwrap_or("");
        let section = region.map_or("Page", |r| r.name);
        let label = if section == "Content" && !heading.is_empty() {
            format!("{section} · {heading}")
        } else {
            section.to_owned()
        };
        self.show_hint(&label, y, model.track);
    }
    fn show_hint(&self, label: &str, y: f32, height: f32) {
        let model = self.model.borrow();
        if model.preview.is_some() || model.dragging {
            return;
        }
        self.hint.set(label);
        self.hint_rect.snap([
            model.label_left(),
            (y - 14.0).clamp(0.0, (height - 32.0).max(0.0)),
            224.0,
            32.0,
        ]);
        self.hint_opacity.snap(if self.crop_opacity.get() > 0.0 { 0.0 } else { 1.0 });
    }
    fn jump_to_highlight(&self, anchor: &str, tx: &mut Tx) {
        self.preview(None);
        tx.scroll_key_to(anchor, super::reader::EDGE_FADE);
        tx.instant();
    }
    fn seek(&self, key: &str, offset: f32, tx: &mut Tx) {
        let maximum = self.model.borrow().maximum;
        let changed = self.preview(None);
        tx.scroll_to_instant(key, 0.0, offset.clamp(0.0, maximum.max(0.0)));
        if !changed {
            tx.live_only();
        }
    }
    fn preview(&self, id: Option<&str>) -> bool {
        let mut model = self.model.borrow_mut();
        if id.is_some() && model.dragging {
            return false;
        }
        if model.preview.as_deref() == id {
            return false;
        }
        model.preview = id.map(str::to_owned);
        self.hint_opacity.snap(0.0);
        self.publish_loupe(&model);
        true
    }
    fn drag_marker(
        &self,
        key: &str,
        drag: &mut rune::Drag,
        origin: [f32; 2],
        width: f32,
        tx: &mut Tx,
    ) {
        let mut rail_drag = *drag;
        rail_drag.x += origin[0];
        rail_drag.y += origin[1];
        rail_drag.start_x += origin[0];
        rail_drag.start_y += origin[1];
        rail_drag.w = width;
        rail_drag.h = self.model.borrow().track;
        self.drag(key, &mut rail_drag, true, tx);
        drag.data = rail_drag.data;
    }
    fn drag(&self, key: &str, drag: &mut rune::Drag, marker: bool, tx: &mut Tx) {
        // Marker presses wait for click slop so a click jumps directly to
        // the passage, while a drag still starts the regular scrubber.
        if marker && drag.phase == Phase::Down {
            drag.data = f32::NAN;
        }
        if marker && drag.data.is_nan()
            && (drag.phase != Phase::Move || drag.dx.hypot(drag.dy) < 4.0)
        {
            tx.live_only();
            return;
        }
        let mut model = self.model.borrow_mut();
        if drag.phase == Phase::Up {
            model.dragging = false;
            model.drag_expanded = false;
            self.publish_loupe(&model);
            self.drag_opacity.snap(0.0);
        }
        if model.maximum <= 0.0 || model.track <= 0.0 {
            return;
        }
        let geometry = viewport_geometry(model.offset, model.maximum, model.viewport, model.track);
        let loupe_travel = (model.track - geometry.loupe[1]).max(1.0);
        if drag.phase == Phase::Down || drag.data.is_nan() {
            model.dragging = true;
            self.drag_opacity.snap(1.0);
            self.hint_opacity.snap(0.0);
            model.drag_start = model.offset;
            let contains = |[top, height]: [f32; 2]| (top..=top + height).contains(&drag.start_y);
            let [left, _, width, _] = self.window.get();
            let inside_loupe =
                (left..=left + width).contains(&drag.start_x) && contains(geometry.loupe);
            model.drag_bracket = drag.start_x <= BRACKET_LEFT + BRACKET_WIDTH
                && contains(geometry.range);
            model.drag_expanded = !model.drag_bracket && !inside_loupe;
            // Keep the unclamped target so dragging inward from an edge stays aligned.
            drag.data = if model.drag_expanded {
                (drag.start_y - geometry.loupe[1] * 0.5) / loupe_travel * model.maximum
            } else {
                model.offset
            };
        }
        let target = match drag.phase {
            Phase::Down => drag.data,
            Phase::Move => {
                model.drag_expanded |= drag.dy.abs() >= 2.0;
                // Both targets keep their original grab point under the pointer.
                let travel = if model.drag_bracket {
                    (model.track - geometry.range[1]).max(1.0)
                } else {
                    loupe_travel
                };
                drag.data + drag.dy / travel * model.maximum
            }
            Phase::Up => {
                if drag.cancelled() {
                    model.drag_start
                } else {
                    drop(model);
                    if (0.0..=drag.w).contains(&drag.x) && (0.0..=drag.h).contains(&drag.y) {
                        self.hover(drag.y);
                    }
                    tx.live_only();
                    return;
                }
            }
        };
        if model.dragging {
            model.drag_y = drag.y;
            self.publish_loupe(&model);
        }
        drop(model);
        self.seek(key, target, tx);
    }
}

fn span(key: &str, origin: f32, heading: Option<String>) -> Option<Span> {
    let rect = rune::memo::layout(key)?;
    Some(Span {
        top: (rect[1] - origin).max(0.0),
        height: rect[3],
        heading,
    })
}
/// Project the real shaped line boxes, preserving indents, ragged ends and
/// paragraph/section whitespace. Only subpixel-overlapping rows are coalesced.
fn ink_lines(
    lines: &[[f32; 4]],
    article: [f32; 4],
    origin: f32,
    total: f32,
    height: f32,
    spans: &[Span],
) -> Vec<InkLine> {
    let rows = ((height * 2.0).ceil() as usize).clamp(1, MAX_BARS);
    let mut bins: Vec<Option<InkLine>> = vec![None; rows];
    let headings: Vec<_> = spans.iter().filter(|span| span.heading.is_some()).collect();
    let k = height / total.max(1.0);
    let x_scale = INK_WIDTH / article[2].max(1.0);
    let mut marks: Vec<_> = lines.iter().map(|r| (*r, false)).collect();
    for pair in lines.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let top = a[1] - origin;
        let next = b[1] - origin;
        // Light texture belongs inside a paragraph, never across its margins,
        // a heading gap, list items, or the Header/Content/Links boundaries.
        if (b[1] - a[1]) * k > 4.5
            && spans
                .iter()
                .any(|s| s.heading.is_none() && top >= s.top - 0.5 && next < s.top + s.height)
        {
            let steps = (((b[1] - a[1]) * k / 3.0).ceil() as usize).min(32);
            for step in 1..steps {
                let t = step as f32 / steps as f32;
                marks.push((
                    [
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        a[2] + (b[2] - a[2]) * t,
                        a[3],
                    ],
                    true,
                ));
            }
        }
    }
    for ([x, y, w, h], filler) in marks {
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let top = (y - origin).max(0.0);
        let mapped_y = (top + h * 0.18) * k;
        let index = ((mapped_y / height.max(1.0) * rows as f32) as usize).min(rows - 1);
        let left = INK_INSET + ((x - article[0]) * x_scale).clamp(0.0, INK_WIDTH - 1.0);
        let right = (left + w * x_scale).clamp(left + 0.5, WIDTH - INK_INSET);
        let heading = headings
            .iter()
            .any(|s| top >= s.top - 0.5 && top < s.top + s.height);
        let line = InkLine {
            rect: [
                left,
                mapped_y,
                right - left,
                if heading { 1.0 } else { 0.65 },
            ],
            heading,
            filler,
        };
        match &mut bins[index] {
            Some(old) => {
                let right = (old.rect[0] + old.rect[2]).max(right);
                old.rect[0] = old.rect[0].min(left);
                old.rect[2] = right - old.rect[0];
                old.heading |= heading;
                old.filler &= filler;
            }
            slot => *slot = Some(line),
        }
    }
    bins.into_iter().flatten().collect()
}

fn chapter_label(anchor: &Anchor) -> String {
    format!("{} · PDF page {}", anchor.title, anchor.page)
}

fn loupe(map: &Minimap, ink: &Ink, height: f32, theme: &ResolvedTheme) -> El {
    let dark = theme.kit.dark;
    let paper = theme.colors.reader_bg;
    let pigment = theme.colors.reader_text;
    let tint = paper.mix(pigment, if dark { 0.026 } else { 0.055 });
    let sheen = if dark {
        pigment.alpha(0.07)
    } else {
        paper.alpha(0.77)
    };
    el().key("reader-minimap-window")
        .absolute(0.0, 0.0)
        .live_rect(map.window.smooth(LOUPE_RESIZE))
        .live_offset(&map.loupe_offset)
        .live_opacity(&map.glass_opacity)
        .radius(LOUPE_RADIUS)
        .clip_rounded(LOUPE_RADIUS)
        .backdrop_blur(1.1)
        .shadow(1.0, 4.0, theme.surface.shadow)
        .fill(tint.alpha(0.84))
        .linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [
                (0.0, sheen),
                (0.23, Color::TRANSPARENT),
                (0.76, Color::TRANSPARENT),
                (1.0, pigment.alpha(if dark { 0.04 } else { 0.095 })),
            ],
        )
        .inert()
        .a11y_hidden()
        .child(
            // Keep the sharper ink registered to the rail while its clip moves.
            el().key("reader-minimap-loupe-ink")
                .absolute(0.0, 0.0)
                .size(LOUPE_WIDTH, height)
                .live_rect(map.loupe_ink_rect.smooth(LOUPE_RESIZE))
                .live_offset(&map.loupe_ink_offset)
                .live_opacity(&map.overview_ink)
                .pixels(&ink.focused),
        )
        .child(
            el().key("reader-minimap-loupe-overview")
                .absolute(INK_INSET - 1.0, 0.0)
                .size(INK_WIDTH, height)
                .live_offset(&map.loupe_ink_offset)
                .pixels(&map.overview_pixels),
        )
}

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    context: &str,
    overlays: &mut Vec<El>,
) -> Option<El> {
    let viewport = rune::memo::layout(&state.selected_reader_key())?;
    let flow = rune::memo::layout("source-flow")?;
    let total = flow[3].max(viewport[3]);
    if total <= viewport[3] * 1.25 || viewport[3] < 160.0 {
        return None;
    }
    let map = &state.reader.minimap;
    let parts = map.model.borrow().parts.clone();
    let body_bounds = parts
        .iter()
        .filter_map(|part| {
            let key = match part {
                Part::Markdown { root, .. } => root,
                Part::Block { key, .. } => key,
            };
            rune::memo::layout(key)
        })
        .map(|r| {
            [
                (r[1] - viewport[1]).max(0.0),
                (r[1] + r[3] - viewport[1]).max(0.0),
            ]
        })
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
        .or_else(|| {
            (state.recording_document_selected() && state.ai.view == crate::ai::AiView::Source)
                .then(|| rune::memo::layout("recording-content"))
                .flatten()
                .map(|r| {
                    [
                        (r[1] - viewport[1]).max(0.0),
                        (r[1] + r[3] - viewport[1]).max(0.0),
                    ]
                })
        });
    let mut spans = Vec::new();
    let mut surfaces = Vec::new();
    if let Some(rect) = rune::memo::layout("source-cover-slot") {
        surfaces.push(("cover".to_owned(), rect));
    }
    if let Some(document) = state
        .reader
        .selected
        .as_ref()
        .and_then(|id| state.library.document(id))
        && let Some(title) = span("source-title", viewport[1], Some(document.title.clone()))
    {
        spans.push(title);
    }
    for part in parts {
        match part {
            Part::Markdown { root, blocks } => {
                for (index, block) in blocks.iter().enumerate() {
                    let heading = match block {
                        Block::Heading(_, inline) => Some(inline.text.clone()),
                        _ => None,
                    };
                    let key = format!("{root}/b{index}");
                    if matches!(
                        block,
                        Block::Image { .. }
                            | Block::Code(_)
                            | Block::Diff(_)
                            | Block::Mermaid(_)
                            | Block::Table(_)
                    ) {
                        if let Some(rect) = rune::memo::layout(&key) {
                            surfaces.push((key.clone(), rect));
                        }
                    }
                    if heading.is_none() && !matches!(block, Block::Para(_)) {
                        continue;
                    }
                    if let Some(block) = span(&key, viewport[1], heading) {
                        spans.push(block);
                    }
                }
            }
            Part::Block { key, label } => {
                if let Some(block) = span(&key, viewport[1], (!label.is_empty()).then_some(label)) {
                    spans.push(block);
                }
            }
        }
    }
    spans.sort_by(|a, b| a.top.total_cmp(&b.top));
    let height = (viewport[3] - 2.0 * INSET - FOOTER).max(1.0);
    let article = rune::memo::layout("source-article")?;
    let content = rune::memo::layout("document-content")?;
    let links = rune::memo::layout("related-links");
    let content_top = (content[1] - viewport[1]).max(0.0);
    let content_end = links.map_or(article[1] + article[3], |r| r[1]) - viewport[1];
    let chapters: Vec<ChapterMark> =
        if state.ai.view == crate::ai::AiView::Source && !state.ai.show_cleaned {
            state
                .reader
                .book_anchors
                .iter()
                .filter_map(|anchor| {
                    let rect = rune::memo::layout(&format!("source-markdown/b{}", anchor.block))?;
                    Some(ChapterMark {
                        anchor: anchor.clone(),
                        top: (rect[1] - viewport[1]).max(0.0),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
    let lane = MARKER_LANE;
    let ink_left = ((article[0] - viewport[0] - WIDTH) * 0.5).max(lane - 2.0);
    let rail_left = ink_left - lane;
    let available = article[0] - viewport[0] - rail_left;
    let open_edge = loupe_open_edge(!chapters.is_empty());
    let rail_width = (open_edge + 2.0)
        .min(available - 2.0)
        .max(WIDTH + lane);
    let show_drag_progress = open_edge + LABEL_GAP + DRAG_PROGRESS_WIDTH <= available;
    let front = chapters.iter().find(|mark| mark.anchor.kind == Kind::Front);
    let first = chapters
        .iter()
        .find(|mark| mark.anchor.kind == Kind::Chapter);
    let back = chapters.iter().find(|mark| mark.anchor.kind == Kind::Back);
    let mut regions = vec![Region {
        name: "Header",
        top: 0.0,
        bottom: content_top,
    }];
    if let (Some(front), Some(first)) = (front, first) {
        regions.push(Region {
            name: "Front Matter",
            top: front.top,
            bottom: first.top,
        });
    }
    regions.push(Region {
        name: "Content",
        top: first.map_or(content_top, |mark| mark.top),
        bottom: back.map_or(content_end, |mark| mark.top),
    });
    if let Some(back) = back {
        regions.push(Region {
            name: "Back Matter",
            top: back.top,
            bottom: content_end,
        });
    }
    if let Some(links) = links {
        regions.push(Region {
            name: "Links",
            top: content_end,
            bottom: links[1] + links[3] - viewport[1],
        });
    }
    let mut rail = el().key("reader-minimap-track").w(rail_width).grow(1.0).min_h(0.0).cursor(Cursor::Grab).focusable(true)
        .role("group").label("Document minimap").description("The bracket marks the visible page range. Click or drag to navigate. Arrow keys move, Page Up and Page Down page, Home and End reach the ends.")
        .focus_ring(2.0, 2.0, theme.colors.focus).radius(4.0);
    for region in &regions {
        let y = region.top / total * height;
        let h = (region.bottom - region.top).max(0.0) / total * height;
        let color = if region.name == "Links" {
            theme.colors.accent
        } else {
            theme.colors.text
        };
        rail = rail.child(
            el().key(format!("minimap-region-{}", region.name.to_lowercase()))
                .absolute(lane + 1.0, y)
                .size(24.0, h)
                .radius(1.0)
                .fill(color.alpha(if region.name == "Content" { 0.0 } else { 0.023 }))
                .inert()
                .a11y_hidden(),
        );
        if region.name != "Header" {
            rail = rail.child(
                el().key(format!("minimap-boundary-{}", region.name.to_lowercase()))
                    .absolute(lane + 3.0, y)
                    .size(22.0, 0.75)
                    .fill(color.alpha(0.24))
                    .inert()
                    .a11y_hidden(),
            );
        }
    }
    for (key, rect) in surfaces {
        rail = rail.child(
            el().key(format!("minimap-surface-{key}"))
                .absolute(
                    lane + 4.0 + ((rect[0] - article[0]) / article[2] * 20.0).max(0.0),
                    (rect[1] - viewport[1]).max(0.0) / total * height,
                )
                .size(
                    (rect[2] / article[2] * 20.0).clamp(1.0, 20.0),
                    (rect[3] / total * height).max(1.0),
                )
                .radius(1.0)
                .fill(theme.colors.text.alpha(0.055))
                .live_opacity(&map.overview_ink)
                .inert()
                .a11y_hidden(),
        );
    }
    let lines = rune::memo::text_line_boxes("source-article");
    let mut ink = map.ink.borrow_mut();
    ink.update(
        ink_lines(&lines, article, viewport[1], total, height, &spans),
        height,
        theme.colors.text,
    );
    let loupe_hover = map.clone();
    let loupe_context = context.to_owned();
    rail = rail
        .child(
            el().key("minimap-ink")
                .absolute(lane, 0.0)
                .size(WIDTH, height)
                .pixels(&ink.pixels)
                .live_opacity(&map.overview_ink)
                .inert()
                .a11y_hidden(),
        )
        .child(
            el().key("minimap-page-overview")
                .absolute(lane + INK_INSET, 0.0)
                .size(INK_WIDTH, height)
                .pixels(&map.overview_pixels)
                .inert()
                .a11y_hidden(),
        )
        .child(loupe(map, &ink, height, theme))
        .child(
            el().key(format!("reader-minimap-loupe-hover-{context}"))
                .absolute(0.0, 0.0)
                .live_rect(map.window.smooth(LOUPE_RESIZE))
                .live_offset(&map.loupe_offset)
                .on_hover_change_any(move |inside, tx| {
                    loupe_hover.hover_loupe(&loupe_context, inside);
                    tx.live_only();
                })
                .a11y_hidden(),
        )
        .child(
            crate::effects::reader_minimap_lens(LOUPE_WIDTH, expanded_loupe_width(!chapters.is_empty()))
                .key("reader-minimap-lens")
                .absolute(0.0, 0.0)
                .live_rect(map.window.smooth(LOUPE_RESIZE))
                .live_offset(&map.loupe_offset)
                .live_opacity(map.lens_opacity.smooth(Spring::NONE))
                .radius(LOUPE_RADIUS),
        )
        .child(
            el().key("reader-minimap-viewport-bracket")
                .absolute(0.0, 0.0)
                .live_rect(&map.viewport_bracket)
                .border_sides(
                    [0.5, 0.0, 0.5, 0.5],
                    theme.colors.muted.alpha(if theme.kit.dark { 0.38 } else { 0.30 }),
                )
                .inert()
                .a11y_hidden(),
        );
    drop(ink);
    let scroll_key = state.selected_reader_key();
    if state.ai.view == crate::ai::AiView::Source && !state.ai.show_cleaned {
        let mut highlights: Vec<_> = state
            .annotations
            .items
            .iter()
            .take(256)
            .filter_map(|annotation| {
                let rect = rune::memo::layout(&format!("annotation-{}", annotation.id))?;
                let top = (rect[1] - viewport[1]).max(0.0);
                Some((annotation, top, top / total * height))
            })
            .collect();
        highlights.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.anchor.start.cmp(&b.0.anchor.start)));
        for (index, &(annotation, _, y)) in highlights.iter().enumerate() {
            let hit_top = (y - 4.5)
                .max(index.checked_sub(1).map_or(0.0, |i| (highlights[i].2 + y) * 0.5));
            let hit_bottom = (y + 4.5)
                .min(highlights.get(index + 1).map_or(height, |next| (next.2 + y) * 0.5));
            let color = super::annotations::ink(&annotation.color);
            let id = annotation.id.clone();
            let jump_map = map.clone();
            let drag_map = map.clone();
            let jump_anchor = format!("annotation-{id}");
            let keyboard_anchor = jump_anchor.clone();
            let drag_key = scroll_key.clone();
            let suppress_press = Rc::new(Cell::new(false));
            let drag_consumed = suppress_press.clone();
            rail = rail.child(
                el().key(format!("minimap-highlight-hit-{id}"))
                    .absolute(lane, hit_top)
                    .size(WIDTH, (hit_bottom - hit_top).max(1.0))
                    .cursor(Cursor::Pointer)
                    .radius(2.0)
                    .role("button")
                    .label(annotation.anchor.exact.chars().take(100).collect::<String>())
                    .description("Jump to highlighted passage")
                    .focusable(true)
                    .focus_ring(1.0, 1.0, theme.colors.focus)
                    .hover_delays(Duration::from_millis(240), Duration::ZERO)
                    .on_hover_change(move |s: &mut State, inside, tx| {
                        let map = &s.reader.minimap;
                        if (inside || map.model.borrow().preview.as_deref() == Some(&id))
                            && map.preview(inside.then_some(id.as_str()))
                        {
                            tx.instant();
                        } else {
                            tx.live_only();
                        }
                    })
                    .on_drag_any(move |drag, tx| {
                        if drag.phase == Phase::Down {
                            drag_consumed.set(false);
                        } else if drag.phase == Phase::Up {
                            // Rune also dispatches press on release inside a
                            // draggable control. Consume it after a scrub.
                            let inside = (0.0..=drag.w).contains(&drag.x)
                                && (0.0..=drag.h).contains(&drag.y);
                            drag_consumed.set(inside && !drag.cancelled()
                                && (!drag.data.is_nan() || drag.dx.hypot(drag.dy) >= 4.0));
                        }
                        drag_map.drag_marker(&drag_key, drag, [lane, hit_top], rail_width, tx);
                    })
                    .on_press_tx(move |_: &mut State, tx| {
                        if !suppress_press.replace(false) {
                            jump_map.jump_to_highlight(&jump_anchor, tx);
                        } else {
                            tx.live_only();
                        }
                    })
                    .on_key(move |s: &mut State, event, tx| {
                        if event.key != Key::Enter || event.mods != rune::Mods::default() {
                            return false;
                        }
                        s.reader.minimap.jump_to_highlight(&keyboard_anchor, tx);
                        true
                    })
                    .child(
                        el().key(format!("minimap-highlight-{}", annotation.id))
                            .absolute(3.0, y - hit_top)
                            .size(20.0, 3.0)
                            .radius(1.0)
                            .fill(color.alpha(0.9))
                            .inert()
                            .a11y_hidden(),
                    )
                    .children((!annotation.notes.is_empty()).then(|| {
                        el().key(format!("minimap-note-{}", annotation.id))
                            .absolute(23.0, y - hit_top - 0.5)
                            .size(4.0, 4.0)
                            .radius(2.0)
                            .fill(theme.colors.accent)
                            .inert()
                            .a11y_hidden()
                    })),
            );
        }
    }
    if let Some(id) = map.model.borrow().preview.as_ref()
        && state.ai.view == crate::ai::AiView::Source
        && !state.ai.show_cleaned
        && let Some(annotation) = state.annotations.items.iter().find(|a| a.id == *id)
        && let Some((revision, source)) = state
            .reader
            .selected
            .as_ref()
            .and_then(|id| state.reader.sources.get(id))
        && *revision == annotation.source_key
        && source.get(annotation.anchor.start..annotation.anchor.end)
            == Some(annotation.anchor.exact.as_str())
        && rune::memo::layout(&format!("minimap-highlight-hit-{id}")).is_some()
        && let Some((text, highlight)) =
            super::highlight_excerpt::window(source, annotation.anchor.start..annotation.anchor.end)
    {
        let width = 328.0_f32.min((viewport[2] - 24.0).max(200.0));
        let preview = super::source_excerpt::build(
            super::source_excerpt::Preview {
                context: &text,
                highlight,
                color: super::annotations::ink(&annotation.color),
                underline: false,
                key: "minimap-highlight-context",
                label: "Highlighted passage in this source",
            },
            theme,
            width,
        );
        overlays.push(
            popover::anchored(
                &theme.kit,
                super::surfaces::overlay(preview, theme),
                &format!("minimap-highlight-hit-{id}"),
                Placement::Right,
                12.0,
            )
            .inert(),
        );
    }
    if let Some(document) = state.reader.selected.as_deref() {
        for (index, mark) in chapters.iter().enumerate() {
            let y = mark.top / total * height;
            let hit_top = if index == 0 {
                y - 5.0
            } else {
                (y - 5.0).max((chapters[index - 1].top / total * height + y) / 2.0)
            }
            .max(0.0);
            let hit_end = chapters
                .get(index + 1)
                .map_or(y + 5.0, |next| {
                    (y + 5.0).min((next.top / total * height + y) / 2.0)
                })
                .min(height);
            let seek = map.clone();
            let hint = map.clone();
            let key = scroll_key.clone();
            let top = mark.top - super::reader::EDGE_FADE;
            let page = mark.anchor.page;
            let color = if mark.anchor.kind == Kind::Chapter {
                theme.colors.accent.alpha(0.54)
            } else {
                theme.colors.muted.alpha(0.66)
            };
            let document = document.to_owned();
            let secondary_document = document.clone();
            let label = chapter_label(&mark.anchor);
            rail = rail.child(
                el().key(format!("minimap-chapter-{index}"))
                    .absolute(CHAPTER_HIT_LEFT, hit_top)
                    .size(MARKER_LANE - CHAPTER_HIT_LEFT - 1.0, (hit_end - hit_top).max(1.0))
                    .cursor(Cursor::Pointer)
                    .role("button").label(&label)
                    .description("Jump to this section. Right-click or Option-Return opens its original PDF page.")
                    .focusable(true)
                    .focus_ring(1.0, 1.0, theme.colors.focus)
                    .on_press_tx(move |_: &mut State, tx| seek.seek(&key, top, tx))
                    .on_hover_change_any(move |inside, tx| {
                        if inside {
                            hint.show_hint(&label, y, height);
                        }
                        tx.live_only();
                    })
                    .on_secondary_press(move |s: &mut State, _, _| s.open_book_pdf_page(&secondary_document, page))
                    .on_key(move |s: &mut State, event, _| {
                        if event.key == Key::Enter && event.mods.alt {
                            s.open_book_pdf_page(&document, page);
                            return true;
                        }
                        false
                    })
                    .child(el().key("minimap-chapter-tick").absolute(0.5, (y - hit_top - 0.75).max(0.0))
                        .size(4.0, 1.5).radius(0.75).fill(color)
                        .inert().a11y_hidden()),
            );
        }
    }
    {
        let mut model = map.model.borrow_mut();
        model.spans = spans;
        model.chapters = chapters;
        model.regions = regions;
        model.content = body_bounds;
        model.total = total;
        model.viewport = viewport[3];
        model.maximum = (total - viewport[3]).max(0.0);
        model.track = height;
        model.crop_origin = [article[0], viewport[1]];
        model.crop_column_width = article[2];
        model.overview = Some(([article[0], viewport[1], article[2], total], height));
        let crop_left = viewport[0] + rail_left + loupe_open_left(!model.chapters.is_empty());
        let available = article[0] - crop_left - CROP_READER_GAP;
        model.crop_width = CROP_WIDTH.min(article[2]).min(available);
        map.publish(&model);
    }
    let track_map = map.clone();
    let track_context = context.to_owned();
    let pointer_map = map.clone();
    let hover_map = map.clone();
    let drag_map = map.clone();
    let key = state.selected_reader_key();
    let drag_key = key.clone();
    let keyboard_key = key.clone();
    let keyboard_map = map.clone();
    rail = rail
        .on_drawn_layout_tx(move |_: &mut State, rect, tx| {
            track_map.track(&track_context, rect[3]);
            tx.live_only();
        })
        .on_pointer_move_any(move |pointer, tx| {
            pointer_map.hover(pointer.y);
            tx.live_only();
        })
        .on_hover_change_any(move |inside, tx| {
            let changed = !inside && hover_map.preview(None);
            if !inside {
                hover_map.hint_opacity.snap(0.0);
            }
            if changed {
                tx.instant();
            } else {
                tx.live_only();
            }
        })
        .on_drag_any(move |drag, tx| drag_map.drag(&drag_key, drag, false, tx))
        .on_key(move |_: &mut State, event, tx| {
            let model = keyboard_map.model.borrow();
            let target = match event.key {
                Key::Home => 0.0,
                Key::End => model.maximum,
                Key::Up | Key::Left => model.offset - model.viewport * 0.1,
                Key::Down | Key::Right => model.offset + model.viewport * 0.1,
                Key::PageUp => model.offset - model.viewport * 0.9,
                Key::PageDown => model.offset + model.viewport * 0.9,
                _ => return false,
            };
            drop(model);
            keyboard_map.seek(&keyboard_key, target, tx);
            true
        })
        .child(
            el().key("reader-minimap-active-chapter")
                .absolute(0.0, 0.0)
                .live_rect(&map.active_chapter)
                .radius(2.0)
                .fill(theme.colors.accent)
                .inert()
                .a11y_hidden(),
        )
        .child(
            crate::effects::reader_minimap_crop(theme.colors.reader_bg, CROP_INSET)
                .key("reader-minimap-page-crop")
                .absolute(0.0, 0.0)
                .live_rect(map.window.smooth(LOUPE_RESIZE))
                .live_offset(&map.loupe_offset)
                .live_opacity(&map.crop_opacity)
                .radius(LOUPE_RADIUS),
        )
        .child(
            el().key("reader-minimap-loupe-rim")
                .absolute(0.0, 0.0)
                .live_rect(map.window.smooth(LOUPE_RESIZE))
                .live_offset(&map.loupe_offset)
                .radius(LOUPE_RADIUS)
                .border(0.5, theme.colors.reader_text.alpha(0.21))
                .inert()
                .a11y_hidden(),
        )
        .child(
            el().key("reader-minimap-loupe-grip")
                .absolute(0.0, 0.0)
                .live_rect(&map.grip)
                .live_opacity(&map.drag_opacity)
                .radius(1.0)
                .fill(theme.colors.reader_text.alpha(0.72))
                .inert()
                .a11y_hidden(),
        )
        .child(
            el().key("reader-minimap-hint")
                .absolute(0.0, 0.0)
                .size(224.0, 32.0)
                .live_rect(&map.hint_rect)
                .live_opacity(&map.hint_opacity)
                .fill(theme.colors.surface)
                .border(0.5, theme.colors.border)
                .radius(6.0)
                .px(8.0)
                .center_y()
                .inert()
                .a11y_hidden()
                .child(
                    text("")
                        .key("reader-minimap-hint-text")
                        .live_text(&map.hint)
                        .size(208.0, 20.0)
                        .font(theme.type_.small)
                        .color(theme.colors.text)
                        .truncate_fade(),
                ),
        )
        .children(show_drag_progress.then(|| {
            text("0%")
                .key("reader-minimap-drag-progress")
                .absolute(0.0, 0.0)
                .size(DRAG_PROGRESS_WIDTH, DRAG_PROGRESS_HEIGHT)
                .live_rect(&map.drag_progress_rect)
                .live_opacity(&map.drag_opacity)
                .live_text(&map.progress)
                .font(theme.type_.caption_medium.features("'tnum' 1"))
                .color(theme.colors.reader_text)
                .center()
                .inert()
                .a11y_hidden()
        }));
    Some(
        col()
            .key("reader-minimap")
            .pin(Some(rail_left), Some(INSET), None, Some(INSET))
            .w(rail_width)
            .gap(4.0)
            .child(rail)
            .child(
                text("0%")
                    .key("reader-minimap-progress")
                    .description("Content reading progress; excludes the header and related links")
                    .live_text(&map.progress)
                    .font(rune::TextStyle {
                        size: 10.0,
                        ..theme.type_.caption_medium
                    })
                    .color(theme.colors.muted)
                    .ml(lane)
                    .w(WIDTH)
                    .h(FOOTER - 4.0)
                    .center(),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dense_minimap_ink_keeps_space_between_lines_and_preserves_landmarks() {
        let lines: Vec<_> = (0..1600)
            .map(|i| InkLine {
                rect: [4.0, i as f32 * 0.5, 20.0, 0.65],
                heading: i % 53 == 7,
                filler: i % 7 == 0,
            })
            .collect();
        let overview = spaced_ink(&lines, OVERVIEW_INK_SPACING);
        let loupe = spaced_ink(&lines, LOUPE_INK_SPACING);
        for (marks, gap) in [(&overview, OVERVIEW_INK_SPACING), (&loupe, LOUPE_INK_SPACING)] {
            assert!(marks.windows(2).all(|pair| pair[1].rect[1] - pair[0].rect[1] >= gap));
            assert!(lines.iter().filter(|line| line.heading).all(|line| marks.contains(line)));
        }
        assert!(loupe.len() > overview.len());
    }

    #[test]
    fn content_reading_progress_excludes_the_header_and_links_and_finishes_when_visible() {
        let body = Some([400.0, 3000.0]);
        assert_eq!(content_percent(0.0, 600.0, body), 0.0);
        assert_eq!(content_percent(399.0, 600.0, body), 0.0);
        assert_eq!(content_percent(400.0, 600.0, body), 0.0);
        assert_eq!(content_percent(1400.0, 600.0, body), 50.0);
        assert_eq!(content_percent(2400.0, 600.0, body), 100.0);
        assert_eq!(content_percent(5000.0, 600.0, body), 100.0);
        assert_eq!(content_percent(0.0, 600.0, Some([200.0, 400.0])), 100.0);
        assert_eq!(content_percent(0.0, 600.0, None), 0.0);
    }
    #[test]
    fn viewport_bracket_keeps_its_proportion_and_the_loupe_stays_compact() {
        for maximum in [50.0, 500.0, 10_000.0, 1_000_000.0] {
            let start = viewport_geometry(0.0, maximum, 600.0, 500.0);
            let end = viewport_geometry(maximum, maximum, 600.0, 500.0);
            assert_eq!(start.range[0], 0.0);
            assert!((end.range.iter().sum::<f32>() - 500.0).abs() < 0.01);
            assert!((start.range[1] - 600.0 / (maximum + 600.0) * 500.0).abs() < 0.01);
            assert_eq!(start.loupe[1], LOUPE_HEIGHT);
            assert_eq!(end.loupe[1], LOUPE_HEIGHT);
            assert_eq!(start.loupe[0], 0.0);
            assert!((end.loupe.iter().sum::<f32>() - 500.0).abs() < 0.01);
        }
        assert_eq!(viewport_geometry(0.0, 1_000_000.0, 600.0, 20.0).loupe[1], 20.0);
        assert_eq!(viewport_geometry(10.0, 100.0, 600.0, 0.0).range, [0.0; 2]);
    }
}
