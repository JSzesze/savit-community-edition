//! Pointer selection and collection assignment for the real, virtualized Gallery.
use crate::{
    Document, State, collections::Query, gallery::CARD_HEIGHT, import_feedback::LibraryEntry,
    organization::Operation, theme::ResolvedTheme,
};
use rune::{
    Cursor, Drag, El, Live, LiveRegion, Mods, Phase, Spring, Transition, Tx, el, row, text,
};
use rune_kit::{Button, ButtonVariant, Toast, ToastRegion};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const THRESHOLD: f32 = 6.0;
const HOLD: Duration = Duration::from_millis(450);
const RETURN: f64 = 0.34;
const FOLLOW: Spring = Spring::new(0.22, 0.0);
const SETTLE: Spring = Spring::new(0.27, 0.0);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Target {
    Source(String),
    Collection(String),
}

pub(crate) struct Grouping {
    pub(crate) reduced_motion: Cell<bool>,
    selected: HashSet<String>,
    selecting: bool,
    anchor: Option<String>,
    bounds: RefCell<HashMap<Target, Weak<Live<[f32; 4]>>>>,
    stage: Live<[f32; 4]>,
    viewport: Live<[f32; 4]>,
    pointer: Live<[f32; 2]>,
    marquee: Option<Marquee>,
    suppress_press: Option<String>,
    marquee_rect: Live<[f32; 4]>,
    drag: Option<DragStack>,
    pending: Option<Operation>,
    notice: Option<Notice>,
}

impl Default for Grouping {
    fn default() -> Self {
        Self {
            reduced_motion: Cell::new(false),
            selected: HashSet::new(),
            selecting: false,
            anchor: None,
            bounds: RefCell::new(HashMap::new()),
            stage: Live::new([0.0; 4]),
            viewport: Live::new([0.0; 4]),
            pointer: Live::new([0.0; 2]),
            marquee: None,
            suppress_press: None,
            marquee_rect: Live::new([0.0; 4]),
            drag: None,
            pending: None,
            notice: None,
        }
    }
}
struct Marquee {
    start: [f32; 2],
    before: HashSet<String>,
    selecting: bool,
    additive: bool,
    moved: bool,
}

struct DragStack {
    workspace: String,
    cards: Vec<Preview>,
    target: Option<Target>,
    grab: [f32; 2],
    followers_ready: bool,
    drop_slot: Option<([f32; 2], f32)>,
    motion: Motion,
}

enum Motion {
    Carry,
    Saving,
    Return { start_by: f64, end: Option<f64> },
    Land { end: f64, collection: String },
}

struct Preview {
    document: Document,
    home: Rc<Live<[f32; 4]>>,
    drawn: Live<[f32; 4]>,
    at: Live<[f32; 2]>,
    scale: Live<f32>,
    opacity: Live<f32>,
    width: f32,
}

enum Notice {
    Saved(String),
    Failed(String, Option<Operation>),
}

