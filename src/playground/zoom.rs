//! Disposable sample data for the gallery-to-detail motion study.
use crate::{
    State,
    gallery::{PANE_ENTER_DELAY, ZOOM_IN, ZOOM_OUT, fade},
    theme::{Appearance, ResolvedTheme, ThemeSettings},
};
use rune::{
    Color, Cx, El, Key, Pixels, Stage, Story, SurfaceFit, Transition, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant};
use std::cell::LazyCell;

pub(super) const INVENTORY: (&str, &[&str]) =
    ("Sources/Gallery zoom", &["Documents", "Collections"]);

const PHOTO_RATIO: f32 = 2.35;
const PHOTOS: [&[u8]; 3] = [
    include_bytes!("../../assets/onboarding/ted-trees.jpg"),
    include_bytes!("../../assets/onboarding/webb-pillars.png"),
    include_bytes!("../../assets/onboarding/nps-dark-skies.jpg"),
];

thread_local! {
    static COVER_PIXELS: LazyCell<[Pixels; 3]> = LazyCell::new(|| PHOTOS.map(|encoded| {
        let photo = image::load_from_memory(encoded)
            .expect("embedded Gallery zoom fixture")
            .thumbnail(1440, 960)
            .into_rgba8();
        let pixels = Pixels::new();
        pixels.set(photo.width(), photo.height(), photo.into_raw());
        pixels
    }));
}

struct Document {
    title: &'static str,
    metadata: &'static str,
    summary: &'static str,
}

const DOCUMENTS: [Document; 3] = [
    Document {
        title: "How trees talk to each other",
        metadata: "TED · Video",
        summary: "Suzanne Simard traces how underground fungal networks connect trees and move resources through a forest.",
    },
    Document {
        title: "The Pillars of Creation",
        metadata: "NASA · Article",
        summary: "Webb’s infrared observations reveal young stars inside the dust and gas of the Eagle Nebula.",
    },
    Document {
        title: "Protecting dark skies",
        metadata: "National Park Service · Article",
        summary: "Natural darkness helps wildlife navigate and gives visitors a clearer view of the night sky.",
    },
];

struct Collection {
    title: &'static str,
    cover: usize,
    documents: &'static [usize],
}

const COLLECTIONS: [Collection; 3] = [
    Collection {
        title: "Field notes",
        cover: 0,
        documents: &[0, 2],
    },
    Collection {
        title: "Deep space",
        cover: 1,
        documents: &[1],
    },
    Collection {
        title: "After dark",
        cover: 2,
        documents: &[2, 1],
    },
];

#[derive(Clone, Copy, Default)]
enum Route {
    #[default]
    Gallery,
    Collection(usize),
    Document {
        index: usize,
        collection: Option<usize>,
    },
}

#[derive(Clone, Copy)]
enum Card {
    Document(usize),
    Collection(usize),
}

impl Card {
    fn id(self) -> String {
        match self {
            Self::Document(index) => format!("zoom-document-{index}"),
            Self::Collection(index) => format!("zoom-collection-{index}"),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Document(index) => DOCUMENTS[index].title,
            Self::Collection(index) => COLLECTIONS[index].title,
        }
    }

    fn metadata(self) -> String {
        match self {
            Self::Document(index) => DOCUMENTS[index].metadata.into(),
            Self::Collection(index) => match COLLECTIONS[index].documents.len() {
                1 => "1 source".into(),
                count => format!("{count} sources"),
            },
        }
    }

    fn cover(self) -> usize {
        match self {
            Self::Document(index) => index,
            Self::Collection(index) => COLLECTIONS[index].cover,
        }
    }
}

pub(super) struct Sample {
    route: Route,
    collections: bool,
    photos: [Pixels; 3],
    theme: ThemeSettings,
}

impl Sample {
    fn open(&mut self, card: Card, tx: &mut Tx) {
        self.route = match card {
            Card::Collection(index) => Route::Collection(index),
            Card::Document(index) => Route::Document {
                index,
                collection: match self.route {
                    Route::Collection(index) => Some(index),
                    _ => None,
                },
            },
        };
        tx.animated();
        tx.focus("zoom-back", tx.by_keys());
    }

    fn back(&mut self, tx: &mut Tx) -> bool {
        let (previous, card) = match self.route {
            Route::Gallery => return false,
            Route::Collection(index) => (Route::Gallery, Card::Collection(index)),
            Route::Document { index, collection } => (
                collection.map_or(Route::Gallery, Route::Collection),
                Card::Document(index),
            ),
        };
        self.route = previous;
        tx.animated();
        tx.focus(card.id(), tx.by_keys());
        true
    }
}

pub(super) fn story() -> Story<Sample> {
    Story::from_real(
        INVENTORY.0,
        |real: &State| Sample {
            route: Route::Gallery,
            collections: false,
            photos: COVER_PIXELS.with(|pixels| (**pixels).clone()),
            theme: ThemeSettings {
                appearance: Appearance::System,
                ..real.appearance.settings
            },
        },
        view,
    )
    .stage(Stage::Center)
    .variant("Documents", |sample| sample.collections = false)
    .variant("Collections", |sample| sample.collections = true)
}

