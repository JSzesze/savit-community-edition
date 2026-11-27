//! Shared gallery folders for library filters and saved collections.
use crate::{
    State,
    client::Document,
    collections::Collection,
    gallery::{CARD_HEIGHT, FOLDER_PREVIEW_COUNT, GRID_GAP, GRID_PAD},
    library_filter::LibraryFilter,
    organization::Editor,
    theme::ResolvedTheme,
};
use resvg::tiny_skia as ink;
use rune::{Color, El, GrowthSpec, Pixels, Spring, col, el, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};
use std::{cell::RefCell, rc::Rc};

const FOLDER_HEIGHT: f32 = CARD_HEIGHT;
const FOLDER_DESIGN_WIDTH: f32 = 256.0;
const POCKET_TOP: f32 = 137.0;
pub(super) const PAPER_SCALE: f32 = 0.72;

// Left inset, right inset, top, rotation, and hover lift of each paper.
pub(super) const PAPER_POSES: [(f32, f32, f32, f32, [f32; 2]); FOLDER_PREVIEW_COUNT] = [
    (27.0, 27.0, 56.0, 0.0, [0.0, -13.0]),
    (38.0, 20.0, 52.0, 0.10, [8.0, -15.0]),
    (20.0, 38.0, 48.0, -0.10, [-8.0, -9.0]),
];

thread_local! {
    static POCKET: RefCell<Option<(Color, Color, Pixels)>> = const { RefCell::new(None) };
}

#[derive(Clone)]
enum Folder {
    Filter(LibraryFilter),
    Collection(Collection),
}

impl Folder {
    fn id(&self) -> &str {
        match self {
            Self::Filter(filter) => filter.id,
            Self::Collection(collection) => &collection.id,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Filter(filter) => filter.label,
            Self::Collection(collection) => &collection.name,
        }
    }
    fn includes(&self, state: &State, document: &Document) -> bool {
        match self {
            Self::Filter(filter) => state.library.matches_filter(*filter, document),
            Self::Collection(collection) => collection.includes(document),
        }
    }
}

pub(super) fn build(
    state: &State,
    theme: &'static ResolvedTheme,
    columns: usize,
    width: f32,
) -> Option<El> {
    if state.library.trash
        || state.library.active_folder_id().is_some()
        || !state.search.edit.text.trim().is_empty()
    {
        return None;
    }
    let collections = state
        .library
        .scoped_collections()
        .into_iter()
        .cloned()
        .map(Folder::Collection);
    let filters = LibraryFilter::ALL
        .into_iter()
        .zip(state.library.filter_counts())
        .filter_map(|(filter, count)| (count > 0).then_some(Folder::Filter(filter)));
    let folders: Vec<_> = collections.chain(filters).collect();
    if folders.is_empty() {
        return None;
    }
    let folders = Rc::new(folders);
    let keys: Vec<_> = folders
        .iter()
        .map(|folder| folder.id().to_owned())
        .collect();
    let rows = folders.len().div_ceil(columns);
    Some(
        col()
            .key("gallery-folders")
            .role("region")
            .label("Folders")
            .w_full()
            .px(GRID_PAD)
            .pb(16.0)
            .child(
                col()
                    .w_full()
                    .gap(GRID_GAP)
                    .growth(GrowthSpec::default())
                    .instant_changes()
                    .virtual_rows(
                        rows,
                        FOLDER_HEIGHT,
                        move |_: &State, index| {
                            format!(
                                "gallery-folders-{}",
                                crate::gallery::row_key(
                                    &keys[index * columns..((index + 1) * columns).min(keys.len())]
                                )
                            )
                            .into()
                        },
                        move |s: &State, index| {
                            row()
                                .w_full()
                                .min_w(0.0)
                                .h(FOLDER_HEIGHT)
                                .gap(GRID_GAP)
                                .children(
                                    folders[index * columns
                                        ..((index + 1) * columns).min(folders.len())]
                                        .iter()
                                        .map(|destination| folder(s, destination, width, theme)),
                                )
                        },
                    ),
            ),
    )
}