impl Grouping {
    pub(crate) fn saving(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn landing(&self) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|drag| matches!(drag.motion, Motion::Land { .. }))
    }

    pub(crate) fn clear_gesture(&mut self) {
        self.selected.clear();
        self.selecting = false;
        self.anchor = None;
        self.marquee = None;
        self.suppress_press = None;
        self.drag = None;
    }

    fn bounds(&self, id: Target) -> Rc<Live<[f32; 4]>> {
        let mut bounds = self.bounds.borrow_mut();
        if let Some(lease) = bounds.get(&id).and_then(Weak::upgrade) {
            return lease;
        }
        bounds.retain(|_, lease| lease.strong_count() > 0);
        let lease = Rc::new(Live::new([0.0; 4]));
        bounds.insert(id, Rc::downgrade(&lease));
        lease
    }

    fn local(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [left, top, _, _] = self.stage.get();
        [x - left, y - top]
    }

    fn return_cards(&mut self, tx: &mut Tx) {
        if self.reduced_motion.get() {
            self.drag = None;
            tx.instant();
            return;
        }
        let [left, top, _, _] = self.stage.get();
        if let Some(drag) = &mut self.drag {
            drag.target = None;
            drag.cards.retain(|card| card.drawn.get()[2] > 0.0);
            if drag.cards.is_empty() {
                self.drag = None;
            } else {
                for card in &mut drag.cards {
                    let [x, y, width, _] = card.drawn.get();
                    card.at.snap([x - left, y - top]);
                    card.scale.snap(width / card.width);
                    card.drawn.set([0.0; 4]);
                }
                drag.motion = Motion::Return {
                    start_by: tx.clock() + 0.10,
                    end: None,
                };
                tx.wake_after(Duration::ZERO);
            }
        }
        tx.instant();
    }

    pub(crate) fn interrupt(&mut self) {
        self.clear_gesture();
        if let Some(operation) = self.pending.take() {
            self.notice = Some(Notice::Failed(
                "Saving was interrupted. Retry to check whether the collection was saved.".into(),
                Some(operation),
            ));
        }
    }

    pub(crate) fn write_saved(&mut self, id: Option<String>, tx: &mut Tx) {
        self.pending = None;
        self.selected.clear();
        self.selecting = false;
        self.anchor = None;
        self.notice = id.clone().map(Notice::Saved);
        if self.reduced_motion.get() {
            self.drag = None;
        } else if let (Some(drag), Some(collection)) = (&mut self.drag, id) {
            let end = tx.clock() + 0.34;
            drag.motion = Motion::Land { end, collection };
            for card in &drag.cards {
                card.opacity.set(0.0);
            }
            tx.wake_at(end);
        }
        tx.announce("Collection saved", LiveRegion::Polite);
        tx.animated();
    }

    pub(crate) fn write_failed(&mut self, message: String, tx: &mut Tx) {
        if let Some(operation) = self.pending.take() {
            self.notice = Some(Notice::Failed(message, Some(operation)));
        }
        self.return_cards(tx);
    }

    pub(crate) fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let [left, top, _, _] = self.stage.get();
        let done = match &mut drag.motion {
            Motion::Carry if !drag.followers_ready && drag.cards.len() > 1 => {
                if drag
                    .cards
                    .iter()
                    .skip(1)
                    .any(|card| card.drawn.get()[2] > 0.0)
                {
                    drag.followers_ready = true;
                    drag.follow(self.pointer.get(), self.reduced_motion.get());
                } else {
                    tx.wake_after(Duration::ZERO);
                }
                false
            }
            Motion::Return { start_by, end } => {
                if self.reduced_motion.get() {
                    true
                } else if let Some(until) = end {
                    for card in &drag.cards {
                        let [x, y, width, _] = card.home.get();
                        if width > 0.0 {
                            card.at.set([x - left, y - top]);
                        }
                    }
                    tx.wake_at(*until);
                    now >= *until
                } else if drag.cards.iter().any(|card| card.drawn.get()[2] > 0.0) {
                    for card in &drag.cards {
                        let [x, y, _, _] = card.home.get();
                        card.at.set([x - left, y - top]);
                        card.scale.set(1.0);
                    }
                    let until = now + RETURN;
                    *end = Some(until);
                    tx.wake_at(until);
                    false
                } else {
                    tx.wake_after(Duration::ZERO);
                    now >= *start_by
                }
            }
            Motion::Land { end, .. } => {
                tx.wake_at(*end);
                now >= *end || self.reduced_motion.get()
            }
            _ => false,
        };
        if done {
            self.drag = None;
            tx.instant();
        }
        done
    }

    fn hides(&self, id: &str) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|drag| drag.cards.iter().any(|card| card.document.id == id))
    }

    fn targeted(&self, target: &Target) -> bool {
        self.drag.as_ref().is_some_and(|drag| {
            matches!(drag.motion, Motion::Carry) && drag.target.as_ref() == Some(target)
        })
    }
}

impl DragStack {
    fn follow(&self, pointer: [f32; 2], reduced: bool) {
        for (index, card) in self.cards.iter().enumerate() {
            if index > 0 && !self.followers_ready {
                continue;
            }
            let spread = index.min(3) as f32 * 9.0;
            let at = [
                pointer[0] - self.grab[0] + spread,
                pointer[1] - self.grab[1] + spread,
            ];
            if reduced {
                card.at.snap(at);
            } else {
                card.at.set(at);
            }
        }
    }
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    w > 0.0 && h > 0.0 && px >= x && px < x + w && py >= y && py < y + h
}

