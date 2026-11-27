//! Passage annotations. A source/account generation owns every request and cache write.
mod document;
mod local;
mod mutation;
pub(crate) use document::DocumentNotes;
pub(crate) mod write;
use crate::{ApiError, Cache, Event, State, client};
pub use client::{Annotation, AnnotationAnchor as Anchor};
use rune::{TextEdit, Tx};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SelectionDraft {
    pub anchor: Anchor,
    pub source_key: String,
    pub source_hash: String,
    pub client_id: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub document: String,
    pub source_key: String,
    pub generation: u64,
    pub account_epoch: u64,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Write {
    pub created_annotation: Option<Annotation>,
    pub path: String,
    pub pending_save: Option<PendingNoteSave>,
    pub editor_generation: u64,
    pub body: serde_json::Value,
    pub clear_draft: Option<String>,
    pub draft_for: Option<String>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PendingNoteSave {
    #[serde(default)]
    pub media_time_ms: Option<u64>,
    #[serde(default)]
    pub created_at_ms: Option<u64>,
    pub selection: SelectionDraft,
    pub note_client_id: String,
    pub text: String,
    pub editor_generation: u64,
}
#[derive(Clone)]
struct SubmittedNote {
    text: String,
    generation: u64,
    note_id: Option<String>,
    client_id: Option<String>,
}
#[derive(Clone)]
struct SavedDraft {
    text: TextEdit,
    editing_note: Option<String>,
    note_client_id: Option<String>,
    edit_revision: Option<u64>,
    origin: Option<SelectionDraft>,
    editor_generation: u64,
    submitted: Option<SubmittedNote>,
}
#[derive(Clone)]
struct SavedPendingDraft {
    selection: SelectionDraft,
    draft: SavedDraft,
}
struct Snapshot {
    items: Vec<Annotation>,
    document_notes: Option<DocumentNotes>,
    source_hash: String,
    source_ready: bool,
    next_poll: Instant,
}
impl Snapshot {
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.document_notes.as_ref().map_or(0, DocumentNotes::bytes)
            + self.source_hash.len()
            + self
                .items
                .iter()
                .map(|item| {
                    std::mem::size_of::<Annotation>()
                        + item.id.len()
                        + item.client_id.len()
                        + item.source_key.len()
                        + item.source_hash.len()
                        + item.color.len()
                        + item.anchor.block_id.len()
                        + item.anchor.exact.len()
                        + item.anchor.quote.len()
                        + item.anchor.prefix.len()
                        + item.anchor.suffix.len()
                        + item
                            .notes
                            .iter()
                            .map(|note| {
                                std::mem::size_of::<client::AnnotationNote>()
                                    + note.id.len()
                                    + note.client_id.len()
                                    + note.text.len()
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
}
pub struct AnnotationState {
    margin_lifts: std::cell::RefCell<std::collections::HashMap<String, std::rc::Weak<rune::Live<[f32; 2]>>>>,
    pub open: bool,
    pub attached_open: bool,
    pub lens_highlight: Option<String>,
    pub note_bounds: rune::Live<[f32; 4]>,
    pub actions_bounds: rune::Live<[f32; 4]>,
    pub lens_anchor: rune::Live<[f32; 4]>,
    pub pending_note: Option<SelectionDraft>,
    pub loaded: bool,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub offline: bool,
    pub items: Vec<Annotation>,
    pub(crate) document_notes: Option<DocumentNotes>,
    pub selected: Option<String>,
    pub selection: Option<SelectionDraft>,
    pub draft: TextEdit,
    pub editing_note: Option<String>,
    pub composing: bool,
    pub selection_dragging: bool,
    pub pointer: Option<[f32; 2]>,
    pub source_ready: bool,
    pub source_hash: String,
    action_error: bool,
    drafts: HashMap<(String, String), SavedDraft>,
    pending_drafts: HashMap<(String, String, String), SavedPendingDraft>,
    draft_origin: Option<SelectionDraft>,
    account_epoch: u64,
    snapshots: crate::reader_cache::WarmCache<Snapshot>,
    editor_generation: u64,
    edit_revision: Option<u64>,
    identity: Option<(String, String)>,
    generation: u64,
    fence: Arc<AtomicU64>,
    request: Option<Request>,
    next_poll: Instant,
    cache_loaded: bool,
    live_refresh: bool,
    note_client_id: Option<String>,
    submitted: Option<SubmittedNote>,
}
impl Default for AnnotationState {
    fn default() -> Self {
        Self {
            margin_lifts: Default::default(),
            open: false,
            attached_open: false,
            lens_highlight: None,
            note_bounds: rune::Live::new([0.0; 4]),
            actions_bounds: rune::Live::new([0.0; 4]),
            lens_anchor: rune::Live::new([0.0; 4]),
            pending_note: None,
            loaded: false,
            loading: false,
            busy: false,
            error: None,
            offline: false,
            items: Vec::new(),
            document_notes: None,
            selected: None,
            selection: None,
            draft: TextEdit::new(""),
            editing_note: None,
            composing: false,
            selection_dragging: false,
            pointer: None,
            source_ready: false,
            source_hash: String::new(),
            action_error: false,
            drafts: HashMap::new(),
            pending_drafts: HashMap::new(),
            draft_origin: None,
            account_epoch: 0,
            snapshots: Default::default(),
            editor_generation: 0,
            edit_revision: None,
            identity: None,
            generation: 0,
            fence: Arc::new(AtomicU64::new(0)),
            request: None,
            next_poll: Instant::now(),
            cache_loaded: false,
            live_refresh: false,
            note_client_id: None,
            submitted: None,
        }
    }
}
fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn next_id(kind: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "desktop-{kind}-{}-{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
impl AnnotationState {
    pub(crate) fn margin_lift(&self, id: &str) -> std::rc::Rc<rune::Live<[f32; 2]>> {
        let mut lifts = self.margin_lifts.borrow_mut();
        if let Some(lift) = lifts.get(id).and_then(std::rc::Weak::upgrade) { return lift; }
        lifts.retain(|_, lift| lift.strong_count() > 0);
        let lift = std::rc::Rc::new(rune::Live::new([0.0; 2]));
        lifts.insert(id.to_owned(), std::rc::Rc::downgrade(&lift));
        lift
    }
    fn snapshot_draft(&self) -> SavedDraft {
        SavedDraft {
            text: self.draft.clone(),
            editing_note: self.editing_note.clone(),
            note_client_id: self.note_client_id.clone(),
            edit_revision: self.edit_revision,
            origin: self.draft_origin.clone(),
            editor_generation: self.editor_generation,
            submitted: self.submitted.clone(),
        }
    }
    fn dirty_draft(&self) -> bool {
        if self.note_client_id.is_some() {
            return true;
        }
        self.editing_note
            .as_ref()
            .map_or(!self.draft.text.trim().is_empty(), |id| {
                self.items
                    .iter()
                    .flat_map(|a| &a.notes)
                    .find(|note| &note.id == id)
                    .is_none_or(|note| note.text != self.draft.text)
            })
    }
    fn stash_draft(&mut self) {
        let Some((document, source)) = self.identity.clone() else {
            return;
        };
        let dirty = self.dirty_draft();
        let saved = self.snapshot_draft();
        if let Some(selection) = self
            .pending_note
            .clone()
            .or_else(|| self.draft_origin.clone())
        {
            if selection.source_key == source {
                let key = (document.clone(), source, selection.client_id.clone());
                if dirty {
                    self.pending_drafts.insert(
                        key,
                        SavedPendingDraft {
                            selection,
                            draft: saved.clone(),
                        },
                    );
                } else {
                    self.pending_drafts.remove(&key);
                }
            }
        }
        if let Some(annotation) = &self.selected {
            let key = (document, annotation.clone());
            if dirty {
                self.drafts.insert(key, saved);
            } else {
                self.drafts.remove(&key);
            }
        }
    }
    fn apply_draft(&mut self, saved: SavedDraft) {
        self.draft = saved.text;
        self.editing_note = saved.editing_note;
        self.note_client_id = saved.note_client_id;
        self.edit_revision = saved.edit_revision;
        self.draft_origin = saved.origin;
        self.submitted = saved.submitted;
        self.composing = true;
    }
    fn clear_draft(&mut self) {
        self.draft = TextEdit::new("");
        self.editing_note = None;
        self.note_client_id = None;
        self.edit_revision = None;
        self.draft_origin = None;
        self.submitted = None;
        self.composing = false;
    }
    fn restore_draft(&mut self, annotation: &str) {
        let draft = self
            .identity
            .as_ref()
            .and_then(|(document, _)| self.drafts.get(&(document.clone(), annotation.to_owned())))
            .cloned();
        self.clear_draft();
        if let Some(draft) = draft {
            self.apply_draft(draft);
        }
    }
    fn matching_pending_draft(&self, selection: &SelectionDraft) -> Option<SavedPendingDraft> {
        let (document, source) = self.identity.as_ref()?;
        self.pending_drafts
            .iter()
            .find(|((doc, key, _), saved)| {
                doc == document
                    && key == source
                    && saved.selection.source_key == selection.source_key
                    && saved.selection.source_hash == selection.source_hash
                    && saved.selection.anchor.start == selection.anchor.start
                    && saved.selection.anchor.end == selection.anchor.end
                    && saved.selection.anchor.exact == selection.anchor.exact
            })
            .map(|(_, draft)| draft.clone())
    }

    pub(crate) fn cancel_requests(&self) {
        self.fence.fetch_add(1, Ordering::SeqCst);
    }
}
/// Native selection/focus stay direct; pointer-driven lens and save feedback
/// use the scene's own springs, including explicit background acknowledgements.
fn annotation_motion(tx: &mut Tx) {
    if tx.by_keys() {
        tx.instant();
    } else {
        tx.animated();
    }
}
impl State {
    pub(crate) fn annotations_offline(&self) -> bool {
        !self.is_local_library() && (self.annotations.offline || self.sync.offline)
    }

    fn annotation_identity(&self) -> Option<(String, String)> {
        self.reader
            .selected
            .as_ref()
            .and_then(|id| {
                self.library
                    .documents
                    .iter()
                    .find(|d| &d.id == id && d.trashed_at.is_none())
            })
            .map(|d| (d.id.clone(), d.source_key.clone()))
    }
    fn annotation_raw(&self) -> Option<&str> {
        let (id, key) = self.annotation_identity()?;
        self.reader
            .sources
            .get(&id)
            .filter(|(k, _)| k == &key)
            .map(|(_, s)| s.as_str())
    }
    pub(crate) fn annotation_selection(
        &mut self,
        range: Option<Range<usize>>,
        quote: String,
        tx: &mut Tx,
    ) {
        self.annotation_selection_changed();
        if self.ai.view != crate::ai::AiView::Source || self.ai.show_cleaned {
            self.annotations.selection = None;
            return;
        }
        if self.annotations.attached_open && self.annotations.composing {
            self.annotations.selection = None;
            return;
        }
        if range.is_some() {
            self.annotations.lens_highlight = None;
        }
        self.annotations.selection = range.and_then(|r| {
            let raw = self.annotation_raw()?;
            let exact = raw.get(r.clone())?;
            if exact.trim().is_empty()
                || exact.len() > 8192
                || quote.trim().is_empty()
                || quote.len() > 4096
            {
                return None;
            }
            let (document, key) = self.annotation_identity()?;
            let _ = document;
            let mut prefix_start = r.start.saturating_sub(192);
            while !raw.is_char_boundary(prefix_start) {
                prefix_start += 1;
            }
            let mut suffix_end = (r.end + 192).min(raw.len());
            while !raw.is_char_boundary(suffix_end) {
                suffix_end -= 1;
            }
            Some(SelectionDraft {
                anchor: Anchor {
                    block_id: "source".into(),
                    order: r.start,
                    start: r.start,
                    end: r.end,
                    exact: exact.into(),
                    quote: quote.trim().into(),
                    prefix: raw[prefix_start..r.start].into(),
                    suffix: raw[r.end..suffix_end].into(),
                    recording_section: None,
                },
                source_key: key,
                source_hash: hash(raw),
                client_id: next_id("highlight"),
            })
        });
        tx.instant();
    }
    pub(crate) fn annotation_selection_changed(&mut self) {
        let identity = self.annotation_identity();
        let account_epoch = self.epoch.load(Ordering::SeqCst);
        if identity == self.annotations.identity && account_epoch == self.annotations.account_epoch
        {
            return;
        }
        let same_account = account_epoch == self.annotations.account_epoch;
        if same_account {
            self.annotations.stash_draft();
            if let Some(key) = self
                .annotations
                .identity
                .clone()
                .filter(|_| self.annotations.loaded)
            {
                let snapshot = Snapshot {
                    items: self.annotations.items.clone(),
                    document_notes: self.annotations.document_notes.clone(),
                    source_hash: self.annotations.source_hash.clone(),
                    source_ready: self.annotations.source_ready,
                    next_poll: if self.annotations.loading || self.annotations.busy {
                        Instant::now()
                    } else {
                        self.annotations.next_poll
                    },
                };
                let bytes = snapshot.bytes();
                self.annotations.snapshots.insert(key, snapshot, bytes);
            }
        }
        let snapshots = if same_account {
            std::mem::take(&mut self.annotations.snapshots)
        } else {
            Default::default()
        };
        let drafts = if same_account {
            std::mem::take(&mut self.annotations.drafts)
        } else {
            HashMap::new()
        };
        let pending_drafts = if same_account {
            std::mem::take(&mut self.annotations.pending_drafts)
        } else {
            HashMap::new()
        };
        self.annotations.fence.fetch_add(1, Ordering::SeqCst);
        let fence = self.annotations.fence.clone();
        let open = self.annotations.open;
        self.annotations = AnnotationState {
            identity,
            account_epoch,
            fence,
            open,
            drafts,
            pending_drafts,
            snapshots,
            ..Default::default()
        };
        if let Some(key) = self.annotations.identity.clone()
            && let Some(saved) = self.annotations.snapshots.take(&key)
        {
            self.annotations.items = saved.items;
            self.annotations.document_notes = saved.document_notes;
            self.annotations.source_hash = saved.source_hash;
            self.annotations.source_ready = saved.source_ready;
            self.annotations.loaded = true;
            // Another window or an in-flight save can have updated local notes
            // while this reader was elsewhere. Show the warm copy while reloading.
            self.annotations.cache_loaded = !self.is_local_library();
            self.annotations.next_poll = saved.next_poll;
        }
    }
    fn annotation_request(&mut self) -> Option<Request> {
        let (document, source_key) = self.annotations.identity.clone()?;
        self.annotations.generation += 1;
        let r = Request {
            document,
            source_key,
            generation: self.annotations.fence.fetch_add(1, Ordering::SeqCst) + 1,
            account_epoch: self.epoch.load(Ordering::SeqCst),
        };
        self.annotations.request = Some(r.clone());
        Some(r)
    }
    fn accepts_annotation(&self, r: &Request) -> bool {
        r.account_epoch == self.epoch.load(Ordering::SeqCst)
            && self.annotations.request.as_ref() == Some(r)
            && self.annotation_identity().as_ref()
                == Some(&(r.document.clone(), r.source_key.clone()))
    }
    pub(crate) fn annotation_press(&mut self, tx: &mut Tx) {
        if self.ai.view != crate::ai::AiView::Source
            || self.ai.show_cleaned
            || tx.text_selection().is_some()
        {
            return;
        }
        let Some([x, y]) = self.annotations.pointer else {
            return;
        };
        tx.element_at_in_with(
            "source-markdown",
            x,
            y,
            rune::Pick::default().highlights(true),
            |state: &mut State, picked, tx| {
                if let Some(id) = picked.and_then(|p| {
                    p.key()
                        .and_then(|k| k.strip_prefix("annotation-"))
                        .map(str::to_owned)
                }) {
                    state.open_highlight_actions(id, tx);
                }
            },
        );
    }
    pub(crate) fn toggle_annotations(&mut self, tx: &mut Tx) {
        self.annotations.open = !self.annotations.open;
        self.request_reader_images();
        if tx.by_keys() {
            tx.instant();
        } else {
            tx.animated();
        }
    }
    pub(crate) fn refresh_annotations(&mut self, tx: &mut Tx) {
        self.annotations.live_refresh = true;
        self.annotations.next_poll = Instant::now();
        self.annotations.error = None;
        tx.wake_after(Duration::ZERO);
    }
    pub(crate) fn poll_annotations(&mut self, tx: &mut Tx) -> bool {
        if self.demo {
            return false;
        }
        let previous = self.annotations.identity.clone();
        self.annotation_selection_changed();
        let changed = previous != self.annotations.identity;
        if self.annotations.loading
            || self.annotations.busy
            || self.annotations.identity.is_none()
            || self.is_gallery()
            || self.page != crate::state::Page::Library
            || self.connection.busy
        {
            return changed;
        }
        if !self.library_available() {
            return changed;
        }
        let live = self.annotations.live_refresh || self.annotations.submitted.is_some();
        if self.annotations.cache_loaded && !live {
            return changed;
        }
        if Instant::now() < self.annotations.next_poll {
            tx.wake_after(
                self.annotations
                    .next_poll
                    .saturating_duration_since(Instant::now()),
            );
            return changed;
        }
        let Some(request) = self.annotation_request() else {
            return changed;
        };
        let load_cache = !self.annotations.cache_loaded;
        self.annotations.cache_loaded = true;
        self.annotations.loading = true;
        let worker = self.worker();
        let fence = self.annotations.fence.clone();
        if self.is_local_library() && let Some(cache) = self.library_cache() {
            std::thread::spawn(move || {
                let active = || worker.active() && fence.load(Ordering::SeqCst) == request.generation;
                match cache.access(&active, |store| {
                    Ok((
                        store.read_document_notes(&request.document)?,
                        store.read_local_annotations(&request.document, &request.source_key)?,
                    ))
                }) {
                    Ok(Some((notes, value))) => {
                        if let Some(notes) = notes {
                            worker.send(Event::DocumentNotesCached(request.clone(), Some(notes)));
                        }
                        worker.send(Event::AnnotationsRead(request, Ok(value)));
                    }
                    Ok(None) => {}
                    Err(error) => worker.send(Event::AnnotationsRead(request, Err(error))),
                }
            });
            return true;
        }
        let Some(session) = self.connection.session.clone() else {
            self.annotations.loading = false;
            return changed;
        };
        std::thread::spawn(move || {
            let active = || worker.active() && fence.load(Ordering::SeqCst) == request.generation;
            let cache = Cache::for_session(&session);
            let mut local_error = None;
            if load_cache {
                let notes = match &cache {
                    Ok(cache) => cache.access(&active, |s| s.read_document_notes(&request.document)),
                    Err(error) => Err(ApiError::Other(error.message())),
                };
                match notes {
                    Ok(Some(value)) => worker.send(Event::DocumentNotesCached(request.clone(), value)),
                    Err(error) => local_error = Some(error),
                    _ => {}
                }
            }
            let cached = if load_cache {
                match &cache {
                    Ok(cache) => cache.access(&active, |s| s.read_annotations(&request.document)),
                    Err(error) => Err(ApiError::Other(error.message())),
                }
            } else {
                Ok(None)
            };
            if let Ok(Some(Some(value))) = cached {
                worker.send(Event::AnnotationsCached(request.clone(), value));
            } else if let Err(error) = cached {
                local_error = Some(error);
            }
            if !live {
                worker.send(Event::AnnotationsLocalDone(request, local_error));
                return;
            }
            if !active() {
                return;
            }
            let result = (|| -> Result<client::Annotations, ApiError> {
                let cache = cache?;
                let value = client::annotations_read(&session, &request.document)?;
                if value.user_id != cache.user {
                    return Err(ApiError::Unauthorized);
                }
                if value.document_id != request.document {
                    return Err(ApiError::Other(
                        "The annotation response did not match this document.".into(),
                    ));
                }
                if value.source_key == request.source_key {
                    let _ = cache.access(&active, |s| s.save_annotations(&value));
                }
                Ok(value)
            })();
            worker.send(Event::AnnotationsRead(request, result));
        });
        true
    }
    pub(crate) fn document_notes_cached(&mut self, request: Request, value: Option<DocumentNotes>) {
        if self.accepts_annotation(&request) {
            self.annotations.document_notes = value;
            self.request_reader_images();
        }
    }

    pub(crate) fn document_notes_sidecar(&mut self, value: &client::Sidecar) {
        self.annotation_selection_changed();
        self.annotations.snapshots.invalidate(&value.id);
        if self.annotations.identity.as_ref() != Some(&(value.id.clone(), value.source_key.clone())) {
            return;
        }
        let imported = value.original.is_some() || self.library.documents.iter()
            .any(|document| document.id == value.id && document.kind != "text_document");
        self.annotations.document_notes = imported.then(|| DocumentNotes::new(&value.notes_text, value.notes_html.as_deref()));
        self.request_reader_images();
    }

    pub(crate) fn annotations_cached(
        &mut self,
        r: Request,
        value: client::Annotations,
        tx: &mut Tx,
    ) {
        if self.accepts_annotation(&r)
            && value.document_id == r.document
            && value.source_key == r.source_key
        {
            self.annotations.items = value.annotations;
            self.annotations.loaded = true;
            self.annotations.source_hash = value.source_hash;
            self.annotations.source_ready = value.source_ready;
            tx.instant();
        }
    }
    pub(crate) fn annotations_local_done(
        &mut self,
        r: Request,
        error: Option<ApiError>,
        tx: &mut Tx,
    ) {
        if !self.accepts_annotation(&r) {
            return;
        }
        self.annotations.loading = false;
        if let Some(error) = error {
            self.annotations.error = Some(error.message());
        }
        if !self.annotations.loaded && !self.sync.offline {
            self.sync.next_sync = Instant::now();
        }
        tx.instant();
        tx.wake_after(Duration::ZERO);
    }
    pub(crate) fn annotation_sidecar(&mut self, value: client::Annotations, tx: &mut Tx) {
        self.annotation_selection_changed();
        self.annotations.snapshots.invalidate(&value.document_id);
        if self.annotations.identity.as_ref()
            != Some(&(value.document_id.clone(), value.source_key.clone()))
            || self.annotations.busy
        {
            return;
        }
        self.annotations.cache_loaded = true;
        if let Some(r) = self.annotation_request() {
            self.annotations_received(r, Ok(value), tx);
        }
    }
    fn reconcile_note_receipt(&mut self) {
        let Some(submitted) = self.annotations.submitted.clone() else {
            // Older in-memory drafts can still recover a lost create receipt.
            if let Some(client_id) = self.annotations.note_client_id.clone()
                && let Some(note) = self
                    .annotations
                    .items
                    .iter()
                    .flat_map(|item| &item.notes)
                    .find(|note| note.client_id == client_id)
                    .cloned()
            {
                self.annotations.editing_note = Some(note.id);
                self.annotations.edit_revision = Some(note.revision);
                self.annotations.note_client_id = None;
            }
            return;
        };
        if let Some(selection) = self.annotations.pending_note.clone()
            && let Some(item) = self
                .annotations
                .items
                .iter()
                .find(|item| {
                    item.client_id == selection.client_id
                        && item.source_key == selection.source_key
                        && item.source_hash == selection.source_hash
                        && item.anchor.start == selection.anchor.start
                        && item.anchor.end == selection.anchor.end
                        && item.anchor.exact == selection.anchor.exact
                })
                .cloned()
        {
            let save = PendingNoteSave {
                media_time_ms: None,
                created_at_ms: None,

                selection,
                note_client_id: submitted.client_id.clone().unwrap_or_default(),
                text: submitted.text.clone(),
                editor_generation: submitted.generation,
            };
            self.adopt_pending_annotation(&item, &save);
        }
        let Some(annotation) = self.annotations.selected.clone() else {
            return;
        };
        let Some(item) = self
            .annotations
            .items
            .iter()
            .find(|item| item.id == annotation)
        else {
            return;
        };
        let note = item
            .notes
            .iter()
            .find(|note| {
                submitted.note_id.as_deref() == Some(note.id.as_str())
                    || submitted.client_id.as_deref() == Some(note.client_id.as_str())
            })
            .cloned();
        let confirmed = note
            .as_ref()
            .is_some_and(|note| note.text == submitted.text)
            || (submitted.text.is_empty() && submitted.note_id.is_some() && note.is_none());
        if !confirmed {
            // A replayed create may already hold an older body. Future Keep
            // updates that note rather than making another idempotent create.
            if submitted.note_id.is_none()
                && let Some(note) = note
            {
                self.annotations.editing_note = Some(note.id);
                self.annotations.edit_revision = Some(note.revision);
                self.annotations.note_client_id = None;
                self.annotations.submitted = None;
            }
            return;
        }
        let document = self
            .annotations
            .identity
            .as_ref()
            .map(|identity| identity.0.clone())
            .unwrap_or_default();
        let origin = self
            .annotations
            .draft_origin
            .clone()
            .map(|selection| PendingNoteSave {
                media_time_ms: None,
                created_at_ms: None,

                selection,
                note_client_id: submitted.client_id.clone().unwrap_or_default(),
                text: submitted.text.clone(),
                editor_generation: submitted.generation,
            });
        if self.annotations.editor_generation == submitted.generation {
            let mut tx = Tx::default();
            self.finish_note_save(
                &document,
                &annotation,
                &submitted.text,
                origin.as_ref(),
                submitted.note_id.as_deref().or_else(|| {
                    note.as_ref().and_then(|note| {
                        (self.annotations.editing_note.as_deref() == Some(note.id.as_str()))
                            .then_some(note.id.as_str())
                    })
                }),
                submitted.client_id.as_deref(),
                submitted.generation,
                &mut tx,
            );
        }
        if self.annotations.submitted.is_some() {
            // An editor reopened since submission keeps its position and text.
            // A changed draft becomes an edit of the acknowledged note.
            if let Some(note) = note {
                self.annotations.editing_note = Some(note.id);
                self.annotations.edit_revision = Some(note.revision);
            }
            self.annotations.note_client_id = None;
            self.annotations.submitted = None;
            if self.annotations.draft.text.trim() == submitted.text {
                if let Some(origin) = &self.annotations.draft_origin {
                    self.annotations.pending_drafts.remove(&(
                        document.clone(),
                        origin.source_key.clone(),
                        origin.client_id.clone(),
                    ));
                }
                self.annotations.draft_origin = None;
                self.annotations.drafts.remove(&(document, annotation));
            }
        }
        self.annotations.action_error = false;
        self.annotations.error = None;
    }
    pub(crate) fn annotations_received(
        &mut self,
        r: Request,
        result: Result<client::Annotations, ApiError>,
        tx: &mut Tx,
    ) {
        if !self.accepts_annotation(&r) {
            return;
        }
        let initial = !self.annotations.loaded;
        self.annotations.live_refresh = false;
        self.annotations.loading = false;
        match result {
            Ok(value) if value.document_id == r.document && value.source_key == r.source_key => {
                self.annotations.items = value.annotations;
                self.annotations.source_hash = value.source_hash;
                self.annotations.source_ready = value.source_ready;
                self.annotations.loaded = true;
                self.reconcile_note_receipt();
                self.annotations.offline = false;
                self.sync.offline = false;
                if !self.annotations.action_error {
                    self.annotations.error = None;
                }
                self.annotations.next_poll = Instant::now() + Duration::from_secs(30);
            }
            Ok(_) => {
                self.refresh();
                self.annotations.next_poll = Instant::now() + Duration::from_secs(2);
            }
            Err(error) => {
                self.annotations.offline = matches!(error, ApiError::Network);
                self.annotations.error = Some(error.message());
                self.annotations.next_poll = Instant::now() + Duration::from_secs(15);
                if matches!(error, ApiError::Unauthorized) {
                    self.fail(error);
                }
            }
        }
        if initial {
            tx.instant();
        }
        tx.wake_after(
            self.annotations
                .next_poll
                .saturating_duration_since(Instant::now()),
        );
    }
    fn write_annotation(&mut self, write: Write, tx: &mut Tx) {
        self.annotation_selection_changed();
        if self.annotations.busy
            || self.connection.busy
            || self.library.trash
            || self.annotations.offline
        {
            return;
        }
        if !self.library_available() {
            return;
        }
        let Some(request) = self.annotation_request() else {
            return;
        };
        if write.editor_generation == self.annotations.editor_generation {
            let submitted = if let Some(save) = &write.pending_save {
                Some(SubmittedNote {
                    text: save.text.clone(),
                    generation: save.editor_generation,
                    note_id: write
                        .body
                        .get("noteId")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                    client_id: Some(save.note_client_id.clone()),
                })
            } else if let Some(text) = &write.clear_draft {
                Some(SubmittedNote {
                    text: text.clone(),
                    generation: write.editor_generation,
                    note_id: write
                        .body
                        .get("noteId")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                    client_id: write
                        .body
                        .get("clientId")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                })
            } else {
                None
            };
            if let Some(submitted) = submitted {
                self.annotations.submitted = Some(submitted);
                self.annotations.stash_draft();
            }
        }
        self.annotations.busy = true;
        self.annotations.loading = false;
        self.annotations.error = None;
        self.annotations.action_error = false;
        if self.demo {
            let user = self.connection.session.as_ref()
                .and_then(|session| session.user.id.as_deref())
                .unwrap_or("preview");
            let result = mutation::reply(
                &self.annotations.items, user, &request.document, &write.path, &write.body,
            );
            self.annotation_written(request, write, result, tx);
            return;
        }
        let worker = self.worker();
        if self.is_local_library() && let Some(cache) = self.library_cache() {
            std::thread::spawn(move || {
                let (context, result) = local::execute(&cache, &request, write, || worker.active());
                worker.send(Event::AnnotationWritten(request, context, result));
            });
            annotation_motion(tx);
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            self.annotations.busy = false;
            return;
        };
        std::thread::spawn(move || {
            let (context, result) = write::execute(
                write,
                session.user.id.as_deref().unwrap_or_default(),
                &request.document,
                || worker.active(),
                |path, body| client::annotation_write(&session, path, body),
            );
            worker.send(Event::AnnotationWritten(request, context, result));
        });
        annotation_motion(tx);
    }
    fn active_annotation_selection(&self) -> Option<SelectionDraft> {
        self.annotations.selection.clone().or_else(|| {
            let item = self
                .annotations
                .items
                .iter()
                .find(|item| Some(&item.id) == self.annotations.lens_highlight.as_ref())?;
            Some(SelectionDraft {
                anchor: item.anchor.clone(),
                source_key: item.source_key.clone(),
                source_hash: item.source_hash.clone(),
                client_id: item.client_id.clone(),
            })
        })
    }
    fn existing_annotation_for_selection(&self, selection: &SelectionDraft) -> Option<&Annotation> {
        let raw = self.annotation_raw()?;
        if raw.get(selection.anchor.start..selection.anchor.end)
            != Some(selection.anchor.exact.as_str())
        {
            return None;
        }
        self.annotations.items.iter().find(|item| {
            item.source_key == selection.source_key
                && item.source_hash == selection.source_hash
                && item.anchor.start == selection.anchor.start
                && item.anchor.end == selection.anchor.end
                && item.anchor.exact == selection.anchor.exact
        })
    }
    pub(crate) fn create_highlight(&mut self, color: &str, tx: &mut Tx) {
        self.annotation_selection_changed();
        let Some(selection) = self.active_annotation_selection() else {
            return;
        };
        if let Some(item) = self.existing_annotation_for_selection(&selection) {
            let (id, old_color) = (item.id.clone(), item.color.clone());
            if old_color == color {
                if self.annotations.lens_highlight.is_none() {
                    self.annotations.selection = None;
                    tx.clear_text_selection();
                }
                tx.instant();
            } else {
                self.set_annotation_color(id, color, tx);
            }
            return;
        }
        let Some((document, key)) = self.annotation_identity() else {
            return;
        };
        if selection.source_key != key {
            return;
        }
        self.write_annotation(Write {created_annotation: None,
            path: "create".into(), pending_save: None, editor_generation: 0,
            body: serde_json::json!({"documentId":document,"clientId":selection.client_id,"sourceKey":selection.source_key,"sourceHash":selection.source_hash,"anchor":selection.anchor,"color":color}),
            clear_draft: None, draft_for: None,
        }, tx);
    }
    pub(crate) fn create_highlight_note(&mut self, tx: &mut Tx) {
        self.annotation_selection_changed();
        if self.annotations.busy || !self.library_available() || self.library.trash {
            return;
        }
        let Some(selection) = self.active_annotation_selection() else {
            return;
        };
        self.annotations.stash_draft();
        if let Some(saved) = self.annotations.matching_pending_draft(&selection) {
            self.annotations.selected = None;
            self.annotations.pending_note = Some(saved.selection.clone());
            self.annotations.apply_draft(saved.draft);
            self.annotations.draft_origin = Some(saved.selection);
            self.open_note_lens(tx);
            return;
        }
        if let Some(item) = self.existing_annotation_for_selection(&selection) {
            self.open_attached_annotation(item.id.clone(), tx);
            return;
        }
        self.annotations.selected = None;
        self.annotations.clear_draft();
        self.annotations.pending_note = Some(selection.clone());
        self.annotations.draft_origin = Some(selection);
        self.open_note_lens(tx);
    }
    fn open_note_lens(&mut self, tx: &mut Tx) {
        self.dismiss_unfurl();
        self.annotations.lens_highlight = None;
        self.annotations.selection = None;
        static NEXT_EDITOR: AtomicU64 = AtomicU64::new(1);
        self.annotations.editor_generation = NEXT_EDITOR.fetch_add(1, Ordering::Relaxed);
        self.annotations.attached_open = true;
        self.annotations.composing = true;
        tx.clear_text_selection();
        tx.focus("annotation-note-input", false);
        annotation_motion(tx);
    }
    fn activate_annotation(&mut self, id: &str, tx: &mut Tx) -> bool {
        if !self.annotations.items.iter().any(|item| item.id == id) {
            return false;
        }
        if self.ai.view != crate::ai::AiView::Source {
            self.set_ai_view(crate::ai::AiView::Source, tx);
        }
        if self.ai.show_cleaned {
            self.show_cleaned_transcript(false, tx);
        }
        if self.annotations.pending_note.is_some()
            || self.annotations.selected.as_deref() != Some(id)
        {
            self.annotations.stash_draft();
            self.annotations.restore_draft(id);
            self.annotations.error = None;
            self.annotations.action_error = false;
        }
        self.annotations.pending_note = None;
        self.annotations.selected = Some(id.to_owned());
        true
    }
    pub(crate) fn open_highlight_actions(&mut self, id: String, tx: &mut Tx) {
        let Some(item) = self
            .annotations
            .items
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            return;
        };
        let Some((_, key)) = self.annotation_identity() else {
            return;
        };
        if item.source_key != key
            || self
                .annotation_raw()
                .and_then(|raw| raw.get(item.anchor.start..item.anchor.end))
                != Some(item.anchor.exact.as_str())
        {
            return;
        }
        self.annotations.stash_draft();
        self.annotations.attached_open = false;
        self.annotations.composing = false;
        self.annotations.pending_note = None;
        self.annotations.selected = Some(id.clone());
        self.annotations.lens_highlight = Some(id);
        self.annotations.selection = Some(SelectionDraft {
            anchor: item.anchor,
            source_key: item.source_key,
            source_hash: item.source_hash,
            client_id: item.client_id,
        });
        self.dismiss_unfurl();
        tx.clear_text_selection();
        annotation_motion(tx);
    }
    pub(crate) fn open_attached_annotation(&mut self, id: String, tx: &mut Tx) {
        if !self.activate_annotation(&id, tx) {
            return;
        }
        if !self.annotations.dirty_draft() {
            let first = self
                .annotations
                .items
                .iter()
                .find(|item| item.id == id)
                .and_then(|item| item.notes.first())
                .cloned();
            self.annotations.clear_draft();
            if let Some(note) = first {
                self.annotations.draft = TextEdit::new(&note.text);
                self.annotations.editing_note = Some(note.id);
                self.annotations.edit_revision = Some(note.revision);
            }
        }
        self.open_note_lens(tx);
    }
    pub(crate) fn close_attached_annotation(&mut self, tx: &mut Tx) {
        self.annotations.stash_draft();
        self.annotations.attached_open = false;
        self.annotations.composing = false;
        self.annotations.lens_highlight = None;
        self.annotations.selection = None;
        tx.clear_text_selection();
        annotation_motion(tx);
    }
    pub(crate) fn keep_and_close_attached_note(&mut self, tx: &mut Tx) {
        if !self.annotations.attached_open {
            return;
        }
        // The native pointer has already started its next selection. Commit the
        // old editor without clearing that new native selection on an inline ack.
        self.annotations.attached_open = false;
        self.save_annotation_note(tx);
        self.annotations.stash_draft();
        self.annotations.attached_open = false;
        self.annotations.composing = false;
        self.annotations.lens_highlight = None;
        self.annotations.selection = None;
        annotation_motion(tx);
    }
    pub(crate) fn begin_annotation_note(&mut self, id: String, tx: &mut Tx) {
        if !self.activate_annotation(&id, tx) {
            return;
        }
        if self.annotations.dirty_draft() {
            self.annotations.error =
                Some("Keep or dismiss this draft before adding another note.".into());
        } else {
            self.annotations.clear_draft();
        }
        self.open_note_lens(tx);
    }
    pub(crate) fn select_annotation(&mut self, id: String, tx: &mut Tx) {
        self.set_ai_view(crate::ai::AiView::Source, tx);
        if self.ai.show_cleaned
            || self.library.documents.iter().any(|d| {
                Some(&d.id) == self.reader.selected.as_ref()
                    && d.is_transcript()
                    && !self.reader.transcript_open
            })
        {
            self.open_transcript(tx);
        }
        if self.annotations.selected.as_ref() != Some(&id) {
            self.annotations.stash_draft();
            self.annotations.restore_draft(&id);
        }
        self.annotations.selected = Some(id.clone());
        self.annotations.open = true;
        tx.scroll_into_view(format!("annotation-{id}"));
        tx.instant();
    }
    pub(crate) fn cancel_annotation_note(&mut self, tx: &mut Tx) {
        let visible_editor = self.annotations.attached_open;
        if let Some((document, source)) = &self.annotations.identity {
            if let Some(annotation) = &self.annotations.selected {
                self.annotations
                    .drafts
                    .remove(&(document.clone(), annotation.clone()));
            }
            if let Some(origin) = self
                .annotations
                .pending_note
                .as_ref()
                .or(self.annotations.draft_origin.as_ref())
            {
                self.annotations.pending_drafts.remove(&(
                    document.clone(),
                    source.clone(),
                    origin.client_id.clone(),
                ));
            }
        }
        self.annotations.clear_draft();
        self.annotations.pending_note = None;
        self.annotations.attached_open = false;
        self.annotations.lens_highlight = None;
        self.annotations.selection = None;
        if visible_editor {
            tx.clear_text_selection();
        }
        tx.instant();
    }
    pub(crate) fn edit_annotation_note(&mut self, id: String, tx: &mut Tx) {
        let Some((annotation, note)) = self.annotations.items.iter().find_map(|item| {
            item.notes
                .iter()
                .find(|note| note.id == id)
                .map(|note| (item.id.clone(), note.clone()))
        }) else {
            return;
        };
        if !self.activate_annotation(&annotation, tx) {
            return;
        }
        if self.annotations.dirty_draft() {
            if self.annotations.editing_note.as_deref() != Some(id.as_str()) {
                self.annotations.error =
                    Some("Keep or dismiss this draft before editing another note.".into());
            }
        } else {
            self.annotations.clear_draft();
            self.annotations.draft = TextEdit::new(&note.text);
            self.annotations.editing_note = Some(note.id);
            self.annotations.edit_revision = Some(note.revision);
        }
        self.open_note_lens(tx);
    }
    pub(crate) fn save_annotation_note(&mut self, tx: &mut Tx) {
        self.commit_annotation_note(false, tx);
    }
    pub(crate) fn retry_attached_note(&mut self, tx: &mut Tx) {
        if !self.annotations.action_error && self.annotations.error.is_some() {
            self.refresh_annotations(tx);
        } else {
            self.commit_annotation_note(true, tx);
        }
    }
    fn commit_annotation_note(&mut self, retry: bool, tx: &mut Tx) {
        self.annotation_selection_changed();
        if self.annotations.busy
            || self.connection.busy
            || !self.library_available()
            || self.library.trash
        {
            return;
        }
        let text = self.annotations.draft.text.trim().to_owned();
        if text.is_empty() && self.annotations.editing_note.is_none() {
            self.cancel_annotation_note(tx);
            return;
        }
        if !retry && self.annotations_offline() {
            return;
        }
        if retry {
            self.annotations.offline = false;
        }
        if text.len() > 4096 {
            self.annotations.error = Some("Use up to 4 KiB for an attached note.".into());
            return;
        }
        let Some((document, _)) = self.annotation_identity() else {
            return;
        };
        if let Some(selection) = self.annotations.pending_note.clone() {
            let client_id = self
                .annotations
                .note_client_id
                .get_or_insert_with(|| next_id("note"))
                .clone();
            let save = PendingNoteSave {
                media_time_ms: None,
                created_at_ms: None,

                selection: selection.clone(),
                note_client_id: client_id,
                text,
                editor_generation: self.annotations.editor_generation,
            };
            self.annotations.stash_draft();
            if let Some(item) = self.existing_annotation_for_selection(&selection).cloned() {
                self.adopt_pending_annotation(&item, &save);
                if let Some(write) = self.note_write(&document, &item, &save) {
                    self.write_annotation(write, tx);
                } else {
                    self.finish_note_save(
                        &document,
                        &item.id,
                        &save.text,
                        Some(&save),
                        None,
                        Some(&save.note_client_id),
                        save.editor_generation,
                        tx,
                    );
                }
            } else {
                self.write_annotation(Write {created_annotation: None,
                    path: "create".into(), editor_generation: save.editor_generation, pending_save: Some(save),
                    body: serde_json::json!({"documentId":document,"clientId":selection.client_id,"sourceKey":selection.source_key,"sourceHash":selection.source_hash,"anchor":selection.anchor,"color":"yellow"}),
                    clear_draft: None, draft_for: None,
                }, tx);
            }
            return;
        }
        let Some(annotation) = self.annotations.selected.clone() else {
            return;
        };
        let Some(item) = self
            .annotations
            .items
            .iter()
            .find(|item| item.id == annotation)
            .cloned()
        else {
            return;
        };
        self.annotations.stash_draft();
        if let Some(id) = self.annotations.editing_note.clone() {
            let Some(note) = item.notes.iter().find(|note| note.id == id) else {
                return;
            };
            let origin = self
                .annotations
                .draft_origin
                .clone()
                .map(|selection| PendingNoteSave {
                    media_time_ms: None,
                    created_at_ms: None,

                    selection,
                    note_client_id: self.annotations.note_client_id.clone().unwrap_or_default(),
                    text: text.clone(),
                    editor_generation: self.annotations.editor_generation,
                });
            if note.text == text {
                self.finish_note_save(
                    &document,
                    &annotation,
                    &text,
                    origin.as_ref(),
                    Some(&id),
                    None,
                    self.annotations.editor_generation,
                    tx,
                );
                return;
            }
            self.write_annotation(Write {created_annotation: None,
                path: if text.is_empty() {"note/delete"} else {"note"}.into(),
                pending_save: origin, editor_generation: self.annotations.editor_generation,
                body: if text.is_empty() {serde_json::json!({"noteId":id,"expectedRevision":self.annotations.edit_revision.unwrap_or(note.revision)})}
                    else {serde_json::json!({"noteId":id,"expectedRevision":self.annotations.edit_revision.unwrap_or(note.revision),"text":text})},
                clear_draft: Some(text), draft_for: Some(annotation),
            }, tx);
        } else {
            let client_id = self
                .annotations
                .note_client_id
                .get_or_insert_with(|| next_id("note"))
                .clone();
            self.annotations.stash_draft();
            let origin = self
                .annotations
                .draft_origin
                .clone()
                .map(|selection| PendingNoteSave {
                    media_time_ms: None,
                    created_at_ms: None,

                    selection,
                    note_client_id: client_id.clone(),
                    text: text.clone(),
                    editor_generation: self.annotations.editor_generation,
                });
            self.write_annotation(Write {created_annotation: None,
                path: "note".into(), pending_save: origin, editor_generation: self.annotations.editor_generation,
                body: serde_json::json!({"annotationId":annotation,"clientId":client_id,"text":text}),
                clear_draft: Some(text), draft_for: Some(annotation),
            }, tx);
        }
    }
    fn adopt_pending_annotation(&mut self, item: &Annotation, save: &PendingNoteSave) {
        if self
            .annotations
            .pending_note
            .as_ref()
            .is_some_and(|pending| pending.client_id == save.selection.client_id)
        {
            self.annotations.pending_note = None;
            self.annotations.selected = Some(item.id.clone());
            if let Some(note) = item
                .notes
                .iter()
                .find(|note| note.client_id == save.note_client_id)
            {
                self.annotations.editing_note = Some(note.id.clone());
                self.annotations.edit_revision = Some(note.revision);
            }
            self.annotations.draft_origin = Some(save.selection.clone());
            self.annotations.note_client_id = Some(save.note_client_id.clone());
            self.annotations.stash_draft();
        }
    }
    fn note_write(
        &self,
        _document: &str,
        item: &Annotation,
        save: &PendingNoteSave,
    ) -> Option<Write> {
        let existing = item
            .notes
            .iter()
            .find(|note| note.client_id == save.note_client_id);
        if existing.is_some_and(|note| note.text == save.text) {
            return None;
        }
        Some(Write {
            created_annotation: None,
            path: "note".into(),
            pending_save: Some(save.clone()),
            editor_generation: save.editor_generation,
            body: if let Some(note) = existing {
                serde_json::json!({"noteId":note.id,"expectedRevision":note.revision,"text":save.text})
            } else {
                serde_json::json!({"annotationId":item.id,"clientId":save.note_client_id,"text":save.text})
            },
            clear_draft: Some(save.text.clone()),
            draft_for: Some(item.id.clone()),
        })
    }
    fn finish_note_save(
        &mut self,
        document: &str,
        annotation: &str,
        sent: &str,
        pending: Option<&PendingNoteSave>,
        note_id: Option<&str>,
        client_id: Option<&str>,
        generation: u64,
        tx: &mut Tx,
    ) {
        let receipt_matches = |editing: Option<&str>, client: Option<&str>| match note_id {
            Some(id) => editing == Some(id),
            None => {
                editing.is_none()
                    && client_id
                        .or_else(|| pending.map(|save| save.note_client_id.as_str()))
                        .is_none_or(|id| client == Some(id))
            }
        };
        let key = (document.to_owned(), annotation.to_owned());
        if self.annotations.drafts.get(&key).is_some_and(|draft| {
            draft.text.text.trim() == sent
                && draft.editor_generation == generation
                && receipt_matches(
                    draft.editing_note.as_deref(),
                    draft.note_client_id.as_deref(),
                )
        }) {
            self.annotations.drafts.remove(&key);
        }
        if let Some(save) = pending {
            let key = (
                document.to_owned(),
                save.selection.source_key.clone(),
                save.selection.client_id.clone(),
            );
            if self
                .annotations
                .pending_drafts
                .get(&key)
                .is_some_and(|draft| {
                    draft.draft.text.text.trim() == sent
                        && draft.draft.editor_generation == generation
                })
            {
                self.annotations.pending_drafts.remove(&key);
            }
        }
        let current_matches = self.annotations.selected.as_deref() == Some(annotation)
            && self.annotations.draft.text.trim() == sent
            && self.annotations.editor_generation == generation
            && receipt_matches(
                self.annotations.editing_note.as_deref(),
                self.annotations.note_client_id.as_deref(),
            );
        if current_matches {
            let visible_editor = self.annotations.attached_open;
            self.annotations.clear_draft();
            self.annotations.pending_note = None;
            self.annotations.attached_open = false;
            if visible_editor {
                self.annotations.lens_highlight = None;
                self.annotations.selection = None;
                tx.clear_text_selection();
            }
        }
        annotation_motion(tx);
    }
    pub(crate) fn set_annotation_color(&mut self, id: String, color: &str, tx: &mut Tx) {
        let Some(item) = self.annotations.items.iter().find(|a| a.id == id) else {
            return;
        };
        let revision = item.revision;
        self.write_annotation(Write{created_annotation: None,pending_save:None,editor_generation:0,path:"update".into(),body:serde_json::json!({"annotationId":id,"expectedRevision":revision,"color":color}),clear_draft:None,draft_for:None},tx);
    }
    pub(crate) fn delete_annotation(&mut self, id: String, tx: &mut Tx) {
        let Some(item) = self.annotations.items.iter().find(|a| a.id == id) else {
            return;
        };
        let revision = item.revision;
        self.write_annotation(
            Write {
                created_annotation: None,
                pending_save: None,
                editor_generation: 0,
                path: "delete".into(),
                body: serde_json::json!({"annotationId":id,"expectedRevision":revision}),
                clear_draft: None,
                draft_for: None,
            },
            tx,
        );
    }
    pub(crate) fn delete_annotation_note(&mut self, id: String, tx: &mut Tx) {
        let Some(note) = self
            .annotations
            .items
            .iter()
            .flat_map(|a| &a.notes)
            .find(|n| n.id == id)
        else {
            return;
        };
        let revision = note.revision;
        self.write_annotation(
            Write {
                created_annotation: None,
                pending_save: None,
                editor_generation: self.annotations.editor_generation,
                path: "note/delete".into(),
                body: serde_json::json!({"noteId":id,"expectedRevision":revision}),
                clear_draft: None,
                draft_for: None,
            },
            tx,
        );
    }
    pub(crate) fn annotation_written(
        &mut self,
        r: Request,
        write: Write,
        result: Result<client::AnnotationWrite, ApiError>,
        tx: &mut Tx,
    ) {
        if !self.accepts_annotation(&r) {
            if self.is_local_library()
                && result.is_ok()
                && r.account_epoch == self.epoch.load(Ordering::SeqCst)
            {
                self.annotations.snapshots.invalidate(&r.document);
                if self.annotations.identity.as_ref().is_some_and(|(document, key)| {
                    document == &r.document && key == &r.source_key
                }) {
                    self.refresh_annotations(tx);
                }
            }
            return;
        }
        self.annotations.busy = false;
        if let Some(item) = &write.created_annotation {
            self.annotations.items.retain(|old| old.id != item.id);
            self.annotations.items.push(item.clone());
            self.annotations.items.sort_by_key(|item| item.anchor.start);
            if let Some(save) = &write.pending_save {
                self.adopt_pending_annotation(item, save);
            }
        }
        let mut followup = None;
        match result {
            Ok(value) if value.document_id == r.document => {
                if let Some(deleted) = value.deleted_id {
                    self.annotations
                        .drafts
                        .remove(&(r.document.clone(), deleted.clone()));
                    self.annotations.items.retain(|item| item.id != deleted);
                    if self.annotations.lens_highlight.as_ref() == Some(&deleted) {
                        self.annotations.lens_highlight = None;
                        self.annotations.selection = None;
                        tx.clear_text_selection();
                    }
                    if self.annotations.selected.as_ref() == Some(&deleted) {
                        self.annotations.selected = None;
                        self.annotations.attached_open = false;
                        self.annotations.lens_highlight = None;
                        self.annotations.clear_draft();
                    }
                }
                if let Some(item) = value.annotation {
                    let id = item.id.clone();
                    self.annotations.items.retain(|existing| existing.id != id);
                    self.annotations.items.push(item.clone());
                    self.annotations.items.sort_by_key(|item| item.anchor.start);
                    if write.path == "create" {
                        if let Some(save) = &write.pending_save {
                            self.adopt_pending_annotation(&item, save);
                            followup = self.note_write(&r.document, &item, save);
                            if followup.is_none() {
                                self.finish_note_save(
                                    &r.document,
                                    &id,
                                    &save.text,
                                    Some(save),
                                    None,
                                    Some(&save.note_client_id),
                                    save.editor_generation,
                                    tx,
                                );
                            }
                        } else if self
                            .annotations
                            .selection
                            .as_ref()
                            .is_some_and(|selection| {
                                write.body.get("clientId").and_then(|v| v.as_str())
                                    == Some(selection.client_id.as_str())
                            })
                        {
                            self.annotations.stash_draft();
                            self.annotations.restore_draft(&id);
                            self.annotations.selected = Some(id);
                            self.annotations.selection = None;
                            self.annotations.lens_highlight = None;
                            self.annotations.attached_open = false;
                            self.annotations.composing = false;
                            tx.clear_text_selection();
                        }
                    }
                }
                if let (Some(sent), Some(annotation)) = (&write.clear_draft, &write.draft_for) {
                    let acknowledged =
                        self.annotations
                            .items
                            .iter()
                            .find(|item| &item.id == annotation)
                            .is_some_and(|item| {
                                let note_id = write.body.get("noteId").and_then(|v| v.as_str());
                                let client_id =
                                    write.body.get("clientId").and_then(|v| v.as_str()).or_else(
                                        || {
                                            write
                                                .pending_save
                                                .as_ref()
                                                .map(|save| save.note_client_id.as_str())
                                        },
                                    );
                                let note = item.notes.iter().find(|note| {
                                    note_id == Some(note.id.as_str())
                                        || client_id == Some(note.client_id.as_str())
                                });
                                if write.path == "note/delete" {
                                    note.is_none()
                                } else {
                                    note.is_some_and(|note| note.text == *sent)
                                }
                            });
                    if acknowledged {
                        self.finish_note_save(
                            &r.document,
                            annotation,
                            sent,
                            write.pending_save.as_ref(),
                            write.body.get("noteId").and_then(|v| v.as_str()),
                            write.body.get("clientId").and_then(|v| v.as_str()),
                            write.editor_generation,
                            tx,
                        );
                    }
                } else if write.path == "note/delete"
                    && write.body.get("noteId").and_then(|v| v.as_str())
                        == self.annotations.editing_note.as_deref()
                {
                    if write.editor_generation == self.annotations.editor_generation
                        && self.annotations.attached_open
                    {
                        self.cancel_annotation_note(tx);
                    } else {
                        self.annotations.editing_note = None;
                        self.annotations.edit_revision = None;
                        self.annotations.note_client_id = None;
                        self.annotations.submitted = None;
                        self.annotations.stash_draft();
                    }
                }
                self.reconcile_note_receipt();
                self.annotations.offline = false;
                self.sync.offline = false;
            }
            Ok(_) => {
                self.annotations.action_error = true;
                self.annotations.error =
                    Some("This document changed. Refresh its notes and try again.".into());
            }
            Err(error) => {
                self.annotations.offline = matches!(error, ApiError::Network);
                self.annotations.action_error = true;
                self.annotations.error = Some(error.message());
                if matches!(error, ApiError::Unauthorized) {
                    self.fail(error);
                }
            }
        }
        self.annotations.next_poll = Instant::now();
        tx.wake_after(Duration::ZERO);
        annotation_motion(tx);
        self.annotations.live_refresh = true;
        self.sync.next_sync = Instant::now();
        if let Some(followup) = followup {
            self.write_annotation(followup, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> State {
        let mut s = State::default();
        crate::library_scene(&mut s);
        s.annotation_selection_changed();
        s
    }

    #[test]
    fn local_highlight_replay_binds_the_request_to_its_source_and_payload() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(root.path().into());
        let source = "🌿 Field notes. The juniper grove is north of the river.";
        let document = crate::Document {
            id: "article".into(), source_key: "local-link:article:revision:1".into(),
            workspace_id: Some(crate::store::LOCAL_WORKSPACE_ID.into()), ..Default::default()
        };
        let snapshot = cache.access(&|| true, |store| {
            store.upsert_documents(std::slice::from_ref(&document))?;
            store.save_source(&document.id, &document.source_key, source)?;
            store.read_local_annotations(&document.id, &document.source_key)
        }).unwrap().unwrap();
        let request = Request {
            document: document.id.clone(), source_key: document.source_key.clone(), generation: 1, account_epoch: 1,
        };
        let quote = "juniper grove";
        let start = source.find(quote).unwrap();
        let anchor = Anchor {
            block_id: "field-notes".into(), start, end: start + quote.len(),
            exact: quote.into(), quote: quote.into(), ..Default::default()
        };
        let body = serde_json::json!({
            "clientId":"highlight-replay", "sourceKey":document.source_key, "sourceHash":snapshot.source_hash,
            "anchor":anchor, "color":"yellow",
        });
        let write = |path: &str, body| {
            local::execute(&cache, &request, Write {
                path: path.into(), body, created_annotation: None, pending_save: None,
                editor_generation: 0, clear_draft: None, draft_for: None,
            }, || true).1
        };
        let saved = write("create", body.clone()).unwrap().annotation.unwrap();
        let updated = write("update", serde_json::json!({
            "annotationId":saved.id, "expectedRevision":saved.revision, "color":"blue",
        })).unwrap().annotation.unwrap();
        let replay = write("create", body.clone()).unwrap().annotation.unwrap();
        assert_eq!(replay, updated);
        let mut changed = body.clone();
        changed["color"] = serde_json::json!("blue");
        assert!(write("create", changed).unwrap_err().message().contains("different highlight"));
        let mut stale = body.clone();
        stale["sourceKey"] = serde_json::json!("document:saved-link:article");
        assert!(write("create", stale).unwrap_err().message().contains("passage changed"));
        write("delete", serde_json::json!({
            "annotationId":updated.id, "expectedRevision":updated.revision,
        })).unwrap();
        assert!(write("create", body).unwrap_err().message().contains("removed"));
    }

    #[test]
    fn local_passage_note_can_be_saved_edited_and_reopened_without_a_session() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(root.path().into());
        let document = crate::Document {
            id: "local-document".into(),
            title: "Imported text".into(),
            source_key: "local-source".into(),
            workspace_id: Some(crate::store::LOCAL_WORKSPACE_ID.into()),
            ..Default::default()
        };
        let source = "A passage worth keeping.";
        cache.access(&|| true, |store| {
            store.upsert_documents(std::slice::from_ref(&document))?;
            store.save_source(&document.id, &document.source_key, source)
        }).unwrap();
        let open = || {
            let mut state = State {
                local_library: Some(cache.clone()),
                ..Default::default()
            };
            state.gallery.reading = true;
            state.library.insert_document(document.clone());
            state.reader.selected = Some(document.id.clone());
            state.insert_source(document.id.clone(), document.source_key.clone(), source.into());
            let mut tx = Tx::default();
            assert!(state.poll_annotations(&mut tx));
            let (_, Event::AnnotationsRead(request, result)) =
                state.receiver.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("The local notebook must load from disk.");
            };
            state.annotations_received(request, result, &mut tx);
            assert!(state.annotations.source_ready);
            state
        };
        let acknowledge = |state: &mut State, tx: &mut Tx| {
            let (_, Event::AnnotationWritten(request, write, result)) =
                state.receiver.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("The local notebook must acknowledge the saved note.");
            };
            assert!(result.is_ok(), "{}", result.as_ref().unwrap_err().message());
            state.annotation_written(request, write, result, tx);
        };
        let mut state = open();
        let mut tx = Tx::default();
        state.annotation_selection(Some(2..9), "passage".into(), &mut tx);
        state.create_highlight_note(&mut tx);
        state.annotations.draft = TextEdit::new("First thought");
        state.save_annotation_note(&mut tx);
        acknowledge(&mut state, &mut tx);
        let note = state.annotations.items[0].notes[0].clone();
        assert_eq!(note.text, "First thought");
        assert!(!state.annotations.attached_open);

        state.edit_annotation_note(note.id.clone(), &mut tx);
        assert_eq!(state.annotations.draft.text, note.text);
        state.annotations.draft = TextEdit::new("Revised thought");
        state.save_annotation_note(&mut tx);
        acknowledge(&mut state, &mut tx);
        drop(state);

        let reopened = open();
        let item = &reopened.annotations.items[0];
        assert_eq!(item.anchor.exact, "passage");
        assert_eq!(item.notes.len(), 1);
        assert_eq!(item.notes[0].id, note.id);
        assert_eq!(item.notes[0].text, "Revised thought");
        assert_eq!(item.notes[0].revision, note.revision + 1);
        assert_eq!(cache.access(&|| true, |store| store.read_source(&document.id))
            .unwrap().flatten().as_deref(), Some(source));
    }

    #[test]
    fn reading_revisit_keeps_acknowledged_notes_without_a_loading_frame() {
        let mut s = fixture();
        let r = s.annotation_request().unwrap();
        let value = client::Annotations {
            document_id: r.document.clone(),
            source_key: r.source_key.clone(),
            source_ready: true,
            source_hash: "saved-source".into(),
            annotations: vec![Annotation {
                id: "saved-highlight".into(),
                notes: vec![client::AnnotationNote {
                    text: "Saved personal note".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        s.annotations_received(r, Ok(value.clone()), &mut Tx::default());
        let next_poll = s.annotations.next_poll;
        for _ in 0..100 {
            s.select("two".into());
            s.select("one".into());
            assert!(
                s.annotations.loaded,
                "A revisit must not wait for a disk or server read"
            );
            assert_eq!(s.annotations.items, value.annotations);
            assert_eq!(s.annotations.source_hash, value.source_hash);
            assert!(s.annotations.source_ready);
            assert_eq!(s.annotations.next_poll, next_poll);
            assert!(!s.annotations.loading);
            assert!(!s.annotations.busy);
        }
    }
    #[test]
    fn document_notes_restore_warm_and_reject_other_source_or_account_callbacks() {
        let mut state = fixture();
        let request = state.annotation_request().unwrap();
        state.document_notes_cached(request.clone(), Some(DocumentNotes::new("Page 43", None)));
        state.annotations_received(request.clone(), Ok(client::Annotations {
            document_id: request.document.clone(), source_key: request.source_key.clone(),
            source_ready: true, ..Default::default()
        }), &mut Tx::default());
        state.select("two".into());
        assert!(state.annotations.document_notes.is_none());
        state.select("one".into());
        assert_eq!(state.annotations.document_notes.as_ref().unwrap().text, "Page 43");
        state.document_notes_cached(request.clone(), Some(DocumentNotes::new("Stale response", None)));
        assert_eq!(state.annotations.document_notes.as_ref().unwrap().text, "Page 43");
        state.advance_account_epoch();
        state.annotation_selection_changed();
        assert!(state.annotations.document_notes.is_none());
        state.document_notes_cached(request, Some(DocumentNotes::new("Another account", None)));
        assert!(state.annotations.document_notes.is_none());
    }

    #[test]
    fn opening_notebook_preserves_freshness_and_warm_notes_never_cross_source_or_account() {
        let mut s = fixture();
        let request = s.annotation_request().unwrap();
        let value = client::Annotations {
            document_id: request.document.clone(),
            source_key: request.source_key.clone(),
            source_ready: true,
            annotations: vec![Annotation {
                id: "kept".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        s.annotations_received(request, Ok(value), &mut Tx::default());
        let fresh_until = s.annotations.next_poll;
        s.toggle_annotations(&mut Tx::default());
        s.toggle_annotations(&mut Tx::default());
        assert_eq!(s.annotations.next_poll, fresh_until);
        s.select("two".into());
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .source_key = "new-rendition".into();
        s.select("one".into());
        assert!(!s.annotations.loaded);
        assert!(s.annotations.items.is_empty());
        s.select("two".into());
        s.advance_account_epoch();
        s.select("one".into());
        assert!(s.annotations.items.is_empty());
    }

    #[test]
    fn selection_is_bound_to_exact_raw_utf8_and_rendition() {
        let mut s = fixture();
        let raw = s.annotation_raw().unwrap().to_string();
        let start = raw.find("Good ideas").unwrap();
        let end = start + "Good ideas".len();
        s.annotation_selection(Some(start..end), "Good ideas".into(), &mut Tx::default());
        let draft = s.annotations.selection.clone().unwrap();
        assert_eq!(draft.anchor.exact, "Good ideas");
        assert_eq!(draft.source_hash, hash(&raw));
        assert_eq!(draft.anchor.start, start);
        s.ai.show_cleaned = true;
        s.annotation_selection(Some(start..end), "Good ideas".into(), &mut Tx::default());
        assert!(s.annotations.selection.is_none());
    }
    #[test]
    fn old_document_source_and_account_callbacks_cannot_replace_notes() {
        let mut s = fixture();
        let r = s.annotation_request().unwrap();
        let mut value = client::Annotations {
            document_id: r.document.clone(),
            source_key: r.source_key.clone(),
            source_ready: true,
            ..Default::default()
        };
        value.annotations.push(Annotation {
            id: "highlight".into(),
            ..Default::default()
        });
        s.epoch.fetch_add(1, Ordering::SeqCst);
        s.annotations_received(r, Ok(value.clone()), &mut Tx::default());
        assert!(s.annotations.items.is_empty());
        let r = s.annotation_request().unwrap();
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == r.document)
            .unwrap()
            .source_key = "different".into();
        s.annotations_received(r, Ok(value), &mut Tx::default());
        assert!(s.annotations.items.is_empty());
    }
    #[test]
    fn failed_note_writes_preserve_the_edit_and_idempotency_receipt() {
        let mut s = fixture();
        s.annotations.draft = TextEdit::new("A note worth keeping");
        s.annotations.note_client_id = Some("desktop-note-retry".into());
        let r = s.annotation_request().unwrap();
        s.annotations.busy = true;
        s.annotation_written(
            r,
            Write {
                created_annotation: None,
                pending_save: None,
                editor_generation: 0,
                path: "note".into(),
                body: serde_json::json!({}),
                clear_draft: Some("A note worth keeping".into()),
                draft_for: None,
            },
            Err(ApiError::Network),
            &mut Tx::default(),
        );
        assert_eq!(s.annotations.draft.text, "A note worth keeping");
        assert_eq!(
            s.annotations.note_client_id.as_deref(),
            Some("desktop-note-retry")
        );
        assert!(!s.annotations.busy);
        assert!(s.annotations.offline);
    }
    #[test]
    fn unsaved_attached_note_drafts_survive_highlight_and_document_navigation() {
        let mut s = fixture();
        let mut tx = Tx::default();
        s.select_annotation("first".into(), &mut tx);
        s.annotations.draft = TextEdit::new("Keep this thought");
        s.annotations.note_client_id = Some("desktop-note-retry".into());
        s.select_annotation("second".into(), &mut tx);
        s.annotations.draft = TextEdit::new("A second thought");
        s.select_annotation("first".into(), &mut tx);
        assert_eq!(s.annotations.draft.text, "Keep this thought");
        assert_eq!(
            s.annotations.note_client_id.as_deref(),
            Some("desktop-note-retry")
        );
        s.select("two".into());
        s.select("one".into());
        s.select_annotation("first".into(), &mut tx);
        assert_eq!(s.annotations.draft.text, "Keep this thought");
        s.cancel_annotation_note(&mut tx);
        s.select_annotation("second".into(), &mut tx);
        s.select_annotation("first".into(), &mut tx);
        assert!(s.annotations.draft.text.is_empty());
    }
    #[test]
    fn lost_note_response_is_acknowledged_without_duplicating_a_changed_draft() {
        let mut s = fixture();
        s.select_annotation("first".into(), &mut Tx::default());
        s.annotations.draft = TextEdit::new("A revised thought");
        s.annotations.note_client_id = Some("desktop-note-retry".into());
        s.annotations.items.push(Annotation {
            id: "first".into(),
            notes: vec![client::AnnotationNote {
                id: "server-note".into(),
                client_id: "desktop-note-retry".into(),
                text: "An earlier thought".into(),
                revision: 2,
                ..Default::default()
            }],
            ..Default::default()
        });
        s.reconcile_note_receipt();
        assert_eq!(s.annotations.draft.text, "A revised thought");
        assert_eq!(s.annotations.editing_note.as_deref(), Some("server-note"));
        assert_eq!(s.annotations.edit_revision, Some(2));
        assert!(s.annotations.note_client_id.is_none());
    }
    fn selectable(s: &mut State) {
        let raw = s.annotation_raw().unwrap().to_string();
        let start = raw.find("Good ideas").unwrap();
        s.annotation_selection(
            Some(start..start + 10),
            "Good ideas".into(),
            &mut Tx::default(),
        );
    }
    fn pending_save(s: &mut State, text: &str) -> PendingNoteSave {
        s.annotations.draft = TextEdit::new(text);
        let save = PendingNoteSave {
            media_time_ms: None,
            created_at_ms: None,

            selection: s.annotations.pending_note.clone().unwrap(),
            note_client_id: "stable-note-receipt".into(),
            text: text.into(),
            editor_generation: s.annotations.editor_generation,
        };
        s.annotations.note_client_id = Some(save.note_client_id.clone());
        s.annotations.submitted = Some(SubmittedNote {
            text: text.into(),
            generation: save.editor_generation,
            note_id: None,
            client_id: Some(save.note_client_id.clone()),
        });
        s.annotations.stash_draft();
        save
    }
    fn create_write(save: &PendingNoteSave) -> Write {
        Write {
            created_annotation: None,
            path: "create".into(),
            pending_save: Some(save.clone()),
            editor_generation: save.editor_generation,
            body: serde_json::json!({"clientId":save.selection.client_id}),
            clear_draft: None,
            draft_for: None,
        }
    }
    fn created(save: &PendingNoteSave, id: &str) -> Annotation {
        Annotation {
            id: id.into(),
            client_id: save.selection.client_id.clone(),
            source_key: save.selection.source_key.clone(),
            source_hash: save.selection.source_hash.clone(),
            anchor: save.selection.anchor.clone(),
            color: "yellow".into(),
            revision: 1,
            ..Default::default()
        }
    }
    #[test]
    fn a_new_note_is_local_editable_and_never_creates_a_highlight_until_keep() {
        let mut s = fixture();
        let source = s.reader.sources.clone();
        selectable(&mut s);
        s.create_highlight_note(&mut Tx::default());
        assert!(s.annotations.attached_open && s.annotations.composing);
        assert!(s.annotations.pending_note.is_some());
        assert!(!s.annotations.busy && s.annotations.request.is_none());
        assert!(s.annotations.items.is_empty() && !s.annotations.open);
        s.save_annotation_note(&mut Tx::default());
        assert!(
            s.annotations.items.is_empty(),
            "empty new Keep must not create a highlight"
        );
        assert!(!s.annotations.attached_open);
        selectable(&mut s);
        s.create_highlight_note(&mut Tx::default());
        s.annotations.draft = TextEdit::new("A new personal thought.");
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(s.annotations.items.len(), 1);
        assert_eq!(
            s.annotations.items[0].notes[0].text,
            "A new personal thought."
        );
        assert_eq!(
            s.annotations.generation, 2,
            "one explicit Keep chains create then note"
        );
        assert!(s.annotations.pending_note.is_none());
        assert!(!s.annotations.attached_open && !s.annotations.composing);
        assert!(s.annotations.draft.text.is_empty());
        assert_eq!(s.reader.sources, source);
    }
    #[test]
    fn source_highlight_opens_actions_but_note_click_prefills_the_existing_note() {
        let mut s = fixture();
        selectable(&mut s);
        s.create_highlight("blue", &mut Tx::default());
        let id = s.annotations.items[0].id.clone();
        s.begin_annotation_note(id.clone(), &mut Tx::default());
        s.annotations.draft = TextEdit::new("The saved note.");
        s.save_annotation_note(&mut Tx::default());
        s.open_highlight_actions(id.clone(), &mut Tx::default());
        assert_eq!(s.annotations.lens_highlight.as_deref(), Some(id.as_str()));
        assert!(!s.annotations.attached_open);
        s.create_highlight_note(&mut Tx::default());
        assert!(s.annotations.attached_open);
        assert_eq!(s.annotations.draft.text, "The saved note.");
        assert_eq!(
            s.annotations.editing_note.as_deref(),
            Some(s.annotations.items[0].notes[0].id.as_str())
        );
        assert!(s.annotations.pending_note.is_none());
        s.annotations.draft = TextEdit::new("Edited in one click.");
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(s.annotations.items.len(), 1);
        assert_eq!(s.annotations.items[0].notes.len(), 1);
        assert_eq!(s.annotations.items[0].color, "blue");
        assert_eq!(s.annotations.items[0].notes[0].text, "Edited in one click.");
        assert!(!s.annotations.attached_open && !s.annotations.open);
    }
    #[test]
    fn notebook_add_is_additional_and_an_emptied_existing_note_deletes_only_that_note() {
        let mut s = fixture();
        selectable(&mut s);
        s.create_highlight_note(&mut Tx::default());
        s.annotations.draft = TextEdit::new("First note.");
        s.save_annotation_note(&mut Tx::default());
        let id = s.annotations.items[0].id.clone();
        s.begin_annotation_note(id.clone(), &mut Tx::default());
        assert!(s.annotations.draft.text.is_empty() && s.annotations.editing_note.is_none());
        s.annotations.draft = TextEdit::new("Second note.");
        s.save_annotation_note(&mut Tx::default());
        let second = s.annotations.items[0].notes[1].id.clone();
        s.edit_annotation_note(second, &mut Tx::default());
        s.annotations.draft = TextEdit::new("");
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(s.annotations.items.len(), 1);
        assert_eq!(s.annotations.items[0].id, id);
        assert_eq!(s.annotations.items[0].notes.len(), 1);
        assert_eq!(s.annotations.items[0].notes[0].text, "First note.");
        assert!(!s.annotations.attached_open);
    }
    #[test]
    fn close_and_navigation_preserve_typed_pending_drafts_but_new_source_or_account_do_not_restore_them()
     {
        for change in ["none", "source", "account"] {
            let mut s = fixture();
            selectable(&mut s);
            s.create_highlight_note(&mut Tx::default());
            let client = s
                .annotations
                .pending_note
                .as_ref()
                .unwrap()
                .client_id
                .clone();
            s.annotations.draft = TextEdit::new("A thought before any API call.");
            s.close_attached_annotation(&mut Tx::default());
            s.select("two".into());
            if change == "account" {
                s.epoch.fetch_add(1, Ordering::SeqCst);
            }
            if change == "source" {
                s.library
                    .documents
                    .iter_mut()
                    .find(|doc| doc.id == "one")
                    .unwrap()
                    .source_key = "changed-source".into();
                s.reader.sources.get_mut("one").unwrap().0 = "changed-source".into();
            }
            s.select("one".into());
            selectable(&mut s);
            s.create_highlight_note(&mut Tx::default());
            assert!(s.annotations.items.is_empty() && !s.annotations.busy);
            if change == "none" {
                assert_eq!(s.annotations.draft.text, "A thought before any API call.");
                assert_eq!(
                    s.annotations.pending_note.as_ref().unwrap().client_id,
                    client
                );
            } else {
                assert!(s.annotations.draft.text.is_empty());
                assert_ne!(
                    s.annotations.pending_note.as_ref().unwrap().client_id,
                    client
                );
            }
        }
    }
    #[test]
    fn failed_create_retries_one_receipt_and_failed_note_reuses_its_acknowledged_highlight() {
        for create_failed in [true, false] {
            let mut s = fixture();
            selectable(&mut s);
            s.create_highlight_note(&mut Tx::default());
            let save = pending_save(&mut s, "Keep this text through both receipts.");
            let item = created(&save, "acknowledged-highlight");
            let write = if create_failed {
                create_write(&save)
            } else {
                s.annotations.items.push(item.clone());
                s.adopt_pending_annotation(&item, &save);
                s.note_write("one", &item, &save).unwrap()
            };
            let request = s.annotation_request().unwrap();
            s.annotation_written(request, write, Err(ApiError::Network), &mut Tx::default());
            assert_eq!(s.annotations.draft.text, save.text);
            s.sync.offline = true;
            s.retry_attached_note(&mut Tx::default());
            assert_eq!(s.annotations.items.len(), 1);
            assert_eq!(s.annotations.items[0].notes.len(), 1);
            assert_eq!(
                s.annotations.items[0].notes[0].client_id,
                save.note_client_id
            );
            assert_eq!(s.annotations.items[0].notes[0].text, save.text);
            assert!(!s.annotations.attached_open && !s.annotations.offline && !s.sync.offline);
        }
    }
    #[test]
    fn an_accepted_save_finishes_after_clickaway_without_replacing_another_editor_and_stale_source_ack_is_ignored()
     {
        for navigate in [false, true] {
            let mut s = fixture();
            selectable(&mut s);
            s.create_highlight_note(&mut Tx::default());
            let save = pending_save(&mut s, "Frozen text from the original Keep.");
            let request = s.annotation_request().unwrap();
            s.close_attached_annotation(&mut Tx::default());
            if navigate {
                s.select("two".into());
            } else {
                s.annotations.items.push(Annotation {
                    id: "other".into(),
                    ..Default::default()
                });
                s.open_attached_annotation("other".into(), &mut Tx::default());
                s.annotations.draft = TextEdit::new("A newer editor draft.");
            }
            s.annotation_written(
                request.clone(),
                create_write(&save),
                Ok(client::AnnotationWrite {
                    previous_annotation: None,

                    user_id: "preview".into(),
                    document_id: request.document,
                    annotation: Some(created(&save, "saved-highlight")),
                    deleted_id: None,
                }),
                &mut Tx::default(),
            );
            if navigate {
                assert!(s.annotations.items.is_empty() && !s.annotations.attached_open);
            } else {
                assert_eq!(
                    s.annotations
                        .items
                        .iter()
                        .find(|item| item.id == "saved-highlight")
                        .unwrap()
                        .notes[0]
                        .text,
                    save.text
                );
                assert_eq!(s.annotations.selected.as_deref(), Some("other"));
                assert!(s.annotations.attached_open);
                assert_eq!(s.annotations.draft.text, "A newer editor draft.");
            }
        }
    }
    #[test]
    fn polling_a_lost_create_or_note_receipt_recovers_without_duplicate_or_empty_editor() {
        for note_saved in [false, true] {
            let mut s = fixture();
            selectable(&mut s);
            s.create_highlight_note(&mut Tx::default());
            let save = pending_save(
                &mut s,
                "A response can be lost without losing this thought.",
            );
            let mut item = created(&save, "recovered-highlight");
            if note_saved {
                item.notes.push(client::AnnotationNote {
                    id: "recovered-note".into(),
                    client_id: save.note_client_id.clone(),
                    text: save.text.clone(),
                    revision: 1,
                    ..Default::default()
                });
            }
            s.annotations.items = vec![item];
            s.reconcile_note_receipt();
            assert!(s.annotations.pending_note.is_none());
            assert_eq!(
                s.annotations.selected.as_deref(),
                Some("recovered-highlight")
            );
            if note_saved {
                assert!(!s.annotations.attached_open && s.annotations.draft.text.is_empty());
            } else {
                assert!(s.annotations.attached_open);
                assert_eq!(s.annotations.draft.text, save.text);
                s.save_annotation_note(&mut Tx::default());
                assert_eq!(s.annotations.items.len(), 1);
                assert_eq!(s.annotations.items[0].notes.len(), 1);
            }
        }
    }
    #[test]
    fn highlight_reselection_recolors_one_record_and_partial_overlap_remains_a_new_scope() {
        let mut s = fixture();
        let source = s.reader.sources.clone();
        selectable(&mut s);
        s.create_highlight("blue", &mut Tx::default());
        let id = s.annotations.items[0].id.clone();
        selectable(&mut s);
        s.create_highlight("pink", &mut Tx::default());
        assert_eq!(s.annotations.items.len(), 1);
        assert_eq!(s.annotations.items[0].id, id);
        assert_eq!(s.annotations.items[0].color, "pink");
        let raw = s.annotation_raw().unwrap().to_string();
        let start = raw.find("Good ideas").unwrap() + 5;
        s.annotation_selection(Some(start..start + 5), "ideas".into(), &mut Tx::default());
        s.create_highlight_note(&mut Tx::default());
        s.annotations.draft = TextEdit::new("A distinct scope.");
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(s.annotations.items.len(), 2);
        assert_eq!(s.reader.sources, source);
        assert!(!s.annotations.open);
    }
    #[test]
    fn late_note_receipt_advances_reopened_editor_revision_without_clearing_new_text() {
        let mut s = fixture();
        selectable(&mut s);
        s.create_highlight("blue", &mut Tx::default());
        let id = s.annotations.items[0].id.clone();
        s.begin_annotation_note(id.clone(), &mut Tx::default());
        s.annotations.draft = TextEdit::new("Original saved body");
        s.save_annotation_note(&mut Tx::default());
        s.open_attached_annotation(id.clone(), &mut Tx::default());
        let note = s.annotations.items[0].notes[0].clone();
        let submitted_generation = s.annotations.editor_generation;
        s.annotations.draft = TextEdit::new("First committed edit");
        s.annotations.submitted = Some(SubmittedNote {
            text: "First committed edit".into(),
            generation: submitted_generation,
            note_id: Some(note.id.clone()),
            client_id: None,
        });
        s.close_attached_annotation(&mut Tx::default());
        s.open_attached_annotation(id.clone(), &mut Tx::default());
        s.annotations.draft = TextEdit::new("Newer uncommitted edit");
        let mut item = s.annotations.items[0].clone();
        item.notes[0].text = "First committed edit".into();
        item.notes[0].revision = note.revision + 1;
        let request = s.annotation_request().unwrap();
        s.annotation_written(request.clone(), Write {
            created_annotation: None, path: "note".into(), pending_save: None,
            editor_generation: submitted_generation,
            body: serde_json::json!({"noteId":note.id,"expectedRevision":note.revision,"text":"First committed edit"}),
            clear_draft: Some("First committed edit".into()), draft_for: Some(id),
        }, Ok(client::AnnotationWrite {
previous_annotation: None,
 user_id: "preview".into(), document_id: request.document,
            annotation: Some(item), deleted_id: None }), &mut Tx::default());
        assert!(s.annotations.attached_open);
        assert_eq!(s.annotations.draft.text, "Newer uncommitted edit");
        assert_eq!(s.annotations.edit_revision, Some(note.revision + 1));
        assert!(s.annotations.note_client_id.is_none());
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(
            s.annotations.items[0].notes[0].text,
            "Newer uncommitted edit"
        );
        assert!(!s.annotations.attached_open);
    }
    #[test]
    fn late_menu_delete_preserves_reopened_note_as_a_new_unsaved_draft() {
        let mut s = fixture();
        selectable(&mut s);
        s.create_highlight("blue", &mut Tx::default());
        let id = s.annotations.items[0].id.clone();
        s.begin_annotation_note(id.clone(), &mut Tx::default());
        s.annotations.draft = TextEdit::new("Saved note");
        s.save_annotation_note(&mut Tx::default());
        s.open_attached_annotation(id.clone(), &mut Tx::default());
        let old_generation = s.annotations.editor_generation;
        let note = s.annotations.items[0].notes[0].clone();
        s.close_attached_annotation(&mut Tx::default());
        s.open_attached_annotation(id, &mut Tx::default());
        s.annotations.draft = TextEdit::new("Retain this newer draft");
        let mut item = s.annotations.items[0].clone();
        item.notes.clear();
        let request = s.annotation_request().unwrap();
        s.annotation_written(
            request.clone(),
            Write {
                created_annotation: None,
                path: "note/delete".into(),
                pending_save: None,
                editor_generation: old_generation,
                body: serde_json::json!({"noteId":note.id,"expectedRevision":note.revision}),
                clear_draft: None,
                draft_for: None,
            },
            Ok(client::AnnotationWrite {
                previous_annotation: None,

                user_id: "preview".into(),
                document_id: request.document,
                annotation: Some(item),
                deleted_id: None,
            }),
            &mut Tx::default(),
        );
        assert!(s.annotations.attached_open);
        assert_eq!(s.annotations.draft.text, "Retain this newer draft");
        assert!(s.annotations.editing_note.is_none());
        s.save_annotation_note(&mut Tx::default());
        assert_eq!(s.annotations.items[0].notes.len(), 1);
        assert_eq!(
            s.annotations.items[0].notes[0].text,
            "Retain this newer draft"
        );
    }
}
