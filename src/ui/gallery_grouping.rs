//! An isolated Playground story for grouping the gallery's existing cards.
use crate::{
    State,
    client::Document,
    gallery::CARD_HEIGHT,
    theme::{Appearance, ResolvedTheme, ThemeSettings},
};
use rune::{
    Cursor, Cx, Drag, El, Key, Live, LiveRegion, Mods, Phase, ScrollSpec, Spring, Stage, Story,
    Transition, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, Markdown};
use std::{cell::Cell, time::Duration};

mod drag_return;
use drag_return::DragReturn;
mod motion;
use motion::{DragForce, DragPickup, FORCE_RETURN, FORCE_SPRING, GroupingMotion};

pub(crate) const INVENTORY: (&str, &[&str]) = ("Sources/Gallery grouping", &["Sample library"]);

const STAGE_KEY: &str = "grouping-stage";
const SCROLL_KEY: &str = "grouping-scroll";
const PAD: f32 = 16.0;
const GAP: f32 = 14.0;
const DRAG_THRESHOLD: f32 = 6.0;
const SELECTION_HOLD: Duration = Duration::from_millis(450);
const PREVIEW_SPREAD: f32 = 9.0;

const SOURCES: [(&str, &str, &str); 4] = [
    (
        "shoreline",
        "Walking the shoreline",
        "The beach looks different on the way back. Notice how the tide leaves a second, fainter line above the wet sand.\n\n- Watch for shorebirds at the waterline.\n- Mark the time of low tide.",
    ),
    (
        "looking",
        "Learning to look",
        "Pick one spot and return to it in different light. A familiar path makes small changes easier to see.\n\n> Write down one detail you missed on your last visit.",
    ),
    (
        "skies",
        "A guide to dark skies",
        "## After sunset\n\nGive your eyes time to adapt before looking for the faintest stars. A small red light is enough to read a map.\n\nCheck moonrise before choosing a night.",
    ),
    (
        "weather",
        "Reading the weather",
        "Clouds reveal what the forecast leaves out. Look for the direction they move and how their edges change.\n\n- Note the wind at ground level.\n- Compare with the clouds above.",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Card(usize),
    Folder(usize),
}

struct Folder {
    name: String,
    members: Vec<usize>,
    bounds: Live<[f32; 4]>,
}

impl Folder {
    fn new(name: impl Into<String>, members: Vec<usize>) -> Self {
        Self {
            name: name.into(),
            members,
            bounds: Live::new([0.0; 4]),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Carry {
    source: usize,
    cards: Selection,
    target: Option<Tile>,
}

impl Carry {
    fn documents(self) -> impl Iterator<Item = usize> {
        std::iter::once(self.source).chain(self.cards.into_iter().enumerate().filter_map(
            move |(index, selected)| (selected && index != self.source).then_some(index),
        ))
    }
}

type Selection = [bool; SOURCES.len()];
const EMPTY_SELECTION: Selection = [false; SOURCES.len()];

#[derive(Clone, Copy)]
struct Marquee {
    start: [f32; 2],
    previous: Selection,
    additive: bool,
    active: bool,
}

pub(crate) struct Sample {
    render_state: State,
    tiles: Vec<Tile>,
    folders: Vec<Folder>,
    opened: Option<usize>,
    opened_card: Option<usize>,
    selected: Selection,
    selecting: bool,
    selection_anchor: Option<usize>,
    carry: Option<Carry>,
    marquee: Option<Marquee>,
    stage_bounds: Live<[f32; 4]>,
    viewport_bounds: Live<[f32; 4]>,
    card_bounds: [Live<[f32; 4]>; SOURCES.len()],
    drag_pointer: Live<[f32; 2]>,
    drag_force: DragForce,
    preview_bounds: [Live<[f32; 4]>; SOURCES.len()],
    drag_pickup: Option<DragPickup>,
    drag_return: Option<DragReturn>,
    pickup_grab: [f32; 2],
    marquee_bounds: Live<[f32; 4]>,
    grouping_motion: Option<GroupingMotion>,
    reduced_motion: Cell<bool>,
}

impl Sample {
    fn new(settings: ThemeSettings) -> Self {
        let mut render_state = State {
            demo: true,
            ..State::default()
        };
        render_state.appearance.settings = settings;
        for (id, title, excerpt) in SOURCES {
            render_state.library.documents.push(Document {
                id: id.into(),
                title: title.into(),
                kind: "text_document".into(),
                source_key: "grouping-sample".into(),
                ..Document::default()
            });
            render_state
                .reader
                .sources
                .insert(id.into(), ("grouping-sample".into(), excerpt.into()));
        }
        Self {
            render_state,
            tiles: vec![Tile::Folder(0), Tile::Card(1), Tile::Card(2), Tile::Card(3)],
            folders: vec![Folder::new("Field notes", vec![0])],
            opened: None,
            opened_card: None,
            selected: EMPTY_SELECTION,
            selecting: false,
            selection_anchor: None,
            carry: None,
            marquee: None,
            stage_bounds: Live::new([0.0; 4]),
            viewport_bounds: Live::new([0.0; 4]),
            card_bounds: std::array::from_fn(|_| Live::new([0.0; 4])),
            drag_pointer: Live::new([0.0; 2]),
            drag_force: DragForce::default(),
            preview_bounds: std::array::from_fn(|_| Live::new([0.0; 4])),
            drag_pickup: None,
            drag_return: None,
            pickup_grab: [0.0; 2],
            marquee_bounds: Live::new([0.0; 4]),
            grouping_motion: None,
            reduced_motion: Cell::new(false),
        }
    }

    fn document(&self, index: usize) -> &Document {
        &self.render_state.library.documents[index]
    }

    fn visible_selection(&self) -> Selection {
        self.carry.map_or(self.selected, |carry| carry.cards)
    }

    fn gallery_slots(&self) -> Vec<Option<Tile>> {
        if let Some(motion) = &self.grouping_motion {
            motion.slots.clone()
        } else {
            self.tiles.iter().copied().map(Some).collect()
        }
    }

    fn bounds(&self, tile: Tile) -> &Live<[f32; 4]> {
        match tile {
            Tile::Card(index) => &self.card_bounds[index],
            Tile::Folder(index) => &self.folders[index].bounds,
        }
    }

    fn target_at(&self, cards: Selection, point: [f32; 2]) -> Option<Tile> {
        if !contains(self.viewport_bounds.get(), point) {
            return None;
        }
        self.tiles
            .iter()
            .copied()
            .find(|tile| !moves(cards, *tile) && contains(self.bounds(*tile).get(), point))
    }

    fn begin_selection(&mut self, index: usize) {
        self.selecting = true;
        self.selected[index] = true;
        self.selection_anchor = Some(index);
    }

    fn clear_selection(&mut self) {
        self.selecting = false;
        self.selected = EMPTY_SELECTION;
        self.selection_anchor = None;
    }

    fn finish_selection(&mut self, tx: &mut Tx) {
        self.clear_selection();
        tx.instant();
    }

    fn toggle_card(&mut self, index: usize, tx: &mut Tx) {
        if self.selected[index] {
            self.selected[index] = false;
            if self.selection_anchor == Some(index) {
                self.selection_anchor = None;
            }
        } else {
            self.begin_selection(index);
        }
        tx.instant();
    }

    fn select_range(&mut self, index: usize, tx: &mut Tx) {
        let anchor = self
            .selection_anchor
            .or_else(|| {
                self.tiles.iter().find_map(|&tile| match tile {
                    Tile::Card(index) if self.selected[index] => Some(index),
                    _ => None,
                })
            })
            .unwrap_or(index);
        let position = |index| {
            self.tiles
                .iter()
                .position(|tile| *tile == Tile::Card(index))
        };
        if let (Some(start), Some(end)) = (position(anchor), position(index)) {
            self.selected = EMPTY_SELECTION;
            for &tile in &self.tiles[start.min(end)..=start.max(end)] {
                if let Tile::Card(index) = tile {
                    self.selected[index] = true;
                }
            }
            self.selecting = true;
            self.selection_anchor = Some(anchor);
            tx.instant();
        }
    }

    fn click_card(&mut self, index: usize, mods: Mods, tx: &mut Tx) {
        if mods.shift {
            self.select_range(index, tx);
        } else if self.selecting || mods.alt || mods.primary() {
            self.toggle_card(index, tx);
        } else {
            self.open_card(index, tx);
        }
    }

    fn marquee_selection(&mut self, marquee: Marquee, point: [f32; 2]) -> Selection {
        let [x, y] = marquee.start;
        let area = [
            x.min(point[0]),
            y.min(point[1]),
            (x - point[0]).abs().max(1.0),
            (y - point[1]).abs().max(1.0),
        ];
        let [left, top, _, _] = self.stage_bounds.get();
        let [x, y, w, h] = intersection(area, self.viewport_bounds.get());
        self.marquee_bounds.set([x - left, y - top, w, h]);
        let mut cards = if marquee.additive {
            marquee.previous
        } else {
            EMPTY_SELECTION
        };
        for &tile in &self.tiles {
            if let Tile::Card(index) = tile {
                let [_, _, width, height] =
                    intersection([x, y, w, h], self.card_bounds[index].get());
                cards[index] |= width > 0.0 && height > 0.0;
            }
        }
        cards
    }

    fn drag_selection(&mut self, event: &Drag, tx: &mut Tx) {
        let point = event.window_point();
        match event.phase {
            Phase::Down => {
                self.marquee = Some(Marquee {
                    start: point,
                    previous: self.selected,
                    additive: tx.mods().primary(),
                    active: false,
                });
                tx.live_only();
            }
            Phase::Move => {
                let Some(mut marquee) = self.marquee else {
                    return;
                };
                if !marquee.active && event.dx.hypot(event.dy) < DRAG_THRESHOLD {
                    tx.live_only();
                    return;
                }
                let cards = self.marquee_selection(marquee, point);
                if marquee.active && cards == self.selected {
                    tx.live_only();
                } else {
                    marquee.active = true;
                    self.marquee = Some(marquee);
                    self.selected = cards;
                    tx.instant();
                }
            }
            Phase::Up => {
                let Some(marquee) = self.marquee.take() else {
                    return;
                };
                if event.cancelled() {
                    self.selected = marquee.previous;
                } else if marquee.active {
                    self.selected = self.marquee_selection(marquee, point);
                    self.selecting = self.selected != EMPTY_SELECTION;
                    if !marquee.additive {
                        self.selection_anchor = None;
                    }
                } else if !marquee.additive {
                    self.clear_selection();
                }
                tx.instant();
            }
        }
    }

    fn drag(&mut self, source: usize, event: &mut Drag, tx: &mut Tx) {
        let point = event.window_point();
        let over_card = contains(self.viewport_bounds.get(), point)
            && contains(self.card_bounds[source].get(), point);
        let travel = event.dx.hypot(event.dy);
        match event.phase {
            Phase::Down => {
                let mods = tx.mods();
                if !self.selecting && !mods.shift && !mods.alt && !mods.primary() {
                    tx.drag_repeat_after(SELECTION_HOLD);
                }
                tx.live_only();
            }
            Phase::Move if tx.drag_repeat() => {
                if self.carry.is_none() && over_card && travel < DRAG_THRESHOLD {
                    self.begin_selection(source);
                    // The long press has already handled this gesture's click.
                    event.data = 1.0;
                    tx.instant();
                } else {
                    tx.live_only();
                }
            }
            Phase::Move if self.carry.is_some() || travel >= DRAG_THRESHOLD => {
                let cards = self.carry.map_or_else(
                    || {
                        if self.selected[source] {
                            self.selected
                        } else {
                            let mut cards = EMPTY_SELECTION;
                            cards[source] = true;
                            cards
                        }
                    },
                    |carry| carry.cards,
                );
                let carry = Carry {
                    source,
                    cards,
                    target: self.target_at(cards, point),
                };
                let [left, top, _, _] = self.stage_bounds.get();
                self.drag_pointer.set([point[0] - left, point[1] - top]);
                let starting = self.carry.is_none();
                if starting {
                    self.drag_return = None;
                    self.drag_force.reset(point, tx.clock());
                    self.pickup_grab = [event.start_x, event.start_y];
                    for bounds in &self.preview_bounds {
                        bounds.set([0.0; 4]);
                    }
                    let pickup = DragPickup::new(self, carry);
                    if !self.reduced_motion.get() && !pickup.followers.is_empty() {
                        tx.wake_after(Duration::ZERO);
                    }
                    self.drag_pickup = Some(pickup);
                } else if !self.reduced_motion.get() {
                    self.drag_force.sample(point, tx.clock());
                }
                if let Some(pickup) = &self.drag_pickup {
                    pickup.retarget(self.drag_pointer.get(), self.pickup_grab);
                }
                if self.carry == Some(carry) {
                    tx.live_only();
                } else {
                    self.carry = Some(carry);
                    if starting {
                        tx.instant();
                    } else {
                        // A target cue redraw must not reset the live follower springs.
                        tx.animated();
                    }
                }
            }
            Phase::Up => {
                if let Some(carry) = self.carry.take() {
                    if !event.cancelled()
                        && let Some(target) = self.target_at(carry.cards, point)
                    {
                        self.group(carry, target, tx);
                    } else if !self.reduced_motion.get() {
                        self.drag_return = DragReturn::new(self, carry, tx.clock());
                        if self.drag_return.is_some() {
                            tx.wake_after(Duration::ZERO);
                        }
                    }
                    self.drag_pickup = None;
                    tx.instant();
                } else if !event.cancelled() && over_card && event.data == 0.0 {
                    self.click_card(source, tx.mods(), tx);
                }
            }
            _ => tx.live_only(),
        }
    }

    fn group(&mut self, carry: Carry, target: Tile, tx: &mut Tx) {
        let cards = carry.cards;
        let sources = carry.documents();
        let count = selection_count(cards);
        let animate = !self.reduced_motion.get();
        let (announcement, motion) = match target {
            Tile::Folder(index) => {
                let moved = if count == 1 {
                    format!("“{}”", self.document(carry.source).title)
                } else {
                    format!("{count} sources")
                };
                let previous = self.folders[index].members.len();
                let members: Vec<_> = self.folders[index]
                    .members
                    .iter()
                    .copied()
                    .chain(sources)
                    .collect();
                let motion =
                    animate.then(|| GroupingMotion::new(self, index, target, &members, previous));
                self.folders[index].members = members;
                (
                    format!("Moved {moved} to {}.", self.folders[index].name),
                    motion,
                )
            }
            Tile::Card(index) => {
                let next = self.folders.len();
                let name = if next == 1 {
                    "New Collection".into()
                } else {
                    format!("New Collection {next}")
                };
                // Keep the grabbed card in front when the drag stack becomes the folder previews.
                let members: Vec<_> = sources.chain(std::iter::once(index)).collect();
                let motion = animate.then(|| GroupingMotion::new(self, next, target, &members, 0));
                self.folders.push(Folder::new(&name, members));
                for tile in &mut self.tiles {
                    if *tile == target {
                        *tile = Tile::Folder(next);
                        break;
                    }
                }
                (
                    format!("Created {name} with {} sources.", count + 1),
                    motion,
                )
            }
        };
        self.grouping_motion = motion;
        if self.grouping_motion.is_some() {
            tx.wake_after(Duration::ZERO);
        }
        self.tiles.retain(|&tile| !moves(cards, tile));
        self.clear_selection();
        tx.announce(announcement, LiveRegion::Polite);
    }

    fn open_folder(&mut self, index: usize, tx: &mut Tx) {
        self.grouping_motion = None;
        self.drag_return = None;
        self.clear_selection();
        self.opened = Some(index);
        tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
        tx.focus("grouping-back", tx.by_keys());
        tx.instant();
    }

    fn open_card(&mut self, index: usize, tx: &mut Tx) {
        self.grouping_motion = None;
        self.drag_return = None;
        self.opened_card = Some(index);
        tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
        tx.focus("grouping-back", tx.by_keys());
        tx.instant();
    }

    fn back(&mut self, tx: &mut Tx) {
        if let Some(index) = self.opened_card.take() {
            let key = format!("grouping-card-{index}");
            tx.scroll_into_view_in(SCROLL_KEY, &key);
            tx.focus(key, tx.by_keys());
            tx.instant();
            return;
        }
        if let Some(index) = self.opened.take() {
            tx.focus(format!("grouping-folder-{index}"), tx.by_keys());
            tx.scroll_into_view_in(SCROLL_KEY, format!("grouping-folder-{index}"));
            tx.instant();
        }
    }

    fn poll_motion(&mut self, now: f64, tx: &mut Tx) -> bool {
        let return_finished = self.drag_return.as_mut().is_some_and(|motion| {
            self.reduced_motion.get() || motion.finished(now, self.stage_bounds.get(), &self.card_bounds, tx)
        });
        if return_finished {
            self.drag_return = None;
            tx.instant();
        }
        let pickup_changed = match (&mut self.drag_pickup, self.carry) {
            (Some(pickup), Some(carry)) => pickup.poll(
                now,
                self.preview_bounds[carry.source].get()[2] > 0.0,
                self.drag_pointer.get(),
                self.pickup_grab,
                tx,
            ),
            _ => false,
        };
        let Some(motion) = &mut self.grouping_motion else {
            return pickup_changed || return_finished;
        };
        let [_, _, width, _] = self.folders[motion.folder].bounds.get();
        if self.reduced_motion.get() || motion.width_changed(width) {
            self.grouping_motion = None;
            tx.instant();
            return true;
        }
        if motion.finished(now) {
            self.grouping_motion = None;
            tx.animated();
            return true;
        }
        motion.start_when_drawn(now, tx) || pickup_changed || return_finished
    }
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

fn intersection([x, y, w, h]: [f32; 4], [left, top, width, height]: [f32; 4]) -> [f32; 4] {
    let start_x = x.max(left);
    let start_y = y.max(top);
    [
        start_x,
        start_y,
        ((x + w).min(left + width) - start_x).max(0.0),
        ((y + h).min(top + height) - start_y).max(0.0),
    ]
}

fn moves(cards: Selection, tile: Tile) -> bool {
    matches!(tile, Tile::Card(index) if cards[index])
}

fn selection_count(cards: Selection) -> usize {
    cards.into_iter().filter(|&selected| selected).count()
}

pub(crate) fn story() -> Story<Sample> {
    Story::from_real(
        INVENTORY.0,
        |real: &State| {
            Sample::new(ThemeSettings {
                appearance: Appearance::System,
                ..real.appearance.settings
            })
        },
        view,
    )
    .stage(Stage::Center)
    .poll(Sample::poll_motion)
    .variant("Sample library", |_| {})
}

fn view(sample: &Sample, cx: &mut Cx<Sample>) -> El {
    sample.reduced_motion.set(cx.is_reduced_motion());
    let theme = ResolvedTheme::get(sample.render_state.appearance.settings, cx.system_dark());
    cx.foreground(theme.colors.text);
    let width = cx
        .layout_size(STAGE_KEY)
        .map_or(920.0, |[width, _]| width)
        .min(1020.0);
    let columns = match width {
        w if w >= 900.0 => 4,
        w if w >= 650.0 => 3,
        w if w >= 346.0 => 2,
        _ => 1,
    };
    let card_width = ((width - 2.0 * PAD - (columns - 1) as f32 * GAP) / columns as f32).max(1.0);
    let count = selection_count(sample.visible_selection());
    let folder = sample.opened.map(|index| &sample.folders[index]);
    let document = sample.opened_card.map(|index| sample.document(index));
    let tiles: Vec<_> = if let Some(folder) = folder {
        folder
            .members
            .iter()
            .copied()
            .map(|index| Some(Tile::Card(index)))
            .collect()
    } else {
        sample.gallery_slots()
    };

    let header = col()
        .w_full()
        .max_w(1020.0)
        .px(PAD)
        .py(PAD)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .children((folder.is_some() || document.is_some()).then(|| {
                    Button::new("Back")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(Sample::back)
                        .build(&theme.kit)
                        .key("grouping-back")
                }))
                .child(
                    text(document.map_or_else(
                        || folder.map_or("Gallery grouping", |folder| folder.name.as_str()),
                        |document| document.title.as_str(),
                    ))
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate()
                        .role("heading")
                        .font(theme.type_.section)
                        .color(theme.colors.heading),
                )
                .children((count > 0).then(|| {
                    text(format!("{count} selected"))
                        .key("grouping-selection-count")
                        .font(theme.type_.small)
                        .color(theme.colors.text)
                }))
                .child(if sample.selecting {
                    Button::new("Done")
                        .on_press_tx(Sample::finish_selection)
                        .build(&theme.kit)
                        .help("Click or Option-click to toggle cards. Shift-click selects a range.")
                        .key("grouping-done")
                } else {
                    Button::new("Reset")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(|sample: &mut Sample, tx| {
                            *sample = Sample::new(sample.render_state.appearance.settings);
                            tx.scroll_to_instant(SCROLL_KEY, 0.0, 0.0);
                            tx.instant();
                        })
                        .build(&theme.kit)
                        .key("grouping-reset")
                }),
        )
        .children(document.is_none().then(|| {
            text(folder.map_or_else(
                || {
                    "Hold a card or drag from empty space to select. Drop onto a folder or another card to group.".into()
                },
                |folder| {
                    format!(
                        "{} {}",
                        folder.members.len(),
                        if folder.members.len() == 1 {
                            "source"
                        } else {
                            "sources"
                        }
                    )
                },
            ))
            .font(theme.type_.small)
            .color(theme.colors.muted)
            .wrap()
        }));

    let viewport = col()
        .key(SCROLL_KEY)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .drawn_rect_into(&sample.viewport_bounds)
        .child(if let Some(index) = sample.opened_card {
            col()
                .key("grouping-document")
                .w_full()
                .max_w(620.0)
                .padding(24.0)
                .child(
                    Markdown::new(SOURCES[index].2)
                        .tasks_read_only()
                        .build(&theme.kit),
                )
        } else {
            row()
                .w_full()
                .max_w(1020.0)
                .px(PAD)
                .pt(8.0)
                .pb(PAD)
                .flex_wrap()
                .items_start()
                .gap(GAP)
                .children(tiles.iter().map(|slot| {
                    match slot {
                        Some(tile) => tile_view(sample, *tile, card_width, theme),
                        None => el()
                            .size(card_width, CARD_HEIGHT)
                            .inert()
                            .transition(Transition::none()),
                    }
                }))
        });
    let viewport = if folder.is_none() && document.is_none() {
        viewport.on_drag(|sample: &mut Sample, event, tx| sample.drag_selection(event, tx))
    } else {
        viewport
    };

    col()
        .key(STAGE_KEY)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme.colors.page)
        .clip_rounded(0.0)
        .items_center()
        .drawn_rect_into(&sample.stage_bounds)
        .on_key(|sample: &mut Sample, event, tx| {
            if event.key == Key::Escape && sample.selecting {
                sample.finish_selection(tx);
                return true;
            }
            false
        })
        .child(header)
        .child(viewport)
        .children(sample.marquee.filter(|marquee| marquee.active).map(|_| {
            el().key("grouping-marquee")
                .pin(Some(0.0), Some(0.0), None, None)
                .live_rect(&sample.marquee_bounds)
                .fill(theme.colors.focus.alpha(0.13))
                .border(1.0, theme.colors.focus)
                .radius(3.0)
                .inert()
                .a11y_hidden()
        }))
        .children(
            sample.drag_return.as_ref().map(|motion| motion.view(sample, theme)),
        )
        .children(
            sample
                .carry
                .map(|carry| drag_preview(sample, carry, card_width, theme)),
        )
}

fn tile_view(sample: &Sample, tile: Tile, width: f32, theme: &ResolvedTheme) -> El {
    let selected = moves(sample.visible_selection(), tile);
    let carrying = sample.carry.is_some() && selected;
    let returning = matches!(tile, Tile::Card(index) if sample.drag_return.as_ref().is_some_and(|motion| motion.contains(index)));
    let target = sample.carry.is_some_and(|carry| carry.target == Some(tile));
    let base = el()
        .size(width, CARD_HEIGHT)
        .radius(theme.radius.lg)
        .animate_layout()
        .motion(Spring::new(0.24, 0.0))
        .transition(Transition::none())
        .drawn_rect_into(sample.bounds(tile));
    let tile_view = match tile {
        Tile::Card(index) => {
            let face = if carrying || returning {
                el().w_full()
                    .h_full()
                    .radius(theme.surface.radius)
                    .border(0.5, theme.surface.border.alpha(0.55))
                    .inert()
            } else {
                card_face(sample, index, width, theme)
            };
            let card = base
                .key(format!("grouping-card-{index}"))
                .label(&sample.document(index).title)
                .child(face.transition(Transition::none()));
            if sample.opened.is_none() {
                let card = if sample.selecting {
                    card.role("checkbox").checked(selected)
                } else {
                    card.role("button").help("Click to open. Hold to select.")
                };
                card.cursor(if carrying {
                    Cursor::Grabbing
                } else {
                    Cursor::Grab
                })
                .focusable(true)
                .focus_ring(2.0, 2.0, theme.colors.focus)
                .on_key(move |sample: &mut Sample, event, tx| {
                    if event.key == Key::Enter
                        || matches!(&event.key, Key::Text(text) if text == " ")
                    {
                        if !tx.key_repeat() {
                            if event.key == Key::Enter {
                                sample.click_card(index, event.mods, tx);
                            } else {
                                sample.toggle_card(index, tx);
                            }
                        }
                        return true;
                    }
                    false
                })
                .on_drag(move |sample: &mut Sample, event, tx| sample.drag(index, event, tx))
                .children((selected && !carrying).then(|| {
                    el().key(format!("grouping-selected-{index}"))
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(theme.radius.lg)
                        .border(2.0, theme.colors.focus)
                        .inert()
                        .a11y_hidden()
                }))
            } else {
                card.role("button")
                    .cursor(Cursor::Pointer)
                    .focusable(true)
                    .focus_ring(2.0, 2.0, theme.colors.focus)
                    .on_press_tx(move |sample: &mut Sample, tx| sample.open_card(index, tx))
            }
        }
        Tile::Folder(index) => {
            let folder = &sample.folders[index];
            let id = format!("grouping-folder-{index}");
            let (artwork, count) = motion::folder_artwork(sample, index, width, theme);
            base.key(id)
                .paint_order(1)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("{} · {count}", folder.name))
                .focusable(true)
                .focus_ring(2.0, 0.0, theme.colors.focus)
                .on_press_tx(move |sample: &mut Sample, tx| sample.open_folder(index, tx))
                .child(artwork.inert())
        }
    };
    tile_view.children(target.then(|| {
        let action = match tile {
            Tile::Card(_) => "Create collection",
            Tile::Folder(_) => "Move into folder",
        };
        el().key("grouping-drop-target")
            .transition(Transition::none())
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(theme.radius.lg)
            .border(2.0, theme.colors.accent)
            .fill(theme.colors.accent.alpha(0.09))
            .inert()
            .a11y_hidden()
            .child(
                text(action)
                    .pin(None, Some(10.0), Some(10.0), None)
                    .raise()
                    .transition(Transition::none())
                    .font(theme.type_.caption)
                    .color(theme.colors.text)
                    .px(8.0)
                    .py(5.0)
                    .radius(theme.radius.sm)
                    .fill(theme.colors.surface.mix(theme.colors.accent, 0.12))
                    .shadow(2.0, 8.0, theme.surface.shadow),
            )
    }))
}

fn drag_preview(sample: &Sample, carry: Carry, width: f32, theme: &ResolvedTheme) -> El {
    let [grab_x, grab_y] = sample.pickup_grab;
    let reduced = sample.reduced_motion.get();
    let lead = lifted_card(sample, carry.source, width, theme, "grouping-drag-preview")
        .offset(-grab_x, -grab_y)
        .origin(grab_x / width, grab_y / CARD_HEIGHT);
    let lead = if reduced {
        lead
    } else {
        lead.live_scale(
            sample
                .drag_force
                .scale
                .smooth(FORCE_SPRING)
                .rest(FORCE_RETURN),
        )
    };

    el().key("grouping-drag-stack")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .inert()
        .a11y_hidden()
        .children(
            sample
                .drag_pickup
                .iter()
                .flat_map(|pickup| {
                    let spring = pickup.spring();
                    pickup
                        .followers
                        .iter()
                        .rev()
                        .map(move |follower| (spring, follower))
                })
                .map(|(spring, follower)| {
                    let card = lifted_card(
                        sample,
                        follower.document,
                        width,
                        theme,
                        format!("grouping-drag-card-{}", follower.document),
                    );
                    let position = if reduced {
                        (&follower.position).into()
                    } else {
                        follower.position.smooth(spring)
                    };
                    el().key(format!("grouping-drag-slot-{}", follower.document))
                        .pin(Some(0.0), Some(0.0), None, None)
                        .size(width, CARD_HEIGHT)
                        .live_offset(position)
                        .child(card)
                }),
        )
        .child(
            el().key("grouping-drag-lead")
                .pin(Some(0.0), Some(0.0), None, None)
                .size(width, CARD_HEIGHT)
                .live_offset(&sample.drag_pointer)
                .child(lead),
        )
}

fn lifted_card(
    sample: &Sample,
    index: usize,
    width: f32,
    theme: &ResolvedTheme,
    key: impl Into<String>,
) -> El {
    el().key(key)
        .size(width, CARD_HEIGHT)
        .radius(theme.surface.radius)
        .shadow(4.0, 16.0, theme.surface.shadow)
        .drawn_rect_into(&sample.preview_bounds[index])
        .child(card_face(sample, index, width, theme))
}

fn card_face(sample: &Sample, index: usize, width: f32, theme: &ResolvedTheme) -> El {
    super::gallery::source_card_face(
        &sample.render_state,
        sample.document(index),
        width,
        false,
        theme,
        None,
    )
    .inert()
}
