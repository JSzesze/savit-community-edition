//! Shared URL intake for the local and cloud libraries.
use crate::import_feedback::{Phase, Receipt, Source};
use crate::{ApiError, Document, Event, State, Tx, Worker, client, sync::Cache};
use std::{
    collections::{HashMap, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(crate) struct CaptureState {
    pub open: bool,
    pub url: rune::TextEdit,
    pub workspace: Option<String>,
    pub workspace_open: bool,
    pub busy: bool,
    pub error: Option<String>,
    // Retain the key after an ambiguous timeout, until the payload changes.
    pub submission: Option<(String, String, String, LinkAction)>,
    pub imports: HashMap<String, Import>,
    pub direct: bool,
    pub background: bool,
    pub queued: VecDeque<(String, String, bool, LinkAction)>,
    receipt: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkAction {
    Save,
    Import,
}

#[derive(Clone)]
pub(crate) struct Import {
    pub document: Document,
    pub stage: String,
    pub error: Option<String>,
}

/// Navigation intent captured before acknowledgement clears the submission.
struct SavedIntent {
    direct: bool,
    background: bool,
}

impl CaptureState {
    /// Stop UI work whose callbacks belonged to a canceled account-worker epoch.
    /// The server may already have accepted a submission, so its identity and
    /// payload remain available for an explicit, idempotent retry.
    pub(crate) fn interrupt_workers(&mut self) {
        if self.busy {
            self.busy = false;
            self.open = true;
            self.error = Some(
                "Saving was interrupted while disconnecting. Retry to check whether this link was saved."
                    .into(),
            );
        }
        for import in self.imports.values_mut().filter(|import| import.loading()) {
            import.stage = "unavailable".into();
            import.error = Some(
                "Link saved. Updates were interrupted while disconnecting; refresh the library to check extraction."
                    .into(),
            );
        }
    }

    fn begin_submission(&mut self, url: &str, workspace: &str, action: LinkAction) -> String {
        let request_id = match &self.submission {
            Some((old_url, old_workspace, id, old_action))
                if old_url == url && old_workspace == workspace && *old_action == action =>
            {
                id.clone()
            }
            _ => new_request_id(),
        };
        self.submission = Some((
            url.to_owned(),
            workspace.to_owned(),
            request_id.clone(),
            action,
        ));
        self.busy = true;
        self.error = None;
        request_id
    }

    fn acknowledge(&mut self, document: Document) -> SavedIntent {
        let intent = SavedIntent {
            direct: self.direct,
            background: self.background,
        };
        self.busy = false;
        self.open = false;
        self.url = Default::default();
        self.submission = None;
        self.error = None;
        if !document.is_saved_link() {
            self.imports.insert(
                document.id.clone(),
                Import {
                    document,
                    stage: "queued".into(),
                    error: None,
                },
            );
        }
        intent
    }

    fn update_progress(&mut self, status: &client::LinkStatus) {
        if let Some(import) = self.imports.get_mut(&status.document.id) {
            import.document = status.document.clone();
            import.stage = status.stage.clone();
            import.error = status.error.clone();
        }
    }

    fn submission_failed(&mut self, error: String) {
        self.busy = false;
        self.error = Some(error);
        self.open = true;
        // The request key belongs to this payload until success or a new payload.
        // A transport failure may arrive after the server accepted the link.
    }

    fn watch_failed(&mut self, id: &str, message: String) {
        if let Some(import) = self.imports.get_mut(id) {
            import.stage = "unavailable".into();
            import.error = Some(message);
        }
    }
}

pub(crate) fn new_request_id() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos(),
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

impl Import {
    pub fn loading(&self) -> bool {
        self.error.is_none()
            && !matches!(
                self.stage.as_str(),
                "completed" | "failed" | "cancelled" | "unavailable"
            )
    }
}

pub(crate) fn normalized_url(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Paste a link to save.".into());
    }
    let url = reqwest::Url::parse(value)
        .map_err(|_| "Enter a complete link starting with https://.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || value.len() > 4096
    {
        return Err("Enter a public HTTP or HTTPS link without a username or password.".into());
    }
    Ok(url.to_string())
}
// This is only a preview label. Convex makes the authoritative routing decision.
pub(crate) fn route_label(value: &str) -> &'static str {
    let host = reqwest::Url::parse(value.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_owned();
    let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if is("x.com") || is("twitter.com") {
        "X post or article"
    } else if crate::youtube::is_host(&host) {
        "YouTube transcript"
    } else if is("github.com") {
        "GitHub source"
    } else {
        "Article or webpage"
    }
}

pub(crate) fn workspace_options(workspaces: &[client::Workspace]) -> Vec<(String, String)> {
    let mut options = Vec::with_capacity(workspaces.len());
    for workspace in workspaces {
        let mut label = workspace.name.clone();
        let mut suffix = 2;
        while options.iter().any(|(name, _)| name == &label) {
            label = format!("{} ({suffix})", workspace.name);
            suffix += 1;
        }
        options.push((label, workspace.id.clone()));
    }
    options
}

impl State {
    pub(crate) fn capture_saved(&mut self, document: Document, tx: &mut Tx) {
        let intent = self.capture.acknowledge(document.clone());
        if let Some(receipt) = self.capture.receipt.take() {
            let phase = if document.is_saved_link() {
                Phase::Ready
            } else {
                Phase::Extracting
            };
            self.import_feedback.acknowledge(&receipt, &document, phase);
        }
        let id = document.id.clone();
        self.library.insert_document(document.clone());
        if !intent.background {
            self.search = Default::default();
        }
        if !intent.direct && !intent.background {
            self.switch_workspace(document.workspace_id.clone(), tx);
        }
        if !intent.background
            && self.library.in_workspace(&document)
            && self.page == crate::state::Page::Library
        {
            self.gallery.reading = self.shell.library_view == crate::layout::LibraryView::Gallery;
            self.reading.user_changed = true;
            self.select(id.clone());
            self.reveal_pasted_link(tx);
            tx.focus(format!("source-scroll-{id}"), false);
        }
        self.sync.next_sync = Instant::now();
    }

    pub(crate) fn capture_progress(&mut self, status: client::LinkStatus, tx: &mut Tx) {
        let id = status.document.id.clone();
        let changed_stage = self
            .capture
            .imports
            .get(&id)
            .is_some_and(|import| import.stage != status.stage || import.error != status.error);
        let completed = status.stage == "completed";
        let saved_link = status.document.is_saved_link();
        self.capture.update_progress(&status);
        if let Some(receipt) = self.import_feedback.document_receipt(&id) {
            let receipt = receipt.id.clone();
            let phase = match status.stage.as_str() {
                "completed" => Phase::Ready,
                "failed" | "cancelled" | "unavailable" => Phase::Failed,
                _ if status.error.is_some() => Phase::Failed,
                "uploading" => Phase::Uploading,
                _ => Phase::Extracting,
            };
            let retryable = phase == Phase::Failed && matches!(status.document.kind.as_str(), "web_article" | "github");
            self.import_feedback
                .set(&receipt, phase, status.error.clone(), retryable);
        }
        if !self.deletion.pending.contains_key(&id) {
            self.library.update_document(status.document);
        }
        self.gallery.image_style = None;
        if self.reader.selected.as_ref() == Some(&id) {
            self.request_reader_images();
        }
        if completed {
            self.sync.next_sync = Instant::now();
            if !saved_link
                && self.reader.selected.as_ref() == Some(&id)
                && self.reader.source.is_none()
            {
                self.retry_source(tx);
            }
        }
        if changed_stage {
            tx.animated();
        }
    }

    pub(crate) fn capture_failed(&mut self, error: ApiError, tx: &mut Tx) {
        if matches!(error, ApiError::Unauthorized) {
            self.capture.busy = false;
            self.fail(error);
        } else if let Some(receipt) = self.capture.receipt.take() {
            self.import_feedback
                .set(&receipt, Phase::Failed, Some(error.message()), true);
            self.capture.busy = false;
            if self.capture.open {
                self.capture.submission_failed(error.message());
                tx.focus("capture-url", false);
            }
            tx.animated();
        } else {
            self.capture.submission_failed(error.message());
            tx.focus("capture-url", false);
        }
    }

    pub(crate) fn capture_watch_failed(&mut self, id: &str, message: String) {
        if let Some(receipt) = self.import_feedback.document_receipt(id) {
            let receipt = receipt.id.clone();
            self.import_feedback
                .set(&receipt, Phase::Failed, Some(message.clone()), false);
        }
        self.capture.watch_failed(id, message);
    }

    pub(crate) fn paste_link(&mut self, text: &str, tx: &mut Tx) {
        if self.page != crate::state::Page::Library
            || self.capture.open
            || (self.is_local_library() && !self.can_import_files())
            || !crate::commands::Command::AddLink.enabled(self)
        {
            return;
        }
        let Ok(url) = normalized_url(text) else {
            return;
        };
        let Some(workspace) = self.capture_workspace() else {
            return;
        };
        self.enqueue_link(url, workspace, LinkAction::Import, false, true, tx);
    }

    pub(crate) fn paste_saved_link(&mut self, tx: &mut Tx) {
        if tx.key_repeat() || tx.text_input_focused() || !self.can_import_files() {
            return;
        }
        let Some(workspace) = self.capture_workspace() else {
            return;
        };
        let worker = self.worker();
        tx.read_clipboard(move |s: &mut State, content, tx| {
            if !worker.active() || !s.can_import_files() {
                return;
            }
            let text = content.text().trim();
            if let Ok(url) = normalized_url(text)
                && !text.chars().any(char::is_whitespace)
            {
                s.import_feedback.rejection = None;
                s.enqueue_link(url, workspace, LinkAction::Save, false, true, tx);
            } else {
                s.import_feedback.rejection = Some((
                    "No link to save".into(),
                    "Copy one HTTP or HTTPS link, then try again.".into(),
                ));
                tx.instant();
            }
        });
    }

    pub(crate) fn drop_links(&mut self, urls: &[String], tx: &mut Tx) {
        self.files.over = false;
        if !self.can_import_files() || !crate::commands::Command::AddLink.enabled(self) {
            return;
        }
        let Some(workspace) = self.capture_workspace() else {
            return;
        };
        for text in urls {
            match normalized_url(text) {
                Ok(url) => {
                    self.enqueue_link(url, workspace.clone(), LinkAction::Import, true, true, tx);
                }
                Err(message) => {
                    self.import_feedback.rejection = Some(("Couldn’t add link".into(), message));
                    tx.instant();
                }
            }
        }
    }

    pub(crate) fn retry_link_import(&mut self, id: &str, tx: &mut Tx) {
        if self.is_local_library() {
            self.retry_local_link(id, tx);
            return;
        }
        let Some(receipt) = self.import_feedback.get(id) else {
            return;
        };
        if let Some(document) = receipt.document.clone() {
            self.retry_article(&document, tx);
            return;
        }
        let Source::Link { url, action, background, .. } = &receipt.source
        else {
            return;
        };
        let (url, workspace, batch, action, background) = (
            url.clone(),
            receipt.workspace.clone(),
            receipt.batch,
            *action,
            *background,
        );
        if self.enqueue_link(url, workspace, action, background, false, tx) {
            if self.capture.receipt.as_deref() != Some(id) {
                self.import_feedback.set(id, Phase::Queued, None, false);
            }
            self.import_feedback.notify(batch);
        }
    }

    pub(crate) fn retry_article(&mut self, id: &str, tx: &mut Tx) {
        let Some(session) = self.connection.session.clone() else { return; };
        let Some(document) = self.library.document(id).filter(|doc|
            !doc.is_saved_link() && matches!(doc.kind.as_str(), "web_article" | "github")
                && doc.trashed_at.is_none()).cloned() else { return; };
        if self.capture.imports.get(id).is_some_and(Import::loading) {
            return;
        }
        self.capture.imports.insert(id.to_owned(), Import {
            document: document.clone(), stage: "queued".into(), error: None,
        });
        if let Some(receipt) = self.import_feedback.document_receipt(id) {
            let receipt_id = receipt.id.clone();
            self.import_feedback.set(&receipt_id, Phase::Queued, None, false);
        }
        let worker = self.worker();
        std::thread::spawn(move || match client::retry_article(&session, &document.id) {
            Ok(()) => watch(worker, session, document),
            Err(error) => worker.send(Event::LinkWatchFailed(document.id, error.message())),
        });
        tx.instant();
    }

    pub(crate) fn save_related_link(&mut self, url: &str, tx: &mut Tx) {
        if self.capture.open || !crate::commands::Command::AddLink.enabled(self) {
            return;
        }
        let Some(workspace) = self.related_workspace() else {
            return;
        };
        let Some(url) = crate::related_links::canonical(url) else {
            return;
        };
        if self.link_is_saved_or_queued(&url, &workspace) {
            return;
        }
        self.enqueue_link(url, workspace, LinkAction::Import, true, false, tx);
    }

    pub(crate) fn related_workspace(&self) -> Option<String> {
        self.reader
            .selected
            .as_ref()
            .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
            .and_then(|d| d.workspace_id.clone())
            .or_else(|| self.capture_workspace())
    }

    pub(crate) fn link_is_saved_or_queued(&self, url: &str, workspace: &str) -> bool {
        let same = |other: &str| crate::related_links::canonical(other).as_deref() == Some(url);
        self.library.documents.iter().any(|d| {
            d.workspace_id.as_deref() == Some(workspace)
                && d.source_url.as_deref().is_some_and(same)
        }) || self.capture.busy
            && self.capture.workspace.as_deref() == Some(workspace)
            && same(&self.capture.url.text)
            || self
                .capture
                .queued
                .iter()
                .any(|(u, w, _, _)| w == workspace && same(u))
    }

    fn enqueue_link(
        &mut self,
        url: String,
        workspace: String,
        action: LinkAction,
        background: bool,
        track: bool,
        tx: &mut Tx,
    ) -> bool {
        if self.is_local_library() {
            return self.queue_local_link(url, workspace, action, tx);
        }
        if self.capture.open
            || self.capture.busy
                && self.capture.url.text == url
                && self.capture.workspace.as_ref() == Some(&workspace)
                && self
                    .capture
                    .submission
                    .as_ref()
                    .is_some_and(|submission| submission.3 == action)
            || self
                .capture
                .queued
                .iter()
                .any(|(u, w, _, queued)| u == &url && w == &workspace && *queued == action)
        {
            return false;
        }
        if self.capture.busy && self.capture.queued.len() >= 16 {
            self.import_feedback.rejection = Some((
                "Link queue is full".into(),
                "Wait for a link to save, then try again.".into(),
            ));
            tx.instant();
            return false;
        }
        if track {
            let batch = self.import_feedback.begin_batch();
            if let Some(previous) = self.import_feedback.find_link(&url, &workspace, action) {
                let (id, batch) = (previous.id.clone(), previous.batch);
                self.import_feedback.set(&id, Phase::Queued, None, false);
                self.import_feedback.notify(batch);
            } else {
                let title = crate::ui::http_host(&url).unwrap_or_else(|| url.clone());
                self.import_feedback.add(Receipt {
                    id: format!("link-intake-{batch}"),
                    batch,
                    workspace: workspace.clone(),
                    title,
                    source: Source::Link {
                        url: url.clone(),
                        request: None,
                        action,
                        background,
                    },
                    phase: Phase::Queued,
                    error: None,
                    document: None,
                    retryable: false,
                });
                self.import_feedback.notify(batch);
            }
        }
        if !background {
            self.reveal_pasted_link(tx);
        }
        if self.capture.busy {
            self.capture.queued.push_back((url, workspace, background, action));
            tx.instant();
        } else {
            self.capture.url = rune::TextEdit::new(url);
            self.capture.workspace = Some(workspace);
            self.capture.direct = true;
            self.capture.background = background;
            self.submit_link(action, tx);
        }
        true
    }

    pub(crate) fn reveal_pasted_link(&mut self, tx: &mut Tx) {
        self.shell.sources.set_open(true);
        self.library.scroll.set([0.0; 2]);
        self.reading.pending_list = Some([0.0; 2]);
        tx.scroll_to_instant("library-scroll", 0.0, 0.0);
        tx.instant();
        self.save_layout();
    }

    pub(crate) fn capture_workspace(&self) -> Option<String> {
        self.library.workspace.clone().or_else(|| {
            self.library
                .workspaces
                .iter()
                .find(|w| w.is_default)
                .or(self.library.workspaces.first())
                .map(|w| w.id.clone())
        })
    }
    pub(crate) fn start_queued_link(&mut self, tx: &mut Tx) -> bool {
        if self.capture.busy || self.capture.open {
            return false;
        }
        let Some((url, workspace, background, action)) = self.capture.queued.pop_front() else {
            return false;
        };
        self.capture.url = rune::TextEdit::new(url);
        self.capture.workspace = Some(workspace);
        self.capture.direct = true;
        self.capture.background = background;
        self.submit_link(action, tx);
        if !self.capture.busy {
            self.capture.open = true;
            tx.focus("capture-url", false);
        }
        true
    }

    pub(crate) fn open_capture(&mut self, tx: &mut Tx) {
        self.show_library(tx);
        self.library.workspace_open = false;
        self.close_menus();
        if !self.capture.open && !self.capture.busy {
            self.capture.workspace = self.capture_workspace();
            self.capture.direct = false;
            self.capture.background = false;
        }
        self.capture.open = true;
        tx.instant();
        tx.focus("capture-url", true);
    }
    pub(crate) fn close_capture(&mut self) {
        // A pending request can already have committed: keep its state until acknowledged.
        if self.capture.busy {
            return;
        }
        self.capture.open = false;
        self.capture.workspace_open = false;
    }
    pub(crate) fn submit_link(&mut self, action: LinkAction, tx: &mut Tx) {
        if self.capture.busy {
            return;
        }
        let url = match normalized_url(&self.capture.url.text) {
            Ok(url) => url,
            Err(error) => {
                self.capture.error = Some(error);
                return;
            }
        };
        let Some(workspace) = self
            .capture
            .workspace
            .clone()
            .filter(|id| self.library.workspaces.iter().any(|w| &w.id == id))
        else {
            self.capture.error = Some("Choose a workspace for this link.".into());
            return;
        };
        if self.is_local_library() {
            if self.queue_local_link(url, workspace, action, tx) {
                self.capture = Default::default();
            }
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        let tracked = self.capture.direct
            .then(|| self.import_feedback.find_link(&url, &workspace, action))
            .flatten();
        self.capture.receipt = tracked.map(|receipt| receipt.id.clone());
        if let Some(receipt) = tracked
            && let Source::Link {
                request: Some(request),
                ..
            } = &receipt.source
        {
            self.capture.submission =
                Some((url.clone(), workspace.clone(), request.clone(), action));
        }
        let request_id = self.capture.begin_submission(&url, &workspace, action);
        if let Some(id) = &self.capture.receipt
            && let Some(receipt) = self.import_feedback.get_mut(id)
        {
            receipt.phase = Phase::SavingLink;
            receipt.error = None;
            receipt.retryable = false;
            if let Source::Link { request, .. } = &mut receipt.source {
                *request = Some(request_id.clone());
            }
        }
        tx.instant();
        if self.demo {
            return;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            match client::save_link(&session, &url, &workspace, &request_id, action) {
                Ok(saved) if session.user.id.as_ref() == Some(&saved.user_id) => {
                    let document = saved.document;
                    // Cache metadata before the source can be downloaded. If local I/O fails,
                    // still acknowledge the server save; a library refresh can repair it.
                    if let Ok(cache) = Cache::for_session(&session) {
                        let _ = cache.access(&|| worker.active(), |store| {
                            store.upsert_documents(std::slice::from_ref(&document))
                        });
                    }
                    worker.send(Event::LinkSaved(document.clone()));
                    if action == LinkAction::Import || saved.cover_pending {
                        watch(worker, session, document);
                    }
                }
                Ok(_) => worker.send(Event::LinkSaveFailed(ApiError::Unauthorized)),
                Err(error) => worker.send(Event::LinkSaveFailed(error)),
            }
        });
    }
}

fn watch(worker: Worker, session: client::Session, document: Document) {
    let cover_only = document.is_saved_link();
    let deadline = Instant::now() + Duration::from_secs(if cover_only { 18 } else { 600 });
    while worker.active() && Instant::now() < deadline {
        match client::link_status(&session, &document.id) {
            Ok(response)
                if session.user.id.as_ref() == Some(&response.status.user_id)
                    && response.status.document.id == document.id =>
            {
                if !cover_only || !response.cover_pending {
                    let status = response.status;
                    let done = !response.cover_pending && matches!(status.stage.as_str(), "completed" | "failed" | "cancelled");
                    if let Ok(cache) = Cache::for_session(&session) {
                        let _ = cache.access(&|| worker.active(), |store| {
                            store.upsert_documents(std::slice::from_ref(&status.document))
                        });
                    }
                    worker.send(Event::LinkProgress(status));
                    if done {
                        return;
                    }
                }
            }
            Ok(_) | Err(ApiError::Unauthorized) => {
                if !cover_only {
                    worker.send(Event::LinkSaveFailed(ApiError::Unauthorized));
                }
                return;
            }
            Err(ApiError::Network) => {} // The server job continues; reconnect without resubmitting.
            Err(error) => {
                if !cover_only {
                    worker.send(Event::LinkWatchFailed(document.id.clone(), error.message()));
                }
                return;
            }
        }
        // Logout cancels promptly, including while waiting between requests.
        for _ in 0..20 {
            if !worker.active() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if !cover_only {
        worker.send(Event::LinkWatchFailed(document.id, "Extraction is taking longer than expected. The link is saved; refresh the library to check again.".into()));
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn ambiguous_submission_retries_keep_identity_until_payload_or_workspace_changes() {
        let mut capture = CaptureState::default();
        let original = capture.begin_submission("https://example.com/article", "personal", LinkAction::Import);
        capture.submission_failed("Network timeout".into());
        assert!(capture.open);
        assert!(!capture.busy);
        assert_eq!(
            capture.begin_submission("https://example.com/article", "personal", LinkAction::Import),
            original
        );
        assert_ne!(
            capture.begin_submission("https://example.com/article", "personal", LinkAction::Save),
            original
        );
        let saved = capture.submission.as_ref().unwrap().2.clone();
        assert_ne!(
            capture.begin_submission("https://example.com/article", "work", LinkAction::Save),
            saved
        );
        let changed = capture.submission.as_ref().unwrap().2.clone();
        assert_ne!(
            capture.begin_submission("https://example.com/other", "work", LinkAction::Save),
            changed
        );
    }

    #[test]
    fn saved_background_link_keeps_queued_intake_and_tracks_watch_failure_independently() {
        let mut capture = CaptureState {
            direct: true,
            background: true,
            ..Default::default()
        };
        capture
            .queued
            .push_back(("https://example.com/next".into(), "work".into(), false, LinkAction::Import));
        capture.begin_submission("https://example.com/article", "personal", LinkAction::Import);
        let intent = capture.acknowledge(Document {
            id: "saved".into(),
            ..Default::default()
        });
        assert!(intent.direct && intent.background);
        assert!(capture.submission.is_none());
        assert_eq!(capture.queued.len(), 1);
        assert!(capture.imports["saved"].loading());
        capture.watch_failed("saved", "Check again later".into());
        assert!(!capture.imports["saved"].loading());
        assert!(capture.error.is_none());
        assert!(!capture.open);
    }

    #[test]
    fn interrupted_workers_preserve_idempotent_retry_and_queue_while_stopping_active_watches() {
        let mut state = State {
            demo: true,
            ..Default::default()
        };
        state.capture.url = rune::TextEdit::new("https://example.com/article");
        state.capture.workspace = Some("personal".into());
        state.capture.direct = true;
        state.capture.background = true;
        state
            .capture
            .queued
            .push_back(("https://example.com/next".into(), "work".into(), false, LinkAction::Import));
        state.capture.imports.insert(
            "watching".into(),
            Import {
                document: Document {
                    id: "watching".into(),
                    ..Default::default()
                },
                stage: "processing".into(),
                error: None,
            },
        );
        state.capture.imports.insert(
            "failed".into(),
            Import {
                document: Document {
                    id: "failed".into(),
                    ..Default::default()
                },
                stage: "failed".into(),
                error: Some("Existing extraction failure".into()),
            },
        );
        let key = state
            .capture
            .begin_submission("https://example.com/article", "personal", LinkAction::Import);
        state.capture.interrupt_workers();
        assert!(!state.capture.busy);
        assert!(state.capture.open);
        assert!(state.capture.error.is_some());
        assert_eq!(state.capture.url.text, "https://example.com/article");
        assert_eq!(state.capture.workspace.as_deref(), Some("personal"));
        assert!(state.capture.direct && state.capture.background);
        assert_eq!(
            state.capture.queued.front(),
            Some(&("https://example.com/next".into(), "work".into(), false, LinkAction::Import))
        );
        assert!(!state.start_queued_link(&mut Tx::default()));
        assert_eq!(state.capture.queued.len(), 1);
        assert!(!state.capture.imports["watching"].loading());
        assert_eq!(state.capture.imports["watching"].stage, "unavailable");
        assert_eq!(
            state.capture.imports["failed"].error.as_deref(),
            Some("Existing extraction failure")
        );
        assert_eq!(
            state
                .capture
                .begin_submission("https://example.com/article", "personal", LinkAction::Import),
            key
        );
    }
}