fn box_between([x, y]: [f32; 2], [a, b]: [f32; 2]) -> [f32; 4] {
    [x.min(a), y.min(b), (x - a).abs(), (y - b).abs()]
}

impl State {
    pub(crate) fn grouping_scope(&self) -> bool {
        self.is_gallery()
            && !self.library.trash
            && self.library.active_folder_id().is_none()
            && self.search.edit.text.trim().is_empty()
    }

    fn can_group_cards(&self) -> bool {
        self.grouping_scope()
            && !self.organization.busy
            && !self.connection.busy
            && self.library_available()
    }

    pub(crate) fn gallery_entries(&self) -> Vec<LibraryEntry<'_>> {
        let mut entries = self.library_entries();
        if self.grouping_scope() {
            let assigned: HashSet<_> = self
                .library
                .collections
                .iter()
                .filter(|c| {
                    self.library
                        .workspace
                        .as_ref()
                        .is_none_or(|ws| *ws == c.workspace_id)
                })
                .flat_map(|c| {
                    c.query
                        .assigned_document_ids
                        .iter()
                        .flatten()
                        .map(String::as_str)
                })
                .collect();
            entries.retain(|entry| !matches!(entry, LibraryEntry::Document(doc, _) if assigned.contains(doc.id.as_str())));
        }
        entries
    }

    pub(crate) fn clear_gallery_selection(&mut self, tx: &mut Tx) -> bool {
        if !self.is_gallery() || self.gallery.grouping.saving() {
            return false;
        }
        let group = &mut self.gallery.grouping;
        if group.selecting {
            group.clear_gesture();
            tx.instant();
            true
        } else {
            false
        }
    }

    fn card_click(&mut self, id: &str, mods: Mods, tx: &mut Tx) {
        if !self.can_group_cards()
            || (!self.gallery.grouping.selecting && !mods.alt && !mods.primary() && !mods.shift)
        {
            self.open_gallery_document(id.to_owned(), tx);
            return;
        }
        if mods.shift {
            let ids: Vec<_> = self
                .gallery_entries()
                .into_iter()
                .filter_map(|entry| match entry {
                    LibraryEntry::Document(document, _) => Some(document.id.clone()),
                    _ => None,
                })
                .collect();
            let anchor = self.gallery.grouping.anchor.as_deref().unwrap_or(id);
            if let (Some(start), Some(end)) = (
                ids.iter().position(|value| value == anchor),
                ids.iter().position(|value| value == id),
            ) {
                self.gallery.grouping.selected = ids[start.min(end)..=start.max(end)]
                    .iter()
                    .cloned()
                    .collect();
            }
            self.gallery
                .grouping
                .anchor
                .get_or_insert_with(|| id.to_owned());
        } else {
            let group = &mut self.gallery.grouping;
            if !group.selected.remove(id) {
                group.selected.insert(id.to_owned());
                group.anchor = Some(id.to_owned());
            }
        }
        self.gallery.grouping.selecting = !self.gallery.grouping.selected.is_empty();
        tx.instant();
    }

    fn drop_target(&self, point: [f32; 2]) -> Option<Target> {
        let group = &self.gallery.grouping;
        let drag = group.drag.as_ref()?;
        if !contains(group.viewport.get(), point) {
            return None;
        }
        group.bounds.borrow().iter().find_map(|(target, rect)| {
            if !rect
                .upgrade()
                .is_some_and(|rect| contains(rect.get(), point))
            {
                return None;
            }
            let eligible = match target {
                Target::Source(id) => {
                    !drag.cards.iter().any(|card| card.document.id == *id)
                        && self.library.document(id).is_some_and(|doc| {
                            doc.workspace_id.as_deref() == Some(&drag.workspace)
                                && self.library.visible(doc)
                        })
                }
                Target::Collection(id) => self
                    .library
                    .collections
                    .iter()
                    .any(|c| &c.id == id && c.workspace_id == drag.workspace),
            };
            eligible.then(|| target.clone())
        })
    }

    fn begin_drag(&mut self, id: &str, event: &Drag) -> bool {
        let Some(document) = self.library.document(id) else {
            return false;
        };
        let Some(workspace) = document.workspace_id.clone() else {
            return false;
        };
        let group = &self.gallery.grouping;
        let follow_selection = group.selected.contains(id);
        let ids = std::iter::once(id).chain(
            group
                .selected
                .iter()
                .map(String::as_str)
                .filter(|selected| follow_selection && *selected != id),
        );
        let [left, top, _, _] = group.stage.get();
        let pointer = group.local(event.window_point());
        let grab = [event.start_x, event.start_y];
        let cards: Vec<_> = ids
            .filter_map(|source| {
                let document = self.library.document(source)?;
                if !self.library.visible(document)
                    || document.workspace_id.as_deref() != Some(&workspace)
                {
                    return None;
                }
                let home = group.bounds(Target::Source(source.to_owned()));
                let [x, y, width, _] = home.get();
                // A selected source can be offscreen but must still be included in the write.
                let width = if width > 0.0 {
                    width
                } else {
                    crate::gallery::card_width(self.gallery.width)
                };
                let at = if source == id || home.get()[2] == 0.0 {
                    [pointer[0] - grab[0], pointer[1] - grab[1]]
                } else {
                    [x - left, y - top]
                };
                Some(Preview {
                    document: document.clone(),
                    home,
                    drawn: Live::new([0.0; 4]),
                    at: Live::new(at),
                    scale: Live::new(1.0),
                    opacity: Live::new(1.0),
                    width,
                })
            })
            .collect();
        if cards.is_empty() {
            return false;
        }
        // Never silently omit a selected source from another workspace.
        if follow_selection && cards.len() != group.selected.len() {
            self.gallery.grouping.notice = Some(Notice::Failed(
                "Select sources from one workspace to group them.".into(),
                None,
            ));
            return false;
        }
        self.gallery.grouping.drag = Some(DragStack {
            workspace,
            cards,
            target: None,
            grab,
            followers_ready: self.gallery.grouping.reduced_motion.get(),
            drop_slot: None,
            motion: Motion::Carry,
        });
        true
    }

    fn drag_card(&mut self, id: &str, event: &mut Drag, tx: &mut Tx) {
        let travel = event.dx.hypot(event.dy);
        match event.phase {
            Phase::Down => {
                self.gallery.grouping.suppress_press = None;
                if self.can_group_cards()
                    && !self.gallery.grouping.selecting
                    && tx.mods() == Mods::default()
                {
                    tx.drag_repeat_after(HOLD);
                }
                tx.live_only();
            }
            Phase::Move if tx.drag_repeat() => {
                if travel < THRESHOLD
                    && self.can_group_cards()
                    && self.gallery.grouping.drag.is_none()
                {
                    self.gallery.grouping.selected.insert(id.to_owned());
                    self.gallery.grouping.selecting = true;
                    self.gallery.grouping.anchor = Some(id.to_owned());
                    self.gallery.grouping.suppress_press = Some(id.to_owned());
                    tx.instant();
                } else {
                    tx.live_only();
                }
            }
            Phase::Move if travel >= THRESHOLD && self.can_group_cards() => {
                let carrying = self
                    .gallery
                    .grouping
                    .drag
                    .as_ref()
                    .is_some_and(|drag| matches!(drag.motion, Motion::Carry));
                if !carrying && !self.begin_drag(id, event) {
                    self.gallery.grouping.suppress_press = Some(id.to_owned());
                    return;
                }
                self.gallery.grouping.suppress_press = Some(id.to_owned());
                let point = event.window_point();
                let target = self.drop_target(point);
                let group = &mut self.gallery.grouping;
                let pointer = group.local(point);
                group.pointer.set(pointer);
                if let Some(drag) = &mut group.drag {
                    drag.follow(pointer, group.reduced_motion.get());
                    if !carrying || drag.target != target {
                        drag.target = target;
                        tx.instant();
                        if !carrying {
                            tx.wake_after(Duration::ZERO);
                        }
                    } else {
                        tx.live_only();
                    }
                }
            }
            Phase::Up => {
                let carrying = self
                    .gallery
                    .grouping
                    .drag
                    .as_ref()
                    .is_some_and(|drag| matches!(drag.motion, Motion::Carry));
                if carrying {
                    if !event.cancelled()
                        && self.can_group_cards()
                        && let Some(target) = self.drop_target(event.window_point())
                    {
                        self.assign_drag(target, tx);
                    } else {
                        self.gallery.grouping.return_cards(tx);
                    }
                } else if travel >= THRESHOLD {
                    self.gallery.grouping.suppress_press = Some(id.to_owned());
                }
            }
            _ => tx.live_only(),
        }
    }

    fn assign_drag(&mut self, target: Target, tx: &mut Tx) {
        let group = &self.gallery.grouping;
        let Some(drag) = &group.drag else { return };
        let mut ids: Vec<_> = drag
            .cards
            .iter()
            .map(|card| card.document.id.clone())
            .collect();
        let operation = match &target {
            Target::Collection(id) => Operation::CollectionAssign {
                id: id.clone(),
                document_ids: ids,
            },
            Target::Source(id) => {
                ids.insert(0, id.clone());
                let mut name = "New Collection".to_owned();
                let mut number = 2;
                while self
                    .library
                    .collections
                    .iter()
                    .any(|c| c.workspace_id == drag.workspace && c.name == name)
                {
                    name = format!("New Collection {number}");
                    number += 1;
                }
                Operation::CollectionCreate {
                    workspace_id: drag.workspace.clone(),
                    name,
                    query: Query {
                        tag_match: "all".into(),
                        assigned_document_ids: Some(ids),
                        assigned_only: Some(true),
                        ..Default::default()
                    },
                    request_id: format!(
                        "gallery-{}-{}",
                        std::process::id(),
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                    ),
                }
            }
        };
        let new_collection = matches!(target, Target::Source(_));
        let [x, y, width, _] = group.bounds(target).get();
        let [left, top] = group.local([x, y]);
        let group = &mut self.gallery.grouping;
        if let Some(drag) = &mut group.drag {
            drag.motion = Motion::Saving;
            drag.drop_slot = new_collection.then_some(([left, top], width));
            drag.target = None;
            for (index, card) in drag.cards.iter().enumerate() {
                let spread = index.min(3) as f32 * 5.0;
                card.at
                    .set([left + width * 0.14 + spread, top + 28.0 + spread]);
                card.scale.set(0.72);
            }
        }
        group.pending = Some(operation.clone());
        group.notice = None;
        self.write_organization_operation(operation, tx);
        tx.animated();
    }

    fn marquee(&mut self, event: &Drag, tx: &mut Tx) {
        if !self.can_group_cards() {
            return;
        }
        let point = event.window_point();
        let group = &mut self.gallery.grouping;
        match event.phase {
            Phase::Down => {
                group.marquee = Some(Marquee {
                    start: point,
                    before: group.selected.clone(),
                    selecting: group.selecting,
                    additive: tx.mods().primary() || tx.mods().shift,
                    moved: false,
                });
                tx.live_only();
            }
            Phase::Move if event.dx.hypot(event.dy) >= THRESHOLD => {
                let Some(marquee) = &mut group.marquee else {
                    return;
                };
                marquee.moved = true;
                let [x, y, w, h] = box_between(marquee.start, point);
                let [left, top, _, _] = group.stage.get();
                group.marquee_rect.set([x - left, y - top, w, h]);
                let mut selected = if marquee.additive {
                    marquee.before.clone()
                } else {
                    HashSet::new()
                };
                for (target, lease) in group.bounds.borrow().iter() {
                    let (Target::Source(id), Some(rect)) = (target, lease.upgrade()) else {
                        continue;
                    };
                    let [a, b, width, height] = rect.get();
                    let touch = width > 0.0
                        && height > 0.0
                        && a < x + w
                        && x < a + width
                        && b < y + h
                        && y < b + height;
                    if touch {
                        selected.insert(id.clone());
                    }
                }
                group.selected = selected;
                group.selecting = !group.selected.is_empty();
                tx.instant();
            }
            Phase::Up => {
                if let Some(marquee) = group.marquee.take() {
                    if event.cancelled() {
                        group.selected = marquee.before;
                        group.selecting = marquee.selecting;
                    } else if !marquee.moved && !marquee.additive {
                        group.selected.clear();
                        group.selecting = false;
                    }
                    group.anchor = None;
                    tx.instant();
                }
            }
            _ => tx.live_only(),
        }
    }
}

