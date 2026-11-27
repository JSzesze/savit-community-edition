//! Gallery presentation state. Source bodies remain owned by the offline reader.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

pub(crate) struct GalleryState {
    pub add_menu_open: bool,
    pub grouping: crate::ui::gallery_drag::Grouping,
    /// A gallery card is open in the reader; the preferred library view stays Gallery.
    pub reading: bool,
    pub sources_enter_with_reader: bool,
    pub document_origin: Option<String>,
    pub document_zoom: Option<DocumentZoom>,
    /// Bound to the Gallery before a card opens so it can recede under the reader.
    pub surface_progress: rune::FlightProgress,
    pub collection_origin: Option<CollectionOrigin>,
    pub collection_progress: rune::FlightProgress,
    pub scroll: Rc<Cell<[f32; 2]>>,
    pub width: f32,
    pub pending_restore: bool,
    pub restore_by_keys: bool,
    pub pending_focus: Option<String>,
    pub offsets: HashMap<String, [f32; 2]>,
    pub visible: Vec<String>,
    pub image_style: Option<crate::thumbnails::Style>,
    /// Weak leases retain live animation sources only while their cards are mounted.
    lifts: RefCell<HashMap<String, Weak<rune::Live<[f32; 2]>>>>,
}

impl Default for GalleryState {
    fn default() -> Self {
        Self {
            add_menu_open: false,
            grouping: Default::default(),
            reading: false,
            sources_enter_with_reader: false,
            document_origin: None,
            document_zoom: None,
            surface_progress: rune::FlightProgress::new(0.0),
            collection_origin: None,
            collection_progress: rune::FlightProgress::new(0.0),
            scroll: Rc::new(Cell::new([0.0; 2])),
            width: 936.0,
            pending_restore: false,
            restore_by_keys: false,
            pending_focus: None,
            offsets: HashMap::new(),
            visible: Vec::new(),
            image_style: None,
            lifts: RefCell::new(HashMap::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct CollectionOrigin {
    pub id: String,
    pub workspace: Option<String>,
}

pub(crate) const ZOOM_IN: rune::Spring = rune::Spring::new(0.34, 0.0);
pub(crate) const ZOOM_OUT: rune::Spring = rune::Spring::new(0.24, 0.0);
pub(crate) const FADE_OUT: rune::Spring = rune::Spring::new(0.19, 0.0);
// Give the shared element a head start before the surrounding content becomes visible.
pub(crate) const PANE_ENTER_DELAY: f32 = 0.02;

pub(crate) fn fade() -> rune::Transition {
    rune::Transition::opacity().springs(rune::SpringPair::new(
        rune::Spring::new(0.23, 0.0),
        FADE_OUT,
    ))
}

pub(crate) fn document_match(scope: &str, id: &str) -> String {
    format!("gallery-document:{}:{scope}{id}", scope.len())
}

pub(crate) fn thumbnail_url(document: &crate::client::Document) -> Option<&str> {
    document.thumbnail_url.as_deref().filter(|url| crate::ui::http_host(url).is_some())
}

pub(crate) fn artwork_style(
    document: &crate::client::Document,
    library_style: crate::thumbnails::Style,
) -> crate::thumbnails::Style {
    if document.x_kind().is_some() {
        crate::thumbnails::Style::default()
    } else {
        library_style
    }
}

pub(crate) struct DocumentZoom {
    id: String,
    pub progress: rune::FlightProgress,
    pub returning: bool,
}

impl DocumentZoom {
    pub fn new(id: String, progress: rune::FlightProgress) -> Self {
        Self { id, progress, returning: false }
    }

    pub fn matches(&self, id: &str) -> bool {
        self.id == id
    }

    pub fn follow(&mut self, returning: bool, tx: &mut rune::Tx) {
        self.returning = returning;
        tx.follow_matched_progress(
            [self.id.clone()],
            &self.progress,
            if returning { 0.0 } else { 1.0 },
        );
    }
}

pub(crate) fn collection_match(id: &str) -> String {
    format!("gallery-folder:{id}")
}

impl GalleryState {
    pub fn clear_document(&mut self) {
        self.document_origin = None;
        self.document_zoom = None;
        self.surface_progress = rune::FlightProgress::new(0.0);
        self.sources_enter_with_reader = false;
    }

    pub fn returning_surface(&self) -> bool {
        self.document_zoom.as_ref().is_some_and(|zoom| zoom.returning)
    }

    pub fn clear_collection(&mut self) {
        self.collection_origin = None;
        self.collection_progress = rune::FlightProgress::new(0.0);
    }

    pub fn lift(&self, id: &str) -> Rc<rune::Live<[f32; 2]>> {
        let mut lifts = self.lifts.borrow_mut();
        if let Some(lift) = lifts.get(id).and_then(Weak::upgrade) {
            return lift;
        }
        lifts.retain(|_, lift| lift.strong_count() > 0);
        let lift = Rc::new(rune::Live::new([0.0; 2]));
        lifts.insert(id.to_owned(), Rc::downgrade(&lift));
        lift
    }
}

pub(crate) const GRID_PAD: f32 = 24.0;
pub(crate) const GRID_GAP: f32 = 20.0;
const CARD_WIDTH: f32 = 224.0;
pub(crate) const CARD_HEIGHT: f32 = 278.0;
pub(crate) const FOLDER_PREVIEW_COUNT: usize = 3;

/// Fixed-height rows keep the scroll extent deterministic before artwork arrives.
pub(crate) fn columns(width: f32) -> usize {
    (((width - 2.0 * GRID_PAD + GRID_GAP).max(0.0) / (CARD_WIDTH + GRID_GAP)).floor() as usize)
        .clamp(1, 8)
}

pub(crate) fn card_width(width: f32) -> f32 {
    (width - 2.0 * GRID_PAD).clamp(1.0, CARD_WIDTH)
}

/// Membership changes in any column must refresh the viewport's artwork jobs.
/// Length prefixes keep arbitrary IDs unambiguous while unchanged rows stay keyed.
pub(crate) fn row_key<T: AsRef<str>>(ids: &[T]) -> String {
    let mut key = String::from("gallery-row-");
    for id in ids {
        let id = id.as_ref();
        key.push_str(&format!("{}:{id}", id.len()));
    }
    key
}

pub(crate) fn selected_row(state: &crate::State) -> Option<String> {
    let selected = state.reader.selected.as_ref()?;
    entry_row(
        state,
        |entry| matches!(entry, crate::import_feedback::LibraryEntry::Document(document, _) if &document.id == selected),
    )
}

pub(crate) fn entry_row(
    state: &crate::State,
    matches: impl Fn(&crate::import_feedback::LibraryEntry<'_>) -> bool,
) -> Option<String> {
    let entries = state.gallery_entries();
    let index = entries.iter().position(matches)?;
    let columns = columns(state.gallery.width);
    let first = index / columns * columns;
    let ids: Vec<_> = entries[first..(first + columns).min(entries.len())]
        .iter()
        .map(|entry| entry.key())
        .collect();
    Some(row_key(&ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responsive_columns_stay_bounded_and_keep_useful_card_widths() {
        assert_eq!(columns(0.0), 1);
        assert_eq!(columns(300.0), 1);
        assert_eq!(columns(780.0), 3);
        assert_eq!(columns(936.0), 3);
        assert_eq!(columns(1400.0), 5);
        assert_eq!(columns(f32::MAX), 8);
        assert_eq!(card_width(200.0), 200.0 - 2.0 * GRID_PAD);
        for width in 520..2000 {
            let width = width as f32;
            let n = columns(width) as f32;
            let card = card_width(width);
            assert_eq!(card, CARD_WIDTH);
            assert!(2.0 * GRID_PAD + n * card + (n - 1.0) * GRID_GAP <= width);
        }
    }
}
