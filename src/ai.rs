//! Account-fenced derivative requests. Summaries never enter the source cache.
use crate::{ApiError, Cache, Event, State, client, state::Page};
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiView {
    #[default]
    Source,
    Summary,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SummaryFormat {
    #[default]
    Notes,
    Tldr,
    Meeting,
    Teaching,
    Academic,
}
impl SummaryFormat {
    pub const ALL: [Self; 5] = [
        Self::Notes,
        Self::Tldr,
        Self::Meeting,
        Self::Teaching,
        Self::Academic,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Notes => "Notes",
            Self::Tldr => "TL;DR",
            Self::Meeting => "Meeting",
            Self::Teaching => "Teaching",
            Self::Academic => "Academic",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Summary,
    CancelSummary,
    Cleanup,
    CancelCleanup,
}
impl Operation {
    pub fn path(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::CancelSummary => "summary/cancel",
            Self::Cleanup => "cleanup",
            Self::CancelCleanup => "cleanup/cancel",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub document: String,
    pub source_key: String,
    pub generation: u64,
    pub account_epoch: u64,
}
struct Snapshot {
    value: client::AiDocument,
    cached: bool,
    next_poll: Instant,
}
impl Snapshot {
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.value.summary.as_ref().map_or(0, String::len)
            + self
                .value
                .cleaned_transcript
                .as_ref()
                .map_or(0, String::len)
            + self.value.summary_revision.len()
            + self.value.summary_status.len()
            + self.value.cleaning_status.len()
            + self.value.summary_error.as_ref().map_or(0, String::len)
            + self.value.cleaning_error.as_ref().map_or(0, String::len)
    }
}
pub struct AiState {
    pub overview_expanded: bool,
    overview_preview: RefCell<Option<(String, Rc<crate::overview::OverviewPreview>)>>,
    pub view: AiView,
    pub format: SummaryFormat,
    pub format_open: bool,
    pub include_notes: bool,
    pub summary: Option<String>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub cleanup_status: Option<String>,
    pub cleanup_error: Option<String>,
    pub cleaned_transcript: Option<String>,
    pub has_cleaned_transcript: bool,
    cleaned_revision: Option<u64>,
    pub show_cleaned: bool,
    pub cleaned_scroll: Rc<Cell<[f32; 2]>>,
    pub cleaned_max_scroll: Rc<Cell<[f32; 2]>>,
    pub can_summarize: bool,
    pub has_notes: bool,
    pub can_clean: bool,
    pub loaded: bool,
    pub loading: bool,
    pub busy: bool,
    pending_operation: Option<Operation>,
    pub cached: bool,
    pub offline: bool,
    pub summary_revision: String,
    action_error: Option<String>,
    cleanup_action_error: Option<String>,
    identity: Option<(String, String)>,
    account_epoch: u64,
    snapshots: crate::reader_cache::WarmCache<Snapshot>,
    request: Option<Request>,
    next_poll: Instant,
    cache_loaded: bool,
    live_refresh: bool,
    fence: Arc<AtomicU64>,
}
impl Default for AiState {
    fn default() -> Self {
        Self {
            overview_expanded: false,
            overview_preview: RefCell::new(None),
            view: AiView::Source,
            format: SummaryFormat::Notes,
            format_open: false,
            include_notes: false,
            summary: None,
            status: None,
            error: None,
            cleanup_status: None,
            cleanup_error: None,
            cleaned_transcript: None,
            has_cleaned_transcript: false,
            cleaned_revision: None,
            show_cleaned: false,
            cleaned_scroll: Default::default(),
            cleaned_max_scroll: Default::default(),
            can_summarize: false,
            has_notes: false,
            can_clean: false,
            loaded: false,
            loading: false,
            busy: false,
            pending_operation: None,
            cached: false,
            offline: false,
            summary_revision: String::new(),
            action_error: None,
            cleanup_action_error: None,
            identity: None,
            account_epoch: 0,
            snapshots: Default::default(),
            request: None,
            next_poll: Instant::now(),
            cache_loaded: false,
            live_refresh: false,
            fence: Arc::new(AtomicU64::new(0)),
        }
    }
}
impl AiState {
    fn stash_content(&mut self) {
        let Some(key) = self.identity.clone().filter(|_| self.loaded) else {
            return;
        };
        let snapshot = Snapshot {
            value: client::AiDocument {
                id: key.0.clone(),
                source_key: key.1.clone(),
                summary: self.summary.clone(),
                summary_status: self.status.clone().unwrap_or_default(),
                summary_revision: self.summary_revision.clone(),
                summary_error: (!self.offline && self.action_error.is_none())
                    .then(|| self.error.clone())
                    .flatten(),
                can_summarize: self.can_summarize,
                has_notes: self.has_notes,
                can_clean: self.can_clean,
                cleaning_status: self.cleanup_status.clone().unwrap_or_default(),
                cleaning_error: (!self.offline && self.cleanup_action_error.is_none())
                    .then(|| self.cleanup_error.clone())
                    .flatten(),
                cleaned_transcript: self.cleaned_transcript.clone(),
                has_cleaned_transcript: Some(self.has_cleaned_transcript),
                cleaned_revision: self.cleaned_revision,
                ..Default::default()
            },
            cached: self.cached,
            next_poll: if self.loading || self.busy {
                Instant::now()
            } else {
                self.next_poll
            },
        };
        let bytes = snapshot.bytes();
        self.snapshots.insert(key, snapshot, bytes);
    }
    /// Reuse a bounded preview until the saved summary text changes.
    pub(crate) fn overview_preview(&self) -> Option<Rc<crate::overview::OverviewPreview>> {
        let summary = self.summary.as_deref().filter(|s| !s.trim().is_empty())?;
        let mut end = summary.len().min(64 * 1024);
        while !summary.is_char_boundary(end) {
            end -= 1;
        }
        let input = &summary[..end];
        let mut cached = self.overview_preview.borrow_mut();
        if let Some((text, preview)) = cached.as_ref()
            && text == input
        {
            return Some(preview.clone());
        }
        let preview = Rc::new(crate::overview::OverviewPreview::from_markdown(input));
        *cached = Some((input.to_owned(), preview.clone()));
        Some(preview)
    }
    pub fn working(&self) -> bool {
        matches!(self.status.as_deref(), Some("queued" | "running"))
    }
    pub(crate) fn summary_working(&self) -> bool {
        self.working()
            || (self.busy
                && matches!(
                    self.pending_operation,
                    Some(Operation::Summary | Operation::CancelSummary)
                ))
    }
    pub fn cleanup_working(&self) -> bool {
        self.cleanup_status.as_deref() == Some("running")
    }
    fn apply(&mut self, value: client::AiDocument, cached: bool) {
        self.summary = value.summary.filter(|s| !s.trim().is_empty());
        self.status = Some(value.summary_status);
        self.summary_revision = value.summary_revision;
        self.error = self.action_error.clone().or(value.summary_error);
        self.cleanup_status = Some(value.cleaning_status);
        self.cleanup_error = self.cleanup_action_error.clone().or(value.cleaning_error);
        let included = value.cleaned_transcript_included != Some(false);
        let has_cleaned = value
            .has_cleaned_transcript
            .unwrap_or(value.cleaned_transcript.is_some());
        if included || !has_cleaned || self.cleaned_revision != value.cleaned_revision {
            let cleaned = if included {
                value.cleaned_transcript
            } else {
                None
            };
            if self.cleaned_transcript != cleaned {
                self.cleaned_scroll.set([0.0; 2]);
            }
            self.cleaned_transcript = cleaned;
        }
        self.cleaned_revision = value.cleaned_revision;
        self.has_cleaned_transcript = has_cleaned;
        if !has_cleaned {
            self.show_cleaned = false;
        }
        self.can_summarize = value.can_summarize;
        self.can_clean = value.can_clean;
        self.has_notes = value.has_notes;
        self.loaded = true;
        self.cached = cached;
    }
}
impl State {
    fn ai_identity(&self) -> Option<(String, String)> {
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
    pub(crate) fn ai_selection_changed(&mut self) {
        let identity = self.ai_identity();
        let account_epoch = self.epoch.load(Ordering::SeqCst);
        if identity == self.ai.identity && account_epoch == self.ai.account_epoch {
            return;
        }
        let same_account = account_epoch == self.ai.account_epoch;
        if same_account {
            self.ai.stash_content();
        }
        let snapshots = if same_account {
            std::mem::take(&mut self.ai.snapshots)
        } else {
            Default::default()
        };
        let same = identity.as_ref().map(|v| &v.0) == self.ai.identity.as_ref().map(|v| &v.0);
        self.ai.fence.fetch_add(1, Ordering::SeqCst);
        let fence = self.ai.fence.clone();
        let format = self.ai.format;
        let view = if same { self.ai.view } else { AiView::Source };
        self.ai = AiState {
            identity,
            account_epoch,
            snapshots,
            format,
            view,
            fence,
            ..Default::default()
        };
        if let Some(key) = self.ai.identity.clone()
            && let Some(saved) = self.ai.snapshots.take(&key)
        {
            self.ai.apply(saved.value, saved.cached);
            self.ai.next_poll = saved.next_poll;
            self.ai.cache_loaded = true;
        }
    }
    fn ai_request(&mut self) -> Option<Request> {
        let (document, source_key) = self.ai.identity.clone()?;
        let request = Request {
            document,
            source_key,
            generation: self.ai.fence.fetch_add(1, Ordering::SeqCst) + 1,
            account_epoch: self.epoch.load(Ordering::SeqCst),
        };
        self.ai.request = Some(request.clone());
        Some(request)
    }
    fn accepts_ai(&self, r: &Request) -> bool {
        self.ai.request.as_ref() == Some(r)
            && self.ai_identity().as_ref() == Some(&(r.document.clone(), r.source_key.clone()))
            && r.account_epoch == self.epoch.load(Ordering::SeqCst)
    }
    pub(crate) fn refresh_ai(&mut self, tx: &mut Tx) {
        self.ai.live_refresh = true;
        self.ai.next_poll = Instant::now();
        self.ai.offline = false;
        tx.wake_after(Duration::ZERO);
    }
    pub(crate) fn poll_ai(&mut self, tx: &mut Tx) -> bool {
        if self.demo {
            return false;
        }
        let before = self.ai.identity.clone();
        self.ai_selection_changed();
        let changed = before != self.ai.identity;
        if self.connection.busy
            || self.page != Page::Library
            || self.is_gallery()
            || self.ai.identity.is_none()
        {
            return changed;
        }
        let Some(session) = self.connection.session.clone() else {
            return changed;
        };
        if self.ai.loading || self.ai.busy {
            return changed;
        }
        let live = self.ai.live_refresh || self.ai.working() || self.ai.cleanup_working();
        if self.ai.cache_loaded && !live {
            return changed;
        }
        if Instant::now() < self.ai.next_poll {
            tx.wake_after(self.ai.next_poll.saturating_duration_since(Instant::now()));
            return changed;
        }
        let Some(request) = self.ai_request() else {
            return changed;
        };
        let include_cleaned = self.ai.show_cleaned && self.ai.cleaned_transcript.is_none();
        let load_cache = !self.ai.cache_loaded || include_cleaned;
        self.ai.cache_loaded = true;
        self.ai.loading = true;
        let worker = self.worker();
        let fence = self.ai.fence.clone();
        std::thread::spawn(move || {
            let active = || worker.active() && fence.load(Ordering::SeqCst) == request.generation;
            let cache = Cache::for_session(&session);
            let mut local_error = None;
            let cached = if load_cache {
                match &cache {
                    Ok(cache) => cache.access(&active, |s| s.read_ai(&request.document)),
                    Err(error) => Err(ApiError::Other(error.message())),
                }
            } else {
                Ok(None)
            };
            if let Ok(Some(Some(mut value))) = cached {
                if !include_cleaned {
                    value.has_cleaned_transcript = Some(
                        value
                            .has_cleaned_transcript
                            .unwrap_or(value.cleaned_transcript.is_some()),
                    );
                    value.cleaned_transcript = None;
                    value.cleaned_transcript_included = Some(false);
                }
                worker.send(Event::AiCached(request.clone(), value));
            } else if let Err(error) = cached {
                local_error = Some(error);
            }
            if !live {
                worker.send(Event::AiLocalDone(request, local_error));
                return;
            }
            if !active() {
                return;
            }
            let result = (|| -> Result<client::AiDocument, ApiError> {
                let cache = cache?;
                let values = client::ai_read(&session, &request.document, include_cleaned)?;
                if values.user_id != cache.user {
                    return Err(ApiError::Unauthorized);
                }
                let value = values
                    .documents
                    .into_iter()
                    .find(|v| v.id == request.document)
                    .ok_or_else(|| {
                        ApiError::Other("This document is no longer available.".into())
                    })?;
                if value.source_key == request.source_key {
                    let _ = cache.access(&active, |s| s.save_ai(&value));
                }
                Ok(value)
            })();
            worker.send(Event::AiRead(request, result));
        });
        true
    }
    pub(crate) fn ai_cached(&mut self, r: Request, value: client::AiDocument, tx: &mut Tx) {
        if !self.accepts_ai(&r) || value.id != r.document || value.source_key != r.source_key {
            return;
        }
        self.ai.apply(value, true);
        // Disk hydration is already complete. Do not reveal cached reading
        // content through the overview's interactive disclosure spring.
        tx.instant();
    }
    pub(crate) fn ai_local_done(&mut self, r: Request, error: Option<ApiError>, tx: &mut Tx) {
        if !self.accepts_ai(&r) {
            return;
        }
        self.ai.loading = false;
        if let Some(error) = error {
            self.ai.error = Some(error.message());
        }
        if (!self.ai.loaded
            || (self.ai.show_cleaned
                && self.ai.has_cleaned_transcript
                && self.ai.cleaned_transcript.is_none()))
            && !self.sync.offline
        {
            self.sync.next_sync = Instant::now();
        }
        tx.instant();
        tx.wake_after(Duration::ZERO);
    }
    pub(crate) fn ai_sidecar(&mut self, value: client::AiDocument, tx: &mut Tx) {
        self.ai_selection_changed();
        self.ai.snapshots.invalidate(&value.id);
        if self.ai.identity.as_ref() != Some(&(value.id.clone(), value.source_key.clone()))
            || self.ai.busy
        {
            return;
        }
        self.ai.cache_loaded = true;
        if let Some(r) = self.ai_request() {
            self.ai_received(r, Ok(value), tx);
        }
    }
    pub(crate) fn ai_received(
        &mut self,
        r: Request,
        result: Result<client::AiDocument, ApiError>,
        tx: &mut Tx,
    ) {
        if !self.accepts_ai(&r) {
            return;
        }
        self.ai.live_refresh = false;
        let was_working = self.ai.loaded && (self.ai.working() || self.ai.cleanup_working());
        let before = (
            self.ai.status.clone(),
            self.ai.cleanup_status.clone(),
            self.ai.error.clone(),
            self.ai.offline,
        );
        self.ai.loading = false;
        match result {
            Ok(value) if value.id == r.document && value.source_key == r.source_key => {
                let metadata_only = value.cleaned_transcript_included == Some(false);
                self.ai.apply(value, false);
                self.ai.offline = false;
                self.sync.offline = false;
                self.ai.next_poll = if metadata_only
                    && self.ai.show_cleaned
                    && self.ai.has_cleaned_transcript
                    && self.ai.cleaned_transcript.is_none()
                {
                    Instant::now()
                } else {
                    Instant::now()
                        + Duration::from_secs(if self.ai.working() || self.ai.cleanup_working() {
                            2
                        } else {
                            30
                        })
                };
            }
            Ok(_) => {
                self.ai.next_poll = Instant::now() + Duration::from_secs(2);
                self.refresh();
            }
            Err(error) => {
                self.ai.offline = matches!(error, ApiError::Network);
                self.ai.error = Some(error.message());
                self.ai.next_poll = Instant::now() + Duration::from_secs(15);
                if matches!(error, ApiError::Unauthorized) {
                    self.fail(error);
                }
            }
        }
        let after = (
            self.ai.status.clone(),
            self.ai.cleanup_status.clone(),
            self.ai.error.clone(),
            self.ai.offline,
        );
        // Initial availability/cache hydration lands still. Only a known job's
        // changed state explicitly animates a background receipt.
        if !was_working {
            tx.instant();
        } else if before != after && self.connection.session.is_some() {
            tx.animated();
        }
        tx.wake_after(self.ai.next_poll.saturating_duration_since(Instant::now()));
    }
    fn mutate_ai(&mut self, operation: Operation, tx: &mut Tx) {
        self.ai_selection_changed();
        if self.demo || self.connection.busy || self.ai.busy || self.library.trash {
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        let Some(request) = self.ai_request() else {
            return;
        };
        self.ai.busy = true;
        self.ai.pending_operation = Some(operation);
        self.ai.loading = false;
        self.ai.error = None;
        self.ai.cleanup_error = None;
        self.ai.action_error = None;
        self.ai.cleanup_action_error = None;
        self.ai.format_open = false;
        let format = self.ai.format;
        let include_notes = self.ai.include_notes && self.ai.has_notes;
        let worker = self.worker();
        std::thread::spawn(move || {
            if worker.active() {
                let result = client::ai_mutate(
                    &session,
                    operation,
                    &request.document,
                    format,
                    include_notes,
                );
                worker.send(Event::AiMutation(request, operation, result));
            }
        });
        if tx.by_keys() {
            tx.instant();
        } else {
            tx.animated();
        }
    }
    pub(crate) fn request_summary(&mut self, tx: &mut Tx) {
        self.mutate_ai(Operation::Summary, tx);
    }
    pub(crate) fn cancel_summary(&mut self, tx: &mut Tx) {
        self.mutate_ai(Operation::CancelSummary, tx);
    }
    pub(crate) fn request_cleanup(&mut self, tx: &mut Tx) {
        self.mutate_ai(Operation::Cleanup, tx);
    }
    pub(crate) fn cancel_cleanup(&mut self, tx: &mut Tx) {
        self.mutate_ai(Operation::CancelCleanup, tx);
    }
    pub(crate) fn ai_mutated(
        &mut self,
        r: Request,
        operation: Operation,
        result: Result<client::AiMutationResult, ApiError>,
        tx: &mut Tx,
    ) {
        if !self.accepts_ai(&r) {
            return;
        }
        self.ai.busy = false;
        self.ai.pending_operation = None;
        match result {
            Ok(v) => {
                match operation {
                    Operation::Summary => {
                        if v.status.as_deref() == Some("cooldown") {
                            self.ai.action_error = Some(format!(
                                "Try again in {} seconds.",
                                v.retry_after_ms.unwrap_or(1000).div_ceil(1000)
                            ));
                            self.ai.error = self.ai.action_error.clone();
                        } else {
                            self.ai.status = Some("queued".into());
                        }
                    }
                    Operation::CancelSummary => {
                        if v.cancelled == Some(true) {
                            self.ai.status = Some("failed".into());
                        }
                    }
                    Operation::Cleanup => {
                        self.ai.cleanup_status = Some(
                            if v.status.as_deref() == Some("ready") {
                                "ready"
                            } else {
                                "running"
                            }
                            .into(),
                        )
                    }
                    Operation::CancelCleanup => {
                        if v.cancelled == Some(true) {
                            self.ai.cleanup_status = Some("failed".into());
                        }
                    }
                }
                self.ai.offline = false;
                self.sync.offline = false;
            }
            Err(error) => {
                self.ai.offline = matches!(error, ApiError::Network);
                if matches!(operation, Operation::Cleanup | Operation::CancelCleanup) {
                    self.ai.cleanup_action_error = Some(error.message());
                    self.ai.cleanup_error = self.ai.cleanup_action_error.clone();
                } else {
                    self.ai.action_error = Some(error.message());
                    self.ai.error = self.ai.action_error.clone();
                }
                if matches!(error, ApiError::Unauthorized) {
                    self.fail(error);
                }
            }
        }
        self.ai.next_poll = Instant::now();
        tx.wake_after(Duration::ZERO);
        self.ai.live_refresh = true;
        self.sync.next_sync = Instant::now();
        if self.connection.session.is_some() {
            tx.animated();
        } else {
            // Authentication teardown must not retain the previous account's
            // reader or note/status surfaces for an exit animation.
            tx.instant();
        }
    }
    pub(crate) fn set_ai_view(&mut self, view: AiView, tx: &mut Tx) {
        if self.ai.view == view {
            return;
        }
        self.checkpoint_reading();
        self.dismiss_unfurl();
        self.close_menus();
        self.ai.view = view;
        self.ai.format_open = false;
        self.meeting.show_transcript = false;
        tx.keep_on_screen("document-content-controls");
        tx.instant();
    }
    pub(crate) fn show_cleaned_transcript(&mut self, show: bool, tx: &mut Tx) {
        if show && self.ai.cleaned_transcript.is_none() && !self.ai.has_cleaned_transcript {
            return;
        }
        self.checkpoint_reading();
        self.dismiss_unfurl();
        self.ai.show_cleaned = show;
        self.reader.transcript_open = true;
        if show && self.ai.cleaned_transcript.is_none() {
            self.ai.cache_loaded = false;
            self.ai.next_poll = Instant::now();
            tx.wake_after(Duration::ZERO);
        } else if !show {
            self.open_transcript(tx);
        }
        self.annotations.selection = None;
        self.reader.reflow_fraction = None;
        if let Some(id) = &self.reader.selected {
            let key = format!("source-scroll-{id}");
            let position = if show {
                self.ai.cleaned_scroll.get()
            } else {
                self.reader.scroll.get()
            };
            tx.scroll_to_instant(key, position[0], position[1]);
        }
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.ai_selection_changed();
        state
    }
    fn result() -> client::AiDocument {
        client::AiDocument {
            id: "one".into(),
            source_key: "preview".into(),
            summary: Some("## Kept summary\n\nRecorded evidence.".into()),
            summary_status: "ready".into(),
            summary_revision: "result-1:job-1:ready".into(),
            summary_result_id: Some("result-1".into()),
            can_summarize: true,
            ..Default::default()
        }
    }
    fn read(state: &mut State, value: client::AiDocument) {
        let request = state.ai_request().unwrap();
        state.ai_received(request, Ok(value), &mut Tx::default());
    }

    #[test]
    fn saved_overviews_stay_collapsed_when_cached_or_remote_content_arrives() {
        for dark in [false, true] {
            for cached in [false, true] {
                let mut s = state();
                s.ai.loading = true;
                let request = s.ai_request().unwrap();
                let mut rt = rune::Runtime::new(
                    s,
                    crate::ui::view,
                    (1120.0, 900.0),
                    rune::Env::new(dark, 1.0),
                );
                rt.frame(0.0);
                let mut value = result();
                value.summary = Some("## Overview\n\nKeep worthwhile ideas close, with their original context intact. A useful summary lets you understand the argument before returning to the source for its examples and qualifications.\n\n- Capture without interrupting your day.\n- Return to the original when details matter.\n- Keep your own thoughts alongside the source.".into());
                rt.update(|s, tx| {
                    if cached {
                        s.ai_cached(request, value, tx);
                    } else {
                        s.ai_received(request, Ok(value), tx);
                    }
                });
                rt.frame(0.0);
                let body = |rt: &rune::Runtime<State>| {
                    rt.elements()
                        .into_iter()
                        .find(|e| !e.exiting && e.key.as_deref() == Some("overview-body"))
                        .unwrap()
                        .rect
                };
                let first = body(&rt);
                assert!(!rt.state.ai.overview_expanded);
                assert!(rt.find("overview-gist").is_none());
                assert!(rt.find("overview-toggle").is_some());
                assert!(first[3] < 0.5);
                for _ in 0..60 {
                    rt.frame(1.0 / 120.0);
                }
                let final_rect = body(&rt);
                assert_eq!(
                    first, final_rect,
                    "Receiving saved content must not expand the overview"
                );
            }
        }
    }

    #[test]
    fn reading_revisit_keeps_summary_and_cleaned_transcript_without_a_loading_frame() {
        let mut state = state();
        let mut value = result();
        value.cleaned_transcript = Some("A saved, cleaned transcript.".into());
        value.cleaning_status = "ready".into();
        read(&mut state, value.clone());
        let next_poll = state.ai.next_poll;
        let revision = state.ai.summary_revision.clone();
        let start = Instant::now();
        for _ in 0..100 {
            state.ai.overview_expanded = true;
            state.select("two".into());
            assert!(!state.ai.overview_expanded);
            state.select("one".into());
            assert!(!state.ai.overview_expanded);
            assert!(
                state.ai.loaded,
                "A revisit must be ready before any worker receipt"
            );
            assert_eq!(state.ai.summary, value.summary);
            assert_eq!(state.ai.cleaned_transcript, value.cleaned_transcript);
            assert_eq!(state.ai.summary_revision, revision);
            assert_eq!(
                state.ai.next_poll, next_poll,
                "Navigation must not force a refresh"
            );
            assert!(!state.ai.loading);
            assert!(!state.ai.busy);
        }
        eprintln!("100 cached document round trips: {:?}", start.elapsed());
    }

    #[test]
    fn metadata_refresh_preserves_loaded_transcript_and_scroll_until_its_revision_changes() {
        let mut s = state();
        let mut value = result();
        value.cleaned_transcript = Some("Previously requested cleaned transcript".into());
        value.has_cleaned_transcript = Some(true);
        value.cleaned_revision = Some(2);
        read(&mut s, value.clone());
        s.ai.cleaned_scroll.set([0.0, 240.0]);
        value.cleaned_transcript = None;
        value.cleaned_transcript_included = Some(false);
        read(&mut s, value.clone());
        assert_eq!(
            s.ai.cleaned_transcript.as_deref(),
            Some("Previously requested cleaned transcript")
        );
        assert_eq!(s.ai.cleaned_scroll.get(), [0.0, 240.0]);
        value.cleaned_revision = Some(3);
        read(&mut s, value.clone());
        assert!(s.ai.cleaned_transcript.is_none());
        assert!(s.ai.has_cleaned_transcript);
        s.show_cleaned_transcript(true, &mut Tx::default());
        assert!(s.ai.show_cleaned);
        assert!(s.reader.transcript_open);
        assert!(s.reader.source_requests.is_empty());
        value.cleaned_transcript = Some("New requested rendition".into());
        value.cleaned_transcript_included = Some(true);
        read(&mut s, value);
        assert_eq!(
            s.ai.cleaned_transcript.as_deref(),
            Some("New requested rendition")
        );
        s.set_ai_view(AiView::Summary, &mut Tx::default());
        s.set_ai_view(AiView::Source, &mut Tx::default());
        assert!(
            s.ai.show_cleaned,
            "Summary navigation must preserve the deliberately chosen rendition"
        );
        assert!(s.reader.source_requests.is_empty());
    }

    #[test]
    fn warm_content_is_invalidated_by_source_changes_and_account_teardown() {
        let mut s = state();
        read(&mut s, result());
        s.select("two".into());
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .source_key = "changed".into();
        s.select("one".into());
        assert!(!s.ai.loaded);
        assert!(s.ai.summary.is_none());
        let mut current = result();
        current.source_key = "changed".into();
        read(&mut s, current);
        s.select("two".into());
        s.advance_account_epoch();
        s.select("one".into());
        assert!(!s.ai.loaded);
        assert!(s.ai.summary.is_none());
    }

    #[test]
    fn pending_summary_feedback_survives_polling_and_clears_on_failure_or_navigation() {
        let mut state = state();
        read(&mut state, result());
        let saved = state.ai.summary.clone();
        state.ai.busy = true;
        state.ai.pending_operation = Some(Operation::Summary);
        assert!(state.ai.summary_working());
        read(&mut state, result());
        assert!(
            state.ai.summary_working(),
            "An availability read must not hide a pending submission"
        );
        let request = state.ai_request().unwrap();
        state.ai_mutated(
            request,
            Operation::Summary,
            Err(ApiError::Network),
            &mut Tx::default(),
        );
        assert!(!state.ai.summary_working());
        assert!(!state.ai.busy);
        assert_eq!(state.ai.summary, saved);
        assert!(state.ai.offline);
        state.ai.busy = true;
        state.ai.pending_operation = Some(Operation::Summary);
        let old = state.ai_request().unwrap();
        state.select("two".into());
        assert!(!state.ai.summary_working());
        state.ai_mutated(
            old,
            Operation::Summary,
            Err(ApiError::Network),
            &mut Tx::default(),
        );
        assert!(!state.ai.summary_working());
        assert!(
            !state.ai.offline,
            "The old source cannot change the new source's feedback"
        );
    }

    #[test]
    fn pending_cleanup_does_not_claim_to_create_an_overview() {
        let mut state = state();
        read(&mut state, result());
        state.ai.busy = true;
        state.ai.pending_operation = Some(Operation::Cleanup);
        assert!(!state.ai.summary_working());
        state.ai.pending_operation = Some(Operation::CancelCleanup);
        assert!(!state.ai.summary_working());
    }

    #[test]
    fn summary_receipts_keep_the_shared_document_position() {
        let mut state = state();
        read(&mut state, result());
        state.set_ai_view(AiView::Summary, &mut Tx::default());
        state.reader.scroll.set([0.0, 420.0]);
        state.checkpoint_reading();
        assert!(
            !state
                .reading
                .positions
                .keys()
                .any(|key| key.starts_with("summary:"))
        );
        let mut running = result();
        running.summary_status = "running".into();
        running.summary_revision = "result-1:job-2:running".into();
        read(&mut state, running);
        assert_eq!(state.reader.scroll.get(), [0.0, 420.0]);
        let mut replaced = result();
        replaced.summary_result_id = Some("result-2".into());
        replaced.summary = Some("A newly generated body.".into());
        read(&mut state, replaced);
        assert_eq!(state.reader.scroll.get(), [0.0, 420.0]);
    }

    #[test]
    fn action_errors_survive_status_refreshes_and_read_errors_clear_on_recovery() {
        let mut state = state();
        read(&mut state, result());
        let request = state.ai_request().unwrap();
        state.ai_received(request, Err(ApiError::Network), &mut Tx::default());
        assert!(state.ai.offline && state.ai.error.is_some());
        assert!(
            state.ai.summary.is_some(),
            "Offline reads retain the last body"
        );
        read(&mut state, result());
        assert!(!state.ai.offline);
        assert_eq!(state.ai.error, None);
        let request = state.ai_request().unwrap();
        state.ai_mutated(
            request,
            Operation::Summary,
            Err(ApiError::Other("Savit Pro is required.".into())),
            &mut Tx::default(),
        );
        read(&mut state, result());
        assert_eq!(state.ai.error.as_deref(), Some("Savit Pro is required."));
        let request = state.ai_request().unwrap();
        state.ai_mutated(
            request,
            Operation::Cleanup,
            Err(ApiError::Other("Processing limit reached.".into())),
            &mut Tx::default(),
        );
        read(&mut state, result());
        assert_eq!(
            state.ai.cleanup_error.as_deref(),
            Some("Processing limit reached.")
        );
        let request = state.ai_request().unwrap();
        state.ai_mutated(
            request,
            Operation::Summary,
            Ok(client::AiMutationResult {
                status: Some("cooldown".into()),
                cancelled: None,
                retry_after_ms: Some(1501),
            }),
            &mut Tx::default(),
        );
        read(&mut state, result());
        assert_eq!(state.ai.error.as_deref(), Some("Try again in 2 seconds."));
        state.select("two".into());
        assert_eq!(state.ai.error, None);
        assert_eq!(state.ai.cleanup_error, None);
    }

    #[test]
    fn stale_requests_cannot_change_another_document_or_account() {
        let mut state = state();
        let old = state.ai_request().unwrap();
        let current = state.ai_request().unwrap();
        state.ai_received(old, Ok(result()), &mut Tx::default());
        assert!(state.ai.summary.is_none(), "Superseded read ignored");
        state.select("two".into());
        state.ai_received(current.clone(), Ok(result()), &mut Tx::default());
        assert!(state.ai.summary.is_none(), "Previous selection ignored");
        state.select("one".into());
        let request = state.ai_request().unwrap();
        state
            .library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .source_key = "new-source".into();
        state.ai_cached(request, result(), &mut Tx::default());
        assert!(state.ai.summary.is_none(), "Obsolete source cache ignored");
        state.ai_selection_changed();
        let request = state.ai_request().unwrap();
        state.advance_account_epoch();
        state.ai_received(request, Ok(result()), &mut Tx::default());
        assert!(state.ai.summary.is_none(), "Disconnected account ignored");
    }

    #[test]
    fn content_changes_share_one_document_reading_receipt() {
        let mut state = state();
        state.reader.scroll.set([0.0, 100.0]);
        read(&mut state, result());
        state.set_ai_view(AiView::Summary, &mut Tx::default());
        state.reader.scroll.set([0.0, 300.0]);
        state.checkpoint_reading();
        state.set_ai_view(AiView::Source, &mut Tx::default());
        assert_eq!(state.reader.scroll.get(), [0.0, 300.0]);
        state.set_ai_view(AiView::Summary, &mut Tx::default());
        assert_eq!(state.reader.scroll.get(), [0.0, 300.0]);
        assert!(!state.reading.positions.contains_key("summary:one"));
        assert_eq!(state.reading.positions["*"].reader, [0.0, 300.0]);
        assert_eq!(state.reading.positions["*"].source_key, "preview");
    }
}