pub(super) fn viewport(state: &State, view: El) -> El {
    if state.grouping_scope() {
        view.drawn_rect_into(&state.gallery.grouping.viewport)
            .on_drag(|s: &mut State, event, tx| s.marquee(event, tx))
    } else {
        view
    }
}

fn target_hint(label: &'static str, theme: &ResolvedTheme) -> El {
    el().key("gallery-grouping-target")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(theme.surface.radius)
        .border(2.0, theme.colors.accent)
        .fill(theme.colors.accent.alpha(0.09))
        .inert()
        .a11y_hidden()
        .child(
            text(label)
                .pin(None, Some(10.0), Some(10.0), None)
                .font(theme.type_.caption)
                .color(theme.colors.text)
                .px(8.0)
                .py(5.0)
                .radius(theme.radius.sm)
                .fill(theme.colors.accent_soft),
        )
}

pub(super) fn card(
    state: &State,
    document: &Document,
    tile: El,
    face: El,
    theme: &ResolvedTheme,
) -> El {
    if !state.grouping_scope() {
        let id = document.id.clone();
        return tile
            .on_press_tx(move |s: &mut State, tx| s.open_gallery_document(id.clone(), tx))
            .child(face);
    }
    let group = &state.gallery.grouping;
    let id = document.id.clone();
    let target = Target::Source(id.clone());
    let bounds = group.bounds(target.clone());
    let selected = group.selected.contains(&id);
    let hidden = group.hides(&id);
    let keyboard = id.clone();
    let tile = tile
        .drawn_rect_into(&bounds)
        .on_press_tx(move |s: &mut State, tx| {
            let suppressed = s.gallery.grouping.suppress_press.take();
            if tx.by_keys() || suppressed.as_ref() != Some(&keyboard) {
                s.card_click(&keyboard, tx.mods(), tx);
            }
        })
        .on_drag(move |s: &mut State, drag, tx| {
            let _ = &bounds;
            s.drag_card(&id, drag, tx);
        })
        .cursor(if hidden {
            Cursor::Grabbing
        } else {
            Cursor::Grab
        })
        .child(if hidden {
            el().w_full()
                .h_full()
                .radius(theme.surface.radius)
                .border(0.5, theme.surface.border)
                .inert()
        } else {
            face
        })
        .children((selected && !hidden).then(|| {
            el().key("gallery-card-selected")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(theme.surface.radius)
                .border(2.0, theme.colors.focus)
                .inert()
                .a11y_hidden()
        }))
        .children(
            group
                .targeted(&target)
                .then(|| target_hint("Create collection", theme)),
        );
    if group.selecting {
        tile.role("checkbox").checked(selected)
    } else {
        tile
    }
}