fn folder(state: &State, destination: &Folder, width: f32, theme: &ResolvedTheme) -> El {
    let (artwork, count_label, motion) = folder_artwork(state, destination, width, theme);
    let id = destination.id();
    let label = destination.label();
    let open_destination = destination.clone();
    let tile = col()
        .w(width)
        .h(FOLDER_HEIGHT)
        .min_w(0.0)
        .shrink()
        .hover_group()
        .hover_group_focus()
        .on_hover_change_any(move |inside, tx| {
            for (lift, offset) in &motion {
                lift.set(if inside { *offset } else { [0.0, 0.0] });
            }
            tx.live_only();
        })
        .child(
            col()
                .key(format!("gallery-collection-{id}"))
                .w_full()
                .h_full()
                .radius(theme.radius.lg)
                .role("button")
                .label(format!("{label} · {count_label}"))
                .help(label)
                .focusable(true)
                .focus_ring(2.0, 0.0, theme.colors.focus)
                .on_press_tx(move |s: &mut State, tx| match &open_destination {
                    Folder::Filter(filter) => s.open_gallery_filter(*filter, tx),
                    Folder::Collection(collection) => {
                        s.open_gallery_collection(collection.id.clone(), tx)
                    }
                })
                .child(
                    el()
                        .key("gallery-folder-artwork")
                        .matched(crate::gallery::collection_match(id))
                        .matched_surface_handoff([0.77, 0.91], [0.86, 0.97])
                        .animated_changes()
                        .motion(crate::gallery::ZOOM_OUT)
                        .transition(rune::Transition::none())
                        .radius(theme.radius.lg)
                        .inert()
                        .a11y_hidden()
                        .w_full()
                        .h_full()
                        .child(artwork),
                ),
        )
        .children(match destination {
            Folder::Filter(_) => None,
            Folder::Collection(collection) => Some(edit_button(collection, theme)),
        });
    if matches!(destination, Folder::Collection(_)) {
        super::gallery_drag::folder(state, id, tile, theme)
    } else {
        tile
    }
}

type PreviewMotion = (Rc<rune::Live<[f32; 2]>>, [f32; 2]);

fn folder_artwork(
    state: &State,
    destination: &Folder,
    width: f32,
    theme: &ResolvedTheme,
) -> (El, String, Vec<PreviewMotion>) {
    let (papers, count, motion) = folder_papers(
        state,
        destination.id(),
        width,
        theme,
        state
            .library
            .documents
            .iter()
            .filter(|document| destination.includes(state, document)),
    );
    let filter = match destination {
        Folder::Filter(filter) => Some(*filter),
        Folder::Collection(_) => None,
    };
    let pocket = folder_pocket(destination.label(), &count, filter, 48.0, theme);
    (papers.child(pocket), count, motion)
}

fn folder_papers<'a>(
    state: &State,
    id: &str,
    width: f32,
    theme: &ResolvedTheme,
    documents: impl IntoIterator<Item = &'a Document>,
) -> (El, String, Vec<PreviewMotion>) {
    let mut count = 0;
    let mut previews = Vec::with_capacity(FOLDER_PREVIEW_COUNT);
    for document in documents {
        count += 1;
        if previews.len() < FOLDER_PREVIEW_COUNT {
            previews.push(document);
        }
    }
    let count_label = format!("{count} {}", if count == 1 { "source" } else { "sources" });
    let mut motion = Vec::with_capacity(previews.len());
    let mut artwork = col().w_full().h_full().clip_rounded(theme.radius.lg);
    for (index, document) in previews.into_iter().enumerate().rev() {
        let (left, right, top, angle, offset) = PAPER_POSES[index];
        let lift = state
            .gallery
            .lift(&format!("collection-preview:{index}:{id}"));
        artwork = artwork.child(
            card_preview(state, document, (width - left - right).max(1.0), theme)
                .key(format!("collection-paper-{}", document.id))
                .pin(Some(left), Some(top), Some(right), None)
                .rotate(angle)
                .live_offset(lift.smooth(Spring::new(0.28 + index as f32 * 0.035, 0.0))),
        );
        motion.push((lift, offset));
    }
    (artwork, count_label, motion)
}

pub(super) fn folder_pocket(
    label: &str,
    count_label: &str,
    filter: Option<LibraryFilter>,
    trailing_inset: f32,
    theme: &ResolvedTheme,
) -> El {
    el().key("gallery-collection-pocket")
        .pin(Some(0.0), Some(POCKET_TOP), Some(0.0), None)
        .h(FOLDER_HEIGHT - POCKET_TOP)
        .child(folder_front(theme))
        .children(filter.map(|filter| {
            super::icons::library_filter_mark(filter, 24.0, theme.colors.text)
                .key("gallery-filter-mark")
                .pin(None, None, Some(17.0), Some(27.0))
        }))
        .child(
            col()
                .pin(Some(16.0), None, Some(trailing_inset), Some(26.0))
                .gap(4.0)
                .child(
                    text(label)
                        .font(theme.type_.section)
                        .color(theme.colors.text)
                        .truncate(),
                )
                .child(
                    text(count_label)
                        .font(theme.type_.caption)
                        .color(theme.colors.muted)
                        .key("collection-paper-count"),
                ),
        )
}