fn view(sample: &Sample, cx: &mut Cx<Sample>) -> El {
    let theme = ResolvedTheme::get(sample.theme, cx.system_dark());
    cx.foreground(theme.colors.text);
    let back_label = match sample.route {
        Route::Gallery => None,
        Route::Document {
            collection: Some(index),
            ..
        } => Some(COLLECTIONS[index].title),
        _ if sample.collections => Some("Collections"),
        _ => Some("Library"),
    };
    let header = row()
        .key("zoom-toolbar")
        .w_full()
        .h(44.0)
        .center_y()
        .children(back_label.map(|label| {
            Button::new(format!("‹  {label}"))
                .variant(ButtonVariant::Ghost)
                .on_press_tx(|sample: &mut Sample, tx| {
                    sample.back(tx);
                })
                .build(&theme.kit)
                .key("zoom-back")
                .transition(Transition::none())
                .label(format!("Back to {label}"))
        }));
    let body = match sample.route {
        Route::Gallery => gallery(sample, theme),
        Route::Collection(index) => detail(sample, Card::Collection(index), theme),
        Route::Document { index, .. } => detail(sample, Card::Document(index), theme),
    };

    col()
        .key("zoom-stage")
        .w_full()
        .h_full()
        .min_w(0.0)
        .px(24.0)
        .fill(theme.colors.page)
        .items_center()
        .on_key(|sample: &mut Sample, event, tx| event.key == Key::Escape && sample.back(tx))
        .child(
            col()
                .w_full()
                .max_w(700.0)
                .min_w(0.0)
                .pt(8.0)
                .gap(12.0)
                .child(header)
                .child(body),
        )
}

fn gallery(sample: &Sample, theme: &ResolvedTheme) -> El {
    let (title, cards): (_, Vec<_>) = if sample.collections {
        (
            "Collections",
            (0..COLLECTIONS.len()).map(Card::Collection).collect(),
        )
    } else {
        (
            "Library",
            (0..DOCUMENTS.len()).map(Card::Document).collect(),
        )
    };
    col()
        .key("zoom-gallery")
        .w_full()
        .gap(20.0)
        .transition(fade())
        .enter_delay(PANE_ENTER_DELAY)
        .child(
            text(title)
                .role("heading")
                .font(theme.type_.page_title)
                .color(theme.colors.heading),
        )
        .child(grid(sample, cards, theme))
}

fn grid(sample: &Sample, cards: impl IntoIterator<Item = Card>, theme: &ResolvedTheme) -> El {
    // Keep the same column widths in a collection even when it has only one source.
    let mut cards = cards.into_iter();
    row()
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .items_start()
        .children((0..3).map(|_| {
            cards
                .next()
                .map_or_else(|| el().w(0.0).grow(1.0), |card| tile(sample, card, theme))
        }))
}

fn tile(sample: &Sample, card: Card, theme: &ResolvedTheme) -> El {
    col()
        .key(card.id())
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(7.0)
        .padding(8.0)
        .radius(theme.radius.lg)
        .fill(theme.colors.list_bg)
        .hover(theme.colors.hover)
        .role("button")
        .label(format!("{} · {}", card.title(), card.metadata()))
        .focusable(true)
        .on_press_tx(move |sample: &mut Sample, tx| sample.open(card, tx))
        .child(cover(sample, card, false, theme))
        .child(
            text(card.title())
                .font(theme.type_.label)
                .color(theme.colors.text)
                .wrap()
                .max_lines(2)
                .a11y_hidden(),
        )
        .child(
            text(card.metadata())
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .truncate()
                .a11y_hidden(),
        )
}

fn detail(sample: &Sample, card: Card, theme: &ResolvedTheme) -> El {
    let content = match card {
        Card::Collection(index) => col()
            .w_full()
            .gap(10.0)
            .child(
                text("Sources")
                    .role("heading")
                    .font(theme.type_.section)
                    .color(theme.colors.heading),
            )
            .child(grid(
                sample,
                COLLECTIONS[index]
                    .documents
                    .iter()
                    .copied()
                    .map(Card::Document),
                theme,
            )),
        Card::Document(index) => col()
            .w_full()
            .max_w(560.0)
            .gap(8.0)
            .child(
                text("Overview")
                    .role("heading")
                    .font(theme.type_.section)
                    .color(theme.colors.heading),
            )
            .child(
                text(DOCUMENTS[index].summary)
                    .font(theme.type_.body)
                    .color(theme.colors.text)
                    .wrap(),
            ),
    };
    col()
        .key(format!("{}-detail", card.id()))
        .w_full()
        .gap(18.0)
        .transition(fade())
        .enter_delay(PANE_ENTER_DELAY)
        .child(cover(sample, card, true, theme))
        .child(content.key("zoom-detail-content"))
}

fn cover(sample: &Sample, card: Card, hero: bool, theme: &ResolvedTheme) -> El {
    let id = card.id();
    let radius = if hero {
        theme.radius.lg
    } else {
        theme.radius.md
    };
    el().key(format!("{id}-{}", if hero { "hero" } else { "thumbnail" }))
        .matched(id)
        .motion(if hero { ZOOM_IN } else { ZOOM_OUT })
        .w_full()
        .aspect_ratio(PHOTO_RATIO)
        .radius(radius)
        .clip_rounded(radius)
        .fill(theme.colors.surface)
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(&sample.photos[card.cover()], SurfaceFit::Fill),
        )
        .children(hero.then(|| {
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    std::f32::consts::PI,
                    [
                        (0.20, Color::BLACK.alpha(0.0)),
                        (0.58, Color::BLACK.alpha(0.4)),
                        (1.0, Color::BLACK.alpha(0.88)),
                    ],
                )
        }))
        // Rune paints a matched subtree above the page during its flight.
        .children(hero.then(|| hero_caption(card, theme)))
}

fn hero_caption(card: Card, theme: &ResolvedTheme) -> El {
    col()
        .key("zoom-hero-caption")
        .pin(Some(16.0), None, Some(16.0), Some(14.0))
        .gap(3.0)
        .child(
            text(card.metadata())
                .font(theme.type_.caption)
                .color(Color::WHITE)
                .truncate(),
        )
        .child(
            text(card.title())
                .role("heading")
                .font(theme.type_.page_title)
                .color(Color::WHITE)
                .wrap()
                .max_lines(2),
        )
}