pub(super) fn folder(state: &State, id: &str, tile: El, theme: &ResolvedTheme) -> El {
    if !state.grouping_scope() {
        return tile;
    }
    let target = Target::Collection(id.to_owned());
    let bounds = state.gallery.grouping.bounds(target.clone());
    tile.drawn_rect_into(&bounds)
        .on_layout(move |_: &mut State, _| {
            let _ = &bounds;
        })
        .children(
            state
                .gallery
                .grouping
                .targeted(&target)
                .then(|| target_hint("Assign to collection", theme)),
        )
}

pub(super) fn selection_controls(state: &State, theme: &ResolvedTheme) -> Option<El> {
    let group = &state.gallery.grouping;
    if !state.grouping_scope() || !group.selecting {
        return None;
    }
    Some(
        row()
            .key("gallery-selection-controls")
            .gap(8.0)
            .center_y()
            .child(
                text(format!("{} selected", group.selected.len()))
                    .font(theme.type_.caption)
                    .color(theme.colors.text),
            )
            .child(
                Button::new("Done")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(|s: &mut State, tx| {
                        s.clear_gallery_selection(tx);
                    })
                    .build(&theme.kit)
                    .key("gallery-selection-done"),
            ),
    )
}

pub(super) fn overlay(state: &State, stage: El, theme: &ResolvedTheme) -> El {
    let group = &state.gallery.grouping;
    let stage = stage.drawn_rect_into(&group.stage).children(
        group
            .marquee
            .as_ref()
            .filter(|marquee| marquee.moved)
            .map(|_| {
                el().key("gallery-selection-box")
                    .pin(Some(0.0), Some(0.0), None, None)
                    .live_rect(&group.marquee_rect)
                    .fill(theme.colors.focus.alpha(0.12))
                    .border(1.0, theme.colors.focus)
                    .radius(3.0)
                    .inert()
                    .a11y_hidden()
            }),
    );
    stage.children(group.drag.as_ref().map(|drag| {
        let landing = match (&drag.motion, drag.drop_slot) {
            (Motion::Land { collection, .. }, Some(([x, y], width))) => state
                .library
                .collections
                .iter()
                .find(|value| &value.id == collection)
                .map(|value| {
                    let count = value
                        .query
                        .assigned_document_ids
                        .as_ref()
                        .map_or(0, Vec::len);
                    el().key("gallery-grouping-pocket")
                        .absolute(x, y)
                        .size(width, CARD_HEIGHT)
                        .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
                        .motion(SETTLE)
                        .child(super::gallery_collections::folder_pocket(
                            &value.name,
                            &format!("{count} sources"),
                            None,
                            22.0,
                            theme,
                        ))
                }),
            _ => None,
        };
        el().key("gallery-drag-stack")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .inert()
            .a11y_hidden()
            .children(
                drag.cards
                    .iter()
                    .take(4)
                    .enumerate()
                    .rev()
                    .map(|(i, card)| {
                        let direct = group.reduced_motion.get()
                            || i == 0 && matches!(drag.motion, Motion::Carry);
                        let position = if direct {
                            (&card.at).into()
                        } else {
                            card.at.smooth(if matches!(drag.motion, Motion::Carry) {
                                FOLLOW
                            } else {
                                SETTLE
                            })
                        };
                        el().key(format!("gallery-drag-preview-{}", card.document.id))
                            .pin(Some(0.0), Some(0.0), None, None)
                            .size(card.width, CARD_HEIGHT)
                            .origin(0.0, 0.0)
                            .live_offset(position)
                            .live_scale(card.scale.smooth(SETTLE))
                            .live_opacity(card.opacity.smooth(SETTLE))
                            .motion(SETTLE)
                            .transition(Transition::none())
                            .drawn_rect_into(&card.drawn)
                            .shadow(4.0, 16.0, theme.surface.shadow)
                            .child(super::gallery::source_card_face(
                                state,
                                &card.document,
                                card.width,
                                false,
                                theme,
                                None,
                            ))
                    }),
            )
            .children(landing)
    }))
}