fn edit_button(collection: &Collection, theme: &ResolvedTheme) -> El {
    let edit = collection.clone();
    IconButton::new(&super::icons::MORE)
        .label(format!("Edit {}", collection.name))
        .help("Edit collection rules")
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press_tx(move |s: &mut State, tx| {
            s.edit_organization(Editor::CollectionEdit(edit.clone()), tx);
        })
        .build(&theme.kit)
        .key(format!("gallery-edit-collection-{}", collection.id))
        .pin(None, None, Some(13.0), Some(24.0))
}

fn card_preview(state: &State, document: &Document, width: f32, theme: &ResolvedTheme) -> El {
    let card_width = width / PAPER_SCALE;
    col()
        .h(CARD_HEIGHT * PAPER_SCALE)
        .items_center()
        .inert()
        .a11y_hidden()
        .child(
            super::gallery::source_card_face(state, document, card_width, false, theme, None)
                .key("gallery-folder-source-card")
                .size(card_width, CARD_HEIGHT)
                .origin(0.5, 0.0)
                .scale(PAPER_SCALE),
        )
}

fn folder_front(theme: &ResolvedTheme) -> El {
    let tint = theme.colors.surface.mix(theme.colors.accent, 0.035);
    let highlight = if theme.kit.dark {
        theme.colors.muted.alpha(0.35)
    } else {
        theme.colors.surface.alpha(0.90)
    };
    let image = POCKET.with_borrow_mut(|cached| {
        if let Some((color, edge, image)) = cached
            && *color == tint
            && *edge == highlight
        {
            return image.clone();
        }
        let image = pocket_pixels(tint, highlight);
        *cached = Some((tint, highlight, image.clone()));
        image
    });
    el().pixels(&image).w_full().h_full().inert().a11y_hidden()
}

/// The gradient is clipped to the pocket's lip. Its lower half is opaque behind the label.
fn pocket_pixels(tint: Color, highlight: Color) -> Pixels {
    let mut lip = ink::PathBuilder::new();
    lip.move_to(2.0, 22.0);
    lip.quad_to(2.0, 3.0, 21.0, 3.0);
    lip.line_to(99.0, 3.0);
    lip.cubic_to(120.0, 3.0, 126.0, 16.0, 147.0, 16.0);
    lip.line_to(236.0, 16.0);
    lip.quad_to(254.0, 16.0, 254.0, 34.0);
    let mut pocket = lip.clone();
    let lip = lip.finish().unwrap();
    pocket.line_to(254.0, 110.0);
    pocket.quad_to(254.0, 128.0, 236.0, 128.0);
    pocket.line_to(20.0, 128.0);
    pocket.quad_to(2.0, 128.0, 2.0, 110.0);
    pocket.close();
    let pocket = pocket.finish().unwrap();

    let to_ink = |color: Color| {
        let srgb = rune::color::srgb_encode;
        ink::Color::from_rgba(srgb(color.r), srgb(color.g), srgb(color.b), color.a).unwrap()
    };
    let mut paint = ink::Paint {
        shader: ink::LinearGradient::new(
            ink::Point::from_xy(0.0, 3.0),
            ink::Point::from_xy(0.0, 95.0),
            [(0.0, 0.68), (0.20, 0.81), (0.56, 0.97), (1.0, 1.0)]
                .into_iter()
                .map(|(at, opacity)| ink::GradientStop::new(at, to_ink(tint.alpha(opacity))))
                .collect(),
            ink::SpreadMode::Pad,
            ink::Transform::identity(),
        )
        .unwrap(),
        ..Default::default()
    };
    let scale = 2.0;
    let transform = ink::Transform::from_scale(scale, scale);
    let width = (FOLDER_DESIGN_WIDTH * scale) as u32;
    let height = ((FOLDER_HEIGHT - POCKET_TOP) * scale) as u32;
    let mut bitmap = ink::Pixmap::new(width, height).unwrap();
    bitmap.fill_path(&pocket, &paint, ink::FillRule::Winding, transform, None);
    paint.set_color(to_ink(highlight));
    bitmap.stroke_path(
        &lip,
        &paint,
        &ink::Stroke {
            width: 1.0,
            ..Default::default()
        },
        transform,
        None,
    );
    let image = Pixels::new();
    image.set(
        width,
        height,
        bitmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let pixel = pixel.demultiply();
                [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
            })
            .collect(),
    );
    image
}