pub(super) fn notice(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    let Some(notice) = &state.gallery.grouping.notice else {
        return;
    };
    let kit = super::popover_form::kit(theme);
    let toast = match notice {
        Notice::Saved(id) => {
            let id = id.clone();
            Toast::new("gallery-grouping-notice", "Collection saved").action(
                &kit,
                "Open collection",
                false,
                move |s: &mut State, tx| {
                    s.gallery.grouping.notice = None;
                    s.show_gallery(tx);
                    s.open_gallery_collection(id.clone(), tx);
                },
            )
        }
        Notice::Failed(message, operation) => {
            let notice = Toast::new("gallery-grouping-notice", "Couldn’t group sources")
                .description(message);
            if let Some(operation) = operation.clone() {
                notice.action(&kit, "Retry", false, move |s: &mut State, tx| {
                    if s.organization.busy || s.connection.busy || !s.library_available() {
                        return;
                    }
                    s.gallery.grouping.notice = None;
                    s.gallery.grouping.pending = Some(operation.clone());
                    s.write_organization_operation(operation.clone(), tx);
                })
            } else {
                notice
            }
        }
    };
    overlays.push(
        ToastRegion::new()
            .toast(
                toast
                    .on_close(|s: &mut State| s.gallery.grouping.notice = None)
                    .build(&kit),
            )
            .build(&kit)
            .pin(None, None, Some(16.0), Some(86.0)),
    );
}
