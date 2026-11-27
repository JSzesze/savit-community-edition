//! Recording orchestration. Capture and its receipt belong to the active
//! library, independently of any mounted reader or floating widget.
use crate::{
    ApiError, Document, Event, Session, State, client,
    meeting_capture::{CaptureEvent, MeetingCapture, TranscriptTurn},
    meeting_format::{Analysis, Note, Transcript},
    meeting_view::{MeetingNote, MeetingPhase, SourceHealth},
};
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Receipt {
    request_id: String,
    document_id: String,
    user_id: String,
    api: String,
    title: String,
    destination: String,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    stopped: bool,
    #[serde(default)]
    uploaded: bool,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    widget_dismissed: bool,
    #[serde(default)]
    text: String,
    #[serde(default)]
    turns: Vec<TranscriptTurn>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Ticket {
    user_id: String,
    document: Document,
    #[serde(default)]
    upload_url: Option<String>,
    #[serde(default)]
    upload_headers: HashMap<String, String>,
    #[serde(default)]
    stage: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Key {
    api_key: String,
    model: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notes {
    document_id: String,
    text: String,
    updated_at: i64,
}
pub(crate) enum MeetingEvent {
    Prepared(Result<Ticket, ApiError>),
    LocalPrepared(Result<(PathBuf, Document, Receipt), ApiError>),
    Key(String, Result<Key, ApiError>),
    Uploaded(String, Result<Ticket, ApiError>),
    Analysis(String, Result<Value, ApiError>),
    Notes(String, bool, Result<Notes, ApiError>),
}
pub(crate) struct MeetingRuntime {
    capture: Option<MeetingCapture>,
    receipt: Option<Receipt>,
    root: Option<PathBuf>,
    loaded_account: bool,
    review_id: Option<String>,
    preparation: Option<Value>,
    stop_pending: bool,
    key_busy: bool,
    upload_busy: bool,
    analysis_busy: bool,
    analysis_dirty: bool,
    next_analysis: Instant,
    notes_version: i64,
    play_when_ready: bool,
    download_requested: bool,
    last_draft: String,
    pending_draft: String,
    draft_due: Option<Instant>,
    live_stale: bool,
    final_stale: bool,
    analysis_signature: String,
    draft_signature: String,
}
impl Default for MeetingRuntime {
    fn default() -> Self {
        Self {
            capture: None,
            receipt: None,
            root: None,
            loaded_account: false,
            review_id: None,
            preparation: None,
            stop_pending: false,
            key_busy: false,
            upload_busy: false,
            analysis_busy: false,
            analysis_dirty: false,
            next_analysis: Instant::now(),
            notes_version: 0,
            play_when_ready: false,
            download_requested: false,
            last_draft: String::new(),
            pending_draft: String::new(),
            draft_due: None,
            live_stale: false,
            final_stale: false,
            analysis_signature: String::new(),
            draft_signature: String::new(),
        }
    }
}
fn request<T: serde::de::DeserializeOwned>(
    session: &Session,
    path: &str,
    value: &Value,
) -> Result<T, ApiError> {
    client::validate_session(session)?;
    client::decode(
        client::cloud_client()?
            .post(format!("{}{path}", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(value)
            .send()
            .map_err(|_| ApiError::Network)?,
    )
}
fn root(session: &Session) -> Result<PathBuf, String> {
    let account = session
        .user
        .id
        .as_deref()
        .ok_or("Sign in before recording.")?;
    let base = std::env::var_os("SAVIT_RECORDINGS_DIR")
        .map(PathBuf::from)
        .or_else(|| crate::profile::data_directory().map(|root| root.join("recordings")))
        .ok_or("Could not locate the recording folder.")?;
    let hash = hex(&Sha256::digest(format!(
        "{}\n{account}",
        session.api_base_url
    )));
    let path = base.join(hash);
    private_directory(&path)?;
    Ok(path)
}

fn local_recording_root(store: &crate::store::Store) -> Result<PathBuf, String> {
    let path = store.account_dir().join("recordings");
    private_directory(&path)?;
    Ok(path)
}

fn recording_receipt(document: &Document, request_id: String, user_id: String, api: String, destination: String) -> Receipt {
    Receipt {
        request_id,
        document_id: document.id.clone(),
        user_id,
        api,
        title: document.title.clone(),
        destination,
        duration: 0.0,
        stopped: false,
        uploaded: false,
        complete: false,
        widget_dismissed: false,
        text: String::new(),
        turns: Vec::new(),
    }
}
fn private_directory(path: &Path) -> Result<(), String> {
    if path.ancestors().any(|p| p.is_symlink()) {
        return Err("The recording folder cannot contain symbolic links.".into());
    }
    std::fs::create_dir_all(path).map_err(|_| "Could not create the private recording folder.")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "Could not protect the recording folder.")?;
    }
    Ok(())
}
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.is_symlink() {
        return Err("The recording file cannot be a symbolic link.".into());
    }
    let temporary = path.with_extension("pending");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // A stale interrupted atomic write is never read as a completed receipt.
    if temporary.exists() {
        if temporary.is_symlink() {
            return Err("Unsafe recording checkpoint.".into());
        }
        std::fs::remove_file(&temporary).map_err(|_| "Could not replace recording checkpoint.")?;
    }
    let mut f = options
        .open(&temporary)
        .map_err(|_| "Could not write recording checkpoint.")?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| "Could not save recording checkpoint.")?;
    std::fs::rename(temporary, path)
        .and_then(|_| std::fs::File::open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?))
        .and_then(|directory| directory.sync_all())
        .map_err(|_| "Could not publish recording checkpoint.".into())
}
impl MeetingRuntime {
    fn directory(&self) -> Option<PathBuf> {
        Some(
            self.root.as_ref()?.join(
                self.receipt
                    .as_ref()
                    .map(|r| r.document_id.as_str())
                    .or(self.review_id.as_deref())?,
            ),
        )
    }
    fn audio(&self) -> Option<PathBuf> {
        Some(self.directory()?.join("audio.wav"))
    }
    fn checkpoint(&self) -> Result<(), String> {
        if self.receipt.is_some() && self.directory().is_none() {
            return Err(
                "The recording folder is unavailable. Your recording destination was retained."
                    .into(),
            );
        }
        if let (Some(receipt), Some(directory)) = (&self.receipt, self.directory()) {
            private_directory(&directory)?;
            write_private(
                &directory.join("receipt.json"),
                &serde_json::to_vec(receipt).map_err(|_| "Invalid recording checkpoint.")?,
            )?;
        }
        Ok(())
    }
    fn helper(&mut self) -> Result<&mut MeetingCapture, String> {
        if self.capture.is_none() {
            self.capture = Some(MeetingCapture::spawn()?);
        }
        Ok(self.capture.as_mut().unwrap())
    }
}

impl State {
    pub(crate) fn meeting_start(&mut self, _tx: &mut Tx) {
        if self.demo {
            self.meeting.widget_dismissed = false;
            self.meeting.phase = MeetingPhase::Recording;
            self.meeting.elapsed = 0.0;
            return;
        }
        if self.meeting.phase.capturing() || self.meeting.phase.working() {
            return;
        }
        self.meeting.widget_dismissed = false;
        if let Some(cache) = self.local_library.clone() {
            self.meeting_start_local(cache);
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        let recording_root = match root(&session) {
            Ok(path) => path,
            Err(message) => {
                self.meeting.error = Some(message);
                self.meeting.phase = MeetingPhase::Failed;
                return;
            }
        };
        if let Some(overlay) = self.meeting_overlay.as_mut() {
            let _ = overlay.drain();
            overlay.hide();
        }
        let workspace = self
            .library
            .workspace
            .as_ref()
            .and_then(|id| self.library.workspaces.iter().find(|w| &w.id == id))
            .or_else(|| self.library.workspaces.iter().find(|w| w.is_default));
        let Some(workspace) = workspace else {
            self.meeting.error = Some("Choose a workspace before recording.".into());
            return;
        };
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let request_id = format!("meeting-{:x}-{nanos:x}", std::process::id());
        let title = "Meeting recording".to_owned();
        let destination = workspace.name.clone();
        let payload = json!({"operation":"prepare","requestId":request_id,"workspaceId":workspace.id,"title":title});
        self.meeting_checkpoint();
        self.meeting_runtime.capture.take();
        self.meeting_runtime = MeetingRuntime {
            loaded_account: true,
            root: Some(recording_root),
            preparation: Some(payload.clone()),
            ..Default::default()
        };
        self.meeting = crate::meeting_view::MeetingView {
            phase: MeetingPhase::Preparing,
            title,
            destination,
            ..Default::default()
        };
        let worker = self.worker();
        std::thread::spawn(move || {
            worker.send(Event::Meeting(MeetingEvent::Prepared(request(
                &session,
                "/api/v1/desktop/meeting",
                &payload,
            ))))
        });
    }

    fn meeting_start_local(&mut self, cache: crate::Cache) {
        if self.connection.busy {
            return;
        }
        let Some(workspace) = self.capture_workspace().and_then(|id| {
            self.library.workspaces.iter().find(|workspace| workspace.id == id)
        }) else {
            return;
        };
        if let Some(overlay) = self.meeting_overlay.as_mut() {
            let _ = overlay.drain();
            overlay.hide();
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let id = format!("recording{:x}{:x}", std::process::id(), now.as_nanos());
        let document = Document {
            source_key: format!("local-recording:{id}"),
            id,
            title: "Meeting recording".into(),
            kind: "audio_recording".into(),
            workspace_id: Some(workspace.id.clone()),
            created_at: now.as_millis() as i64,
            updated_at: now.as_millis() as i64,
            sidecar_revision: "local".into(),
            ..Default::default()
        };
        let destination = workspace.name.clone();
        let receipt = recording_receipt(&document, document.id.clone(), cache.user.clone(), cache.api.clone(), destination.clone());
        self.meeting_checkpoint();
        self.meeting_runtime = MeetingRuntime { loaded_account: true, ..Default::default() };
        self.meeting = crate::meeting_view::MeetingView {
            phase: MeetingPhase::Preparing,
            title: document.title.clone(),
            destination,
            ..Default::default()
        };
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = cache.access(&|| worker.active(), |store| {
                let root = local_recording_root(store)?;
                let directory = root.join(&document.id);
                private_directory(&directory)?;
                write_private(
                    &directory.join("receipt.json"),
                    &serde_json::to_vec(&receipt).map_err(|_| "Invalid recording checkpoint.")?,
                )?;
                std::fs::File::open(&root).and_then(|folder| folder.sync_all())
                    .map_err(|_| "Could not save the recording folder.")?;
                store.upsert_documents(std::slice::from_ref(&document))?;
                Ok(root)
            });
            match result {
                Ok(Some(root)) => worker.send(Event::Meeting(MeetingEvent::LocalPrepared(Ok((root, document, receipt))))),
                Ok(None) => {}
                Err(error) => worker.send(Event::Meeting(MeetingEvent::LocalPrepared(Err(error)))),
            }
        });
    }

    fn meeting_accept_prepared(&mut self, document: Document, receipt: Receipt) {
        self.meeting.document_id = Some(document.id.clone());
        self.meeting_runtime.receipt = Some(receipt);
        if !self.is_local_library() && let Err(error) = self.meeting_runtime.checkpoint() {
            self.meeting.phase = MeetingPhase::Failed;
            self.meeting.error = Some(error);
            return;
        }
        self.library.insert_document(document.clone());
        self.select(document.id);
        if self.shell.library_view == crate::layout::LibraryView::Gallery {
            self.gallery.reading = true;
        }
        if self.meeting_runtime.stop_pending {
            let local = self.is_local_library();
            if let Some(receipt) = self.meeting_runtime.receipt.as_mut() {
                receipt.stopped = true;
                receipt.uploaded = !local; // terminal cloud cancellation
            }
            let _ = self.meeting_runtime.checkpoint();
            if let Some(id) = self.meeting.document_id.clone() {
                self.change_trash(&id, true, &mut Tx::default());
            }
            self.meeting = Default::default();
            self.meeting_runtime.receipt = None;
            self.meeting_runtime.preparation = None;
            self.meeting_runtime.stop_pending = false;
            return;
        }
        if let Some(directory) = self.meeting_runtime.directory()
            && let Err(error) = self.meeting_runtime.helper().and_then(|helper| helper.start(&directory))
        {
            self.meeting.phase = MeetingPhase::Failed;
            self.meeting.error = Some(error);
        }
        self.meeting_read_notes();
    }
    pub(crate) fn meeting_dismiss_widget(&mut self) {
        if !matches!(self.meeting.phase, MeetingPhase::Interrupted | MeetingPhase::Failed) {
            return;
        }
        self.meeting_notes_checkpoint();
        self.meeting_persist_draft();
        if let Some(receipt) = self.meeting_runtime.receipt.as_mut() {
            let previous = receipt.widget_dismissed;
            receipt.widget_dismissed = true;
            if let Err(error) = self.meeting_runtime.checkpoint() {
                self.meeting_runtime.receipt.as_mut().unwrap().widget_dismissed = previous;
                self.meeting.error = Some(error);
                return;
            }
        }
        self.meeting.widget_dismissed = true;
    }

    pub(crate) fn meeting_stop(&mut self) {
        if !self.meeting.phase.can_stop() {
            return;
        }
        self.meeting_runtime.stop_pending = true;
        self.meeting.phase = MeetingPhase::Stopping;
        if let Some(capture) = self.meeting_runtime.capture.as_mut()
            && let Err(error) = capture.stop()
        {
            self.meeting.error = Some(error);
            self.meeting.phase = MeetingPhase::Interrupted;
        }
    }
    pub(crate) fn meeting_open(&mut self) {
        self.page = crate::state::Page::Library;
        if self.is_local_library() {
            self.show_library_home(&mut Tx::default());
        }
        if let Some(id) = self.meeting.document_id.clone() {
            self.select(id);
            if self.shell.library_view == crate::layout::LibraryView::Gallery {
                self.gallery.reading = true;
            }
        }
    }
    pub(crate) fn local_recording_in_progress(&self, id: &str) -> bool {
        self.is_local_library()
            && ((self.meeting.phase.capturing()
                    && self.meeting.document_id.as_deref() == Some(id)
                    && self.meeting_runtime.receipt.as_ref().is_some_and(|receipt| !receipt.stopped))
                || self.meeting_processing.job.as_ref().is_some_and(|(job, _)| job == id)
                || self.meeting_processing.live.contains_key(id))
    }
    pub(crate) fn meeting_toggle_insights(&mut self) {
        self.meeting.show_live_insights = !self.meeting.show_live_insights;
        self.meeting.ai_stale = if self.meeting.final_insights() {
            self.meeting_runtime.final_stale
        } else {
            self.meeting_runtime.live_stale
        };
    }
    pub(crate) fn meeting_retry_transcript(&mut self) {
        self.meeting.transcription_error = None;
        self.meeting_get_key();
    }
    pub(crate) fn meeting_toggle_playback(&mut self) {
        if self.meeting.phase.capturing() {
            return;
        }
        if self.meeting.playing {
            if let Some(capture) = self.meeting_runtime.capture.as_mut() {
                let _ = capture.pause();
            }
            self.meeting.playing = false;
            self.meeting.playback_level = 0.0;
            return;
        }
        let path = self.meeting_audio_path();
        if let Some(path) = path {
            let seek_id = self.meeting.playback_seek_id;
            match self
                .meeting_runtime
                .helper()
                .and_then(|c| c.play(&path, self.meeting.playback_position, seek_id))
            {
                Ok(()) => self.meeting.playback_loading = true,
                Err(e) => {
                    self.meeting.error = Some(e);
                    self.meeting.playback_loading = false;
                    self.meeting.playing = false;
                }
            }
        } else {
            self.meeting_runtime.play_when_ready = true;
            self.meeting.playback_loading = true;
        }
    }
    fn meeting_audio_path(&self) -> Option<PathBuf> {
        self.meeting_runtime
            .audio()
            .filter(|p| p.is_file() && !p.is_symlink())
            .or_else(|| {
                self.meeting
                    .document_id
                    .as_ref()
                    .and_then(|id| self.originals.entries.get(id))
                    .and_then(|e| e.snapshot.local_path.clone())
            })
    }

    pub(crate) fn local_meeting_processing_target(&self) -> Option<(String, PathBuf, f64)> {
        if !self.is_local_library() || self.meeting.phase != MeetingPhase::Ready {
            return None;
        }
        let receipt = self.meeting_runtime.receipt.as_ref()?;
        let document = self.library.document(&receipt.document_id)?;
        if self.reader.selected.as_ref() != Some(&receipt.document_id)
            || document.trashed_at.is_some() || !receipt.stopped || receipt.duration <= 0.0
        {
            return None;
        }
        let directory = self.meeting_runtime.directory()?;
        let audio = directory.join("audio.wav");
        (audio.is_file() && !audio.is_symlink() && !directory.is_symlink())
            .then(|| (receipt.document_id.clone(), directory, receipt.duration))
    }

    pub(crate) fn reload_local_meeting_processing(&mut self, id: &str) {
        if !self.is_local_library() || self.meeting.document_id.as_deref() != Some(id) {
            return;
        }
        let Some(directory) = self.meeting_runtime.directory() else { return };
        let Some(receipt) = self.meeting_read_receipt(&directory) else { return };
        self.meeting.transcript = map_turns(&receipt.turns);
        self.meeting.transcript_text = receipt.text;
        self.restore_local_insights(&directory);
    }

    fn restore_local_insights(&mut self, directory: &Path) {
        if let Some((chunks, summary)) = crate::meeting_processing::read_notes(directory) {
            self.meeting.live_note = Some(chunks);
            self.meeting.final_note = Some(summary);
        } else {
            self.meeting.live_note = crate::meeting_processing::live::read_note(directory);
            self.meeting.final_note = None;
        }
    }
    pub(crate) fn meeting_seek(&mut self, position: f64) {
        if !position.is_finite() {
            return;
        }
        self.meeting_seek_to(position.max(0.0).min(self.meeting.duration.max(self.meeting.elapsed)));
    }
    pub(crate) fn meeting_seek_search(&mut self, seconds: u64) {
        // A synced recording may not know its length until playback loads.
        // Keep the requested start so the first Play starts at the match.
        if self.meeting.duration.max(self.meeting.elapsed) > 0.0 {
            self.meeting_seek(seconds as f64);
        } else {
            self.meeting_seek_to(seconds as f64);
        }
    }
    fn meeting_seek_to(&mut self, position: f64) {
        self.meeting.playback_position = position;
        self.meeting.recorder_motion.seek(self.meeting.playback_position, self.meeting.duration);
        self.meeting.playback_seek_id += 1;
        if let Some(c) = self.meeting_runtime.capture.as_mut() {
            let _ = c.seek(self.meeting.playback_position, self.meeting.playback_seek_id);
        }
    }
    fn meeting_get_key(&mut self) {
        if self.meeting_runtime.key_busy {
            return;
        }
        let (Some(session), Some(id)) = (
            self.connection.session.clone(),
            self.meeting.document_id.clone(),
        ) else {
            return;
        };
        self.meeting_runtime.key_busy = true;
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = request(
                &session,
                "/api/v1/desktop/meeting/transcription-key",
                &json!({"documentId":id}),
            );
            worker.send(Event::Meeting(MeetingEvent::Key(id, result)));
        });
    }
    pub(crate) fn meeting_refresh_ai(&mut self, final_note: bool) {
        self.meeting_send_analysis(if final_note { "final" } else { "live" }, true);
    }
    fn meeting_send_analysis(&mut self, operation: &str, force: bool) {
        if self.meeting_runtime.analysis_busy {
            return;
        }
        let (Some(session), Some(id)) = (
            self.connection.session.clone(),
            self.meeting.document_id.clone(),
        ) else {
            return;
        };
        let mut payload = json!({"operation":operation,"documentId":id,"force":force});
        if operation == "ingest" {
            if let Some(r) = &self.meeting_runtime.receipt {
                // The last Soniox speaker chunk can still grow. Only sealed
                // chunks become AI evidence until the stream has finished.
                let sealed = if r.complete {
                    r.turns.len()
                } else {
                    r.turns.len().saturating_sub(1)
                };
                payload["turns"] = serde_json::to_value(&r.turns[..sealed]).unwrap_or(json!([]));
                payload["complete"] = json!(r.complete);
            } else {
                return;
            }
        }
        self.meeting_runtime.analysis_busy = true;
        self.meeting_runtime.analysis_dirty = false;
        self.meeting_runtime.next_analysis = Instant::now() + Duration::from_secs(5);
        if operation != "state" {
            self.meeting.ai_error = None;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = request(&session, "/api/v1/desktop/meeting/analysis", &payload);
            worker.send(Event::Meeting(MeetingEvent::Analysis(id, result)));
        });
    }
    pub(crate) fn meeting_save_notes(&mut self) {
        if self.meeting.notes_saving {
            return;
        }
        if self.is_local_library() {
            if let Some(directory) = self.meeting_runtime.directory() {
                let text = &self.meeting.notes.text;
                let version = self.meeting_runtime.notes_version.saturating_add(1);
                let bytes = serde_json::to_vec(&json!({"draft":text,"saved":text,"version":version})).unwrap_or_default();
                if bytes.len() > 256 * 1024 {
                    self.meeting.notes_error = Some("These recording notes are too long to save.".into());
                    return;
                }
                match write_private(&directory.join("notes.json"), &bytes) {
                    Ok(()) => {
                        self.meeting_runtime.notes_version = version;
                        self.meeting_runtime.last_draft = text.clone();
                        self.meeting_runtime.draft_signature = hex(&Sha256::digest(&bytes));
                        self.meeting.saved_notes = text.clone();
                        self.meeting.notes_error = None;
                    }
                    Err(error) => self.meeting.notes_error = Some(error),
                }
            }
            return;
        }
        let (Some(session), Some(id)) = (
            self.connection.session.clone(),
            self.meeting.document_id.clone(),
        ) else {
            return;
        };
        self.meeting.notes_saving = true;
        self.meeting.notes_error = None;
        let text = self.meeting.notes.text.clone();
        let version = self.meeting_runtime.notes_version;
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = request(
                &session,
                "/api/v1/desktop/meeting/notes",
                &json!({"documentId":id,"text":text,"expectedUpdatedAt":version}),
            );
            worker.send(Event::Meeting(MeetingEvent::Notes(id, true, result)));
        });
    }
    pub(crate) fn meeting_reload_notes(&mut self) {
        if let Some(directory) = self.meeting_runtime.directory() {
            let backup = json!({"draft":self.meeting.notes.text,"saved":self.meeting.saved_notes,"version":self.meeting_runtime.notes_version});
            if let Err(error) = private_directory(&directory).and_then(|_| {
                write_private(
                    &directory.join("notes-draft-backup.json"),
                    &serde_json::to_vec(&backup).unwrap_or_default(),
                )
            }) {
                self.meeting.notes_error = Some(error);
                return;
            }
        }
        self.meeting.notes = rune::TextEdit::new(&self.meeting.saved_notes);
        self.meeting.notes_error = None;
        self.meeting_read_notes();
    }
    fn meeting_read_notes(&mut self) {
        let (Some(session), Some(id)) = (
            self.connection.session.clone(),
            self.meeting.document_id.clone(),
        ) else {
            return;
        };
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = (|| {
                client::validate_session(&session)?;
                client::decode(
                    client::cloud_client()?
                        .get(format!(
                            "{}/api/v1/desktop/meeting/notes",
                            session.api_base_url
                        ))
                        .bearer_auth(&session.access_token)
                        .query(&[("documentId", &id)])
                        .send()
                        .map_err(|_| ApiError::Network)?,
                )
            })();
            worker.send(Event::Meeting(MeetingEvent::Notes(id, false, result)));
        });
    }
    pub(crate) fn meeting_retry(&mut self) {
        self.meeting.error = None;
        if let Some(receipt) = self.meeting_runtime.receipt.as_ref() {
            if !receipt.stopped || (self.is_local_library() && self.meeting_audio_path().is_none()) {
                if let Some(directory) = self.meeting_runtime.directory() {
                    match self
                        .meeting_runtime
                        .helper()
                        .and_then(|c| c.recover(&directory))
                    {
                        Ok(()) => {}
                        Err(e) => self.meeting.error = Some(e),
                    }
                }
                return;
            }
            if self.is_local_library() {
                self.meeting.phase = MeetingPhase::Ready;
                return;
            }
            if !receipt.complete {
                self.meeting.phase = MeetingPhase::Transcribing;
                self.meeting_get_key();
            } else {
                self.meeting_upload();
            }
        } else if let Some(cache) = self.local_library.clone() {
            self.meeting_start_local(cache);
        } else if let (Some(payload), Some(session)) = (
            self.meeting_runtime.preparation.clone(),
            self.connection.session.clone(),
        ) {
            self.meeting.phase = MeetingPhase::Preparing;
            self.meeting_runtime.stop_pending = false;
            let worker = self.worker();
            std::thread::spawn(move || {
                worker.send(Event::Meeting(MeetingEvent::Prepared(request(
                    &session,
                    "/api/v1/desktop/meeting",
                    &payload,
                ))))
            });
        }
    }
    fn meeting_upload(&mut self) {
        if self.meeting_runtime.upload_busy {
            return;
        }
        let (Some(session), Some(receipt), Some(path)) = (
            self.connection.session.clone(),
            self.meeting_runtime.receipt.clone(),
            self.meeting_runtime.audio(),
        ) else {
            return;
        };
        if !receipt.stopped || !receipt.complete || receipt.uploaded {
            return;
        }
        self.meeting_runtime.upload_busy = true;
        self.meeting.phase = MeetingPhase::Uploading;
        let worker = self.worker();
        let id = receipt.document_id.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let size = std::fs::metadata(&path)
                    .map_err(|_| ApiError::Other("Saved audio is unavailable.".into()))?
                    .len();
                let mut file = std::fs::File::open(&path).map_err(|_| ApiError::Network)?;
                let mut hash = Sha256::new();
                let mut buffer = [0u8; 65536];
                loop {
                    let n = file.read(&mut buffer).map_err(|_| ApiError::Network)?;
                    if n == 0 {
                        break;
                    }
                    hash.update(&buffer[..n]);
                }
                let digest = hex(&hash.finalize());
                let ticket: Ticket = request(
                    &session,
                    "/api/v1/desktop/meeting",
                    &json!({"operation":"upload","requestId":receipt.request_id,"documentId":id,"fileSize":size,"duration":receipt.duration,"sha256":digest}),
                )?;
                if ticket.user_id != receipt.user_id || ticket.document.id != id {
                    return Err(ApiError::Unauthorized);
                }
                if ticket.stage == "completed" {
                    return request(
                        &session,
                        "/api/v1/desktop/meeting",
                        &json!({"operation":"complete","requestId":receipt.request_id,"documentId":id,"transcript":receipt.text,"transcriptComplete":true}),
                    );
                }
                let url = ticket
                    .upload_url
                    .ok_or_else(|| ApiError::Other("The upload ticket is unavailable.".into()))?;
                let parsed = reqwest::Url::parse(&url).map_err(|_| ApiError::Network)?;
                if parsed.scheme() != "https"
                    || !parsed
                        .host_str()
                        .unwrap_or_default()
                        .ends_with(".r2.cloudflarestorage.com")
                {
                    return Err(ApiError::Other(
                        "Invalid recording upload destination.".into(),
                    ));
                }
                let file = std::fs::File::open(&path).map_err(|_| ApiError::Network)?;
                let mut upload = client::cloud_client()?
                    .put(url)
                    .timeout(Duration::from_secs(600))
                    .header("Content-Type", "audio/wav")
                    .header("Content-Length", size)
                    .body(reqwest::blocking::Body::new(file));
                for (k, v) in ticket.upload_headers {
                    if k.eq_ignore_ascii_case("if-none-match")
                        || k.to_lowercase().starts_with("x-amz-")
                    {
                        upload = upload.header(k, v);
                    }
                }
                let response = upload.send().map_err(|_| ApiError::Network)?;
                if !response.status().is_success() && response.status().as_u16() != 412 {
                    return Err(ApiError::Other("Audio upload failed. The local recording is retained; retry when connected.".into()));
                }
                request(
                    &session,
                    "/api/v1/desktop/meeting",
                    &json!({"operation":"complete","requestId":receipt.request_id,"documentId":id,"transcript":receipt.text,"transcriptComplete":true}),
                )
            })();
            worker.send(Event::Meeting(MeetingEvent::Uploaded(id, result)));
        });
    }
    pub(crate) fn meeting_event(&mut self, event: MeetingEvent) {
        match event {
            MeetingEvent::Prepared(result) => match result {
                Err(e) => {
                    self.meeting.phase = MeetingPhase::Failed;
                    self.meeting.error = Some(e.message());
                }
                Ok(ticket) => {
                    let Some(session) = self.connection.session.as_ref() else {
                        return;
                    };
                    if session.user.id.as_ref() != Some(&ticket.user_id) {
                        return;
                    }
                    let Some(payload) = self.meeting_runtime.preparation.as_ref() else {
                        return;
                    };
                    let request_id = payload["requestId"].as_str().unwrap_or_default().to_owned();
                    let receipt = recording_receipt(
                        &ticket.document, request_id, ticket.user_id,
                        session.api_base_url.clone(), self.meeting.destination.clone(),
                    );
                    self.meeting_accept_prepared(ticket.document, receipt);
                }
            },
            MeetingEvent::LocalPrepared(result) => match result {
                Ok((root, document, receipt)) => {
                    self.meeting_runtime.root = Some(root);
                    self.show_library_home(&mut Tx::default());
                    self.meeting_accept_prepared(document, receipt);
                }
                Err(error) => {
                    self.meeting.phase = MeetingPhase::Failed;
                    self.meeting.error = Some(error.message());
                }
            },
            MeetingEvent::Key(id, result) => {
                if self.meeting.document_id.as_ref() != Some(&id) {
                    return;
                }
                self.meeting_runtime.key_busy = false;
                match result {
                    Err(e) => {
                        let message = e.message();
                        self.meeting.transcription_error = Some(message.clone());
                        if !self.meeting.phase.capturing() {
                            self.meeting.phase = MeetingPhase::Interrupted;
                            self.meeting.error = Some(message);
                        }
                    }
                    Ok(key) => {
                        if let Some(path) = self.meeting_runtime.audio()
                            && let Err(e) = self
                                .meeting_runtime
                                .helper()
                                .and_then(|c| c.transcribe(&path, &key.api_key, &key.model))
                        {
                            self.meeting.transcription_error = Some(e);
                        }
                    }
                }
            }
            MeetingEvent::Uploaded(id, result) => {
                if self.meeting.document_id.as_ref() != Some(&id) {
                    return;
                }
                self.meeting_runtime.upload_busy = false;
                match result {
                    Err(e) => {
                        self.meeting.phase = MeetingPhase::Interrupted;
                        self.meeting.error = Some(e.message());
                    }
                    Ok(ticket) => {
                        if self
                            .connection
                            .session
                            .as_ref()
                            .and_then(|s| s.user.id.as_ref())
                            != Some(&ticket.user_id)
                        {
                            return;
                        }
                        if let Some(r) = self.meeting_runtime.receipt.as_mut() {
                            r.uploaded = true;
                        }
                        let _ = self.meeting_runtime.checkpoint();
                        self.meeting.phase = MeetingPhase::Ready;
                        self.library.insert_document(ticket.document);
                        self.refresh();
                    }
                }
            }
            MeetingEvent::Analysis(id, result) => {
                if self.meeting.document_id.as_ref() != Some(&id) {
                    return;
                }
                self.meeting_runtime.analysis_busy = false;
                match result {
                    Err(e) => {
                        self.meeting.ai_error = Some(e.message());
                        self.meeting_runtime.analysis_dirty = true;
                        self.meeting_runtime.next_analysis =
                            Instant::now() + Duration::from_secs(15);
                    }
                    Ok(value) => {
                        let Ok(analysis) = serde_json::from_value::<Analysis>(value.clone()) else {
                            self.meeting.ai_working = false;
                            self.meeting.ai_error = Some("This meeting result could not be read. Your previous notes are retained.".into());
                            return;
                        };
                        if let Some(directory) = self.meeting_runtime.directory()
                            && let Ok(bytes) = serde_json::to_vec(&value)
                        {
                            let signature = hex(&Sha256::digest(&bytes));
                            if self.meeting_runtime.analysis_signature != signature
                                && private_directory(&directory)
                                    .and_then(|_| {
                                        write_private(&directory.join("analysis.json"), &bytes)
                                    })
                                    .is_ok()
                            {
                                self.meeting_runtime.analysis_signature = signature;
                            }
                        }
                        self.meeting.ai_working = value["pendingKind"].is_string();
                        self.meeting.ai_error = value["error"].as_str().map(str::to_owned);
                        self.meeting_apply_analysis(
                            &value,
                            &analysis,
                            self.meeting_runtime.receipt.is_none(),
                        );
                    }
                }
            }
            MeetingEvent::Notes(id, saving, result) => {
                if self.meeting.document_id.as_ref() != Some(&id) {
                    return;
                }
                self.meeting.notes_saving = false;
                match result {
                    Err(e) => self.meeting.notes_error = Some(e.message()),
                    Ok(notes) => {
                        if notes.document_id != id {
                            return;
                        }
                        if notes.updated_at < self.meeting_runtime.notes_version {
                            return;
                        }
                        if !saving
                            && self.meeting.notes_dirty()
                            && notes.text != self.meeting.saved_notes
                        {
                            self.meeting.notes_error=Some("Personal notes changed elsewhere. Your draft is retained. Copy your changes before reloading saved notes.".into());
                            return;
                        }
                        self.meeting_runtime.notes_version = notes.updated_at;
                        let dirty = self.meeting.notes_dirty();
                        if (saving || !dirty) && (!saving || self.meeting.notes.text == notes.text)
                        {
                            self.meeting.notes = rune::TextEdit::new(&notes.text);
                        }
                        self.meeting.saved_notes = notes.text;
                        self.meeting.notes_error = None;
                        self.meeting_persist_draft();
                    }
                }
            }
        }
    }
    fn meeting_capture_event(&mut self, event: CaptureEvent) {
        match event {
            CaptureEvent::Started {
                path: _,
                duration,
                microphone,
                system_audio,
            } => {
                self.meeting.phase = MeetingPhase::Recording;
                self.meeting.elapsed = duration;
                self.meeting.microphone = health(microphone, 0.0);
                self.meeting.system_audio = health(system_audio, 0.0);
                if self.meeting_runtime.stop_pending {
                    self.meeting.phase = MeetingPhase::Stopping;
                    if let Some(c) = self.meeting_runtime.capture.as_mut() {
                        let _ = c.stop();
                    }
                } else if self.is_local_library() {
                    if let (Some(id), Some(directory)) = (self.meeting.document_id.clone(), self.meeting_runtime.directory()) {
                        self.start_local_live(id, directory);
                    }
                } else {
                    self.meeting_get_key();
                }
            }
            CaptureEvent::Progress {
                duration,
                microphone,
                system_audio,
                mic_level,
                system_level,
            } => {
                self.meeting.elapsed = duration;
                self.meeting.microphone = health(microphone, mic_level);
                self.meeting.system_audio = health(system_audio, system_level);
            }
            CaptureEvent::Stopped {
                path: _,
                duration,
                interrupted,
            } => self.meeting_stopped(duration, interrupted),
            CaptureEvent::Recovered { path: _, duration } => self.meeting_stopped(duration, true),
            CaptureEvent::Transcript {
                text,
                turns,
                complete,
            } => {
                self.meeting.transcription_error = None;
                self.meeting.transcript_text = text.clone();
                self.meeting.transcript = map_turns(&turns);
                if let Some(r) = self.meeting_runtime.receipt.as_mut() {
                    r.text = text;
                    r.turns = turns;
                    r.complete = complete;
                }
                self.meeting_runtime.analysis_dirty = true;
                if complete {
                    let _ = self.meeting_runtime.checkpoint();
                    self.meeting_upload();
                }
            }
            CaptureEvent::TranscriptionError { message } => {
                self.meeting.transcription_error = Some(message.clone());
                if !self.meeting.phase.capturing() {
                    self.meeting.phase = MeetingPhase::Interrupted;
                    self.meeting.error = Some(message);
                }
            }
            CaptureEvent::Playback {
                position,
                duration,
                playing,
                level,
                seek_id,
            } => {
                // Packets already queued before a drag or its release must not
                // overwrite the optimistic position. The helper echoes the
                // latest applied seek on every subsequent playback packet.
                if seek_id != self.meeting.playback_seek_id {
                    return;
                }
                self.meeting.playback_position = position;
                self.meeting.duration = duration;
                self.meeting.playing = playing;
                self.meeting.playback_level = if playing && level.is_finite() {
                    level.clamp(0.0, 1.0) as f32
                } else { 0.0 };
                self.meeting.playback_loading = false;
            }
            CaptureEvent::Error { message } => {
                self.meeting.error = Some(message);
                self.meeting.playing = false;
                self.meeting.playback_loading = false;
                self.meeting_runtime.play_when_ready = false;
                if self.meeting.phase.capturing() {
                    if self.is_local_library()
                        && let Some(id) = self.meeting.document_id.as_deref()
                    {
                        self.stop_local_live(id, false);
                    }
                    self.meeting_notes_checkpoint();
                    self.meeting.phase = MeetingPhase::Interrupted;
                }
                self.meeting_runtime.capture.take();
            }
            CaptureEvent::Snapshot { .. } | CaptureEvent::Insights { .. } | CaptureEvent::ProcessingError { .. }
            | CaptureEvent::LiveTurn { .. } | CaptureEvent::LiveSpeechSnapshot { .. }
            | CaptureEvent::LiveSpeechFinished { .. } => {}
        }
    }
    fn meeting_stopped(&mut self, duration: f64, interrupted: bool) {
        self.meeting.duration = duration;
        self.meeting.elapsed = duration;
        if self.meeting.phase.capturing() { self.meeting_notes_checkpoint(); }
        self.meeting.playback_available = duration > 0.0;
        self.meeting.phase = if interrupted {
            MeetingPhase::Interrupted
        } else {
            MeetingPhase::Transcribing
        };
        if let Some(r) = self.meeting_runtime.receipt.as_mut() {
            r.stopped = true;
            r.duration = duration;
        }
        if self.is_local_library() {
            let audio_saved = duration > 0.0 && self.meeting_audio_path().is_some();
            if let Some(id) = self.meeting.document_id.as_deref() {
                self.stop_local_live(id, audio_saved);
            }
            self.meeting.playback_available = audio_saved;
            self.meeting.phase = if audio_saved { MeetingPhase::Ready } else { MeetingPhase::Interrupted };
            self.meeting.error = (!audio_saved).then(|| "No playable audio was saved.".into());
            if let Err(error) = self.meeting_runtime.checkpoint() {
                self.meeting.phase = MeetingPhase::Interrupted;
                self.meeting.error = Some(error);
            }
            return;
        }
        let _ = self.meeting_runtime.checkpoint();
        if interrupted {
            self.meeting.error =
                Some("Saved audio was recovered. Retry to finish its Soniox transcript.".into());
        }
        self.meeting_upload();
    }
    fn meeting_persist_draft(&mut self) {
        let value = json!({"draft":self.meeting.notes.text,"saved":self.meeting.saved_notes,"version":self.meeting_runtime.notes_version});
        let bytes = serde_json::to_vec(&value).unwrap_or_default();
        let signature = hex(&Sha256::digest(&bytes));
        if self.meeting_runtime.draft_signature == signature {
            return;
        }
        if let Some(directory) = self.meeting_runtime.directory() {
            if let Err(e) = private_directory(&directory) {
                self.meeting.notes_error = Some(e);
                return;
            }
            if let Err(e) = write_private(&directory.join("notes.json"), &bytes) {
                self.meeting.notes_error = Some(e);
                return;
            }
            self.meeting_runtime.last_draft = self.meeting.notes.text.clone();
            self.meeting_runtime.draft_signature = signature;
        }
    }
    pub(crate) fn meeting_shutdown(&mut self) {
        self.meeting_notes_checkpoint();
        self.meeting_notes = Default::default();
        if let Some(overlay) = self.meeting_overlay.as_mut() {
            let _ = overlay.drain();
            overlay.hide();
        }
        self.meeting_persist_draft();
        self.meeting_runtime.capture.take();
        let _ = self.meeting_runtime.checkpoint();
        self.meeting_runtime = Default::default();
        self.meeting = Default::default();
    }
    pub(crate) fn meeting_checkpoint(&mut self) {
        self.meeting_notes_checkpoint();
        self.meeting_persist_draft();
        let _ = self.meeting_runtime.checkpoint();
    }
    pub(crate) fn poll_meeting(&mut self, tx: &mut Tx) -> bool {
        if self.demo {
            return false;
        }
        let mut changed = self.poll_meeting_overlay();
        if self.library_available() && !self.connection.busy && !self.meeting_runtime.loaded_account {
            self.meeting_restore();
            changed = true;
        }
        let events = self
            .meeting_runtime
            .capture
            .as_ref()
            .map(|c| c.drain())
            .unwrap_or_default();
        for event in events {
            let playback = matches!(event, CaptureEvent::Playback { .. });
            let before = (
                self.meeting.playing,
                self.meeting.playback_loading,
                self.meeting.duration.to_bits(),
                self.meeting.playback_position.max(0.0) as u64,
            );
            self.meeting_capture_event(event);
            let after = (
                self.meeting.playing,
                self.meeting.playback_loading,
                self.meeting.duration.to_bits(),
                self.meeting.playback_position.max(0.0) as u64,
            );
            // Audio meters and the playhead paint through Live bindings. Only
            // a transport change or displayed second needs a document commit.
            changed |= !playback || before != after;
        }
        if self.meeting_runtime.analysis_dirty
            && !self.meeting_runtime.analysis_busy
            && Instant::now() >= self.meeting_runtime.next_analysis
        {
            self.meeting_send_analysis("ingest", false);
        } else if self.meeting.document_id.is_some()
            && !self.meeting_runtime.analysis_busy
            && Instant::now() >= self.meeting_runtime.next_analysis
        {
            self.meeting_send_analysis("state", false);
        }
        if self.meeting_runtime.last_draft != self.meeting.notes.text {
            if self.meeting_runtime.pending_draft != self.meeting.notes.text {
                self.meeting_runtime.pending_draft = self.meeting.notes.text.clone();
                self.meeting_runtime.draft_due = Some(Instant::now() + Duration::from_millis(350));
            } else if self
                .meeting_runtime
                .draft_due
                .is_some_and(|due| Instant::now() >= due)
            {
                self.meeting_persist_draft();
                self.meeting_runtime.draft_due = None;
            }
            tx.wake_after(Duration::from_millis(350));
        }
        if self.meeting_runtime.play_when_ready {
            if self.meeting_audio_path().is_some() {
                self.meeting_runtime.play_when_ready = false;
                self.meeting_toggle_playback();
                changed = true;
            } else if !self.meeting_runtime.download_requested
                && let Some(id) = self.meeting.document_id.clone()
                && self.originals.entries.contains_key(&id)
            {
                self.request_original(id, false, None, tx);
                self.meeting_runtime.download_requested = true;
            }
        }
        if let Some(id) = &self.meeting.document_id {
            if self.meeting_runtime.play_when_ready
                && let Some(error) = self
                    .originals
                    .entries
                    .get(id)
                    .and_then(|entry| entry.error.clone())
            {
                self.meeting.error = Some(error);
                self.meeting.playback_loading = false;
                self.meeting_runtime.play_when_ready = false;
                self.meeting_runtime.download_requested = false;
                changed = true;
            }
            if let Some(document) = self.library.documents.iter().find(|d| &d.id == id) {
                if self.meeting.title != document.title {
                    self.meeting.title = document.title.clone();
                    changed = true;
                }
                if let Some(workspace) = document
                    .workspace_id
                    .as_ref()
                    .and_then(|wid| self.library.workspaces.iter().find(|w| &w.id == wid))
                    && self.meeting.destination != workspace.name
                {
                    self.meeting.destination = workspace.name.clone();
                    changed = true;
                }
            }
            if self.originals.entries.contains_key(id) {
                self.meeting.playback_available = true;
            }
            if self.meeting.transcript_text.is_empty()
                && self.reader.selected.as_ref() == Some(id)
                && let Some(source) = &self.reader.source
            {
                self.meeting.transcript_text = source.clone();
            }
        }
        if self.recording_document_visible()
            && self.reader.selected != self.meeting.document_id
            && !self.meeting.phase.capturing() && !self.meeting.phase.working()
            && let Some(id) = self.reader.selected.clone()
        {
            self.meeting_select(&id);
            changed = true;
        }
        if self.meeting_runtime.capture.is_some() || self.meeting.document_id.is_some() {
            tx.wake_after(Duration::from_millis(
                if self.meeting.phase.capturing() || self.meeting.playing {
                    100
                } else {
                    500
                },
            ));
        }
        changed
    }
    fn meeting_restore(&mut self) {
        self.meeting_runtime.loaded_account = true;
        let local = self.is_local_library();
        let directory = if let Some(cache) = &self.local_library {
            cache.access(&|| true, |store| local_recording_root(store)).ok().flatten()
        } else {
            self.connection.session.as_ref().and_then(|session| root(session).ok())
        };
        let Some(directory) = directory else {
            return;
        };
        self.meeting_runtime.root = Some(directory.clone());
        let mut receipts: Vec<_> = std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                // Saved transcripts load in the reader. Startup only needs to
                // locate unfinished local captures.
                let receipt = if let Some(cache) = &self.local_library {
                    read_recording_receipt(&path, &cache.user, &cache.api)
                } else {
                    self.meeting_read_receipt(&path)
                }?;
                Some((path, receipt))
            })
            .filter(|(_, r)| {
                if local {
                    !r.stopped && self.library.document(&r.document_id).is_some_and(|doc| doc.trashed_at.is_none())
                } else {
                    !r.uploaded
                }
            })
            .collect();
        receipts.sort_by_key(|(p, _)| {
            std::fs::metadata(p.join("receipt.json"))
                .and_then(|m| m.modified())
                .ok()
        });
        if let Some((path, receipt)) = receipts.pop() {
            self.meeting_load_receipt(receipt);
            if !self.meeting_runtime.receipt.as_ref().unwrap().stopped
                && let Ok(helper) = self.meeting_runtime.helper()
            {
                let _ = helper.recover(&path);
            }
        }
    }
    fn meeting_read_receipt(&self, directory: &Path) -> Option<Receipt> {
        if let Some(cache) = &self.local_library {
            read_scoped_receipt(directory, &cache.user, &cache.api)
        } else {
            read_receipt(directory, self.connection.session.as_ref()?)
        }
    }

    fn meeting_load_receipt(&mut self, mut receipt: Receipt) {
        let local_audio = self.is_local_library().then(|| {
            receipt.duration > 0.0 && self.meeting_runtime.root.as_ref()
                .map(|root| root.join(&receipt.document_id).join("audio.wav"))
                .is_some_and(|path| path.is_file() && !path.is_symlink())
        });
        self.meeting = crate::meeting_view::MeetingView {
            widget_dismissed: receipt.widget_dismissed,
            document_id: Some(receipt.document_id.clone()),
            title: receipt.title.clone(),
            destination: receipt.destination.clone(),
            phase: if receipt.uploaded || (receipt.stopped && local_audio == Some(true)) {
                MeetingPhase::Ready
            } else {
                MeetingPhase::Interrupted
            },
            elapsed: receipt.duration,
            duration: receipt.duration,
            transcript: map_turns(&receipt.turns),
            transcript_text: receipt.text.clone(),
            playback_available: local_audio.unwrap_or(true),
            ..Default::default()
        };
        if let Some(cache) = &self.local_library {
            if receipt.complete && let Some(root) = &self.meeting_runtime.root {
                crate::meeting_processing::ensure_indexed(cache, &receipt.document_id, &root.join(&receipt.document_id));
            }
            // The transcript has its own receipt and can exceed the capture
            // checkpoint's size limit.
            receipt.turns.clear();
            receipt.text.clear();
        }
        self.meeting_runtime.receipt = Some(receipt);
        self.meeting_restore_draft();
    }
    fn meeting_restore_draft(&mut self) {
        if let Some(dir) = self.meeting_runtime.directory() {
            if self.is_local_library() {
                self.restore_local_insights(&dir);
            } else if let Some(value) = read_json(&dir.join("analysis.json"), 1024 * 1024)
                && let Ok(analysis) = serde_json::from_value::<Analysis>(value.clone())
            {
                self.meeting_apply_analysis(&value, &analysis, self.meeting.transcript.is_empty());
            }
            if let Some(v) = read_json(&dir.join("notes.json"), 256 * 1024) {
                self.meeting.notes = rune::TextEdit::new(v["draft"].as_str().unwrap_or_default());
                self.meeting.saved_notes = v["saved"].as_str().unwrap_or_default().into();
                self.meeting_runtime.notes_version = v["version"].as_i64().unwrap_or_default();
            }
        }
    }

    fn meeting_apply_analysis(&mut self, value: &Value, analysis: &Analysis, use_transcript: bool) {
        self.meeting.live_note = analysis
            .notes
            .live_note
            .as_ref()
            .map(|note| cloud_reader_note(note, &analysis.turns));
        self.meeting.final_note = analysis
            .notes
            .final_note
            .as_ref()
            .map(|note| cloud_reader_note(note, &analysis.turns));
        self.meeting_runtime.live_stale = value["liveStale"].as_bool().unwrap_or(false);
        self.meeting_runtime.final_stale = value["finalStale"].as_bool().unwrap_or(false);
        self.meeting.ai_stale = if self.meeting.final_insights() {
            self.meeting_runtime.final_stale
        } else {
            self.meeting_runtime.live_stale
        };
        if use_transcript {
            self.meeting.transcript = map_turns(&analysis.turns);
            self.meeting.transcript_text = analysis
                .turns
                .iter()
                .map(|turn| turn.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
        }
    }

    pub(crate) fn meeting_select(&mut self, id: &str) {
        if self.demo {
            return;
        }
        if self.meeting.document_id.as_deref() == Some(id) {
            return;
        }
        if self.meeting.phase.capturing() || self.meeting.phase.working() {
            return;
        }
        let Some(document) = self
            .library
            .documents
            .iter()
            .find(|d| d.id == id && d.kind == "audio_recording")
            .cloned()
        else {
            return;
        };
        if self.meeting.notes_dirty() {
            self.meeting_persist_draft();
        }
        if self.is_local_library() && !self.meeting_runtime.loaded_account {
            self.meeting_restore();
            if self.meeting.document_id.as_deref() == Some(id) || self.meeting_runtime.capture.is_some() {
                return;
            }
        }
        let receipt = self.meeting_runtime.root.as_ref().and_then(|root| self.meeting_read_receipt(&root.join(id)));
        self.meeting_runtime.capture.take();
        let root = self.meeting_runtime.root.take();
        let loaded_account = self.meeting_runtime.loaded_account;
        self.meeting_runtime = MeetingRuntime {
            root,
            loaded_account,
            review_id: Some(id.into()),
            ..Default::default()
        };
        if let Some(receipt) = receipt {
            self.meeting_load_receipt(receipt);
        } else {
            self.meeting = crate::meeting_view::MeetingView {
                document_id: Some(id.into()),
                title: document.title,
                phase: MeetingPhase::Ready,
                playback_available: !self.is_local_library(),
                ..Default::default()
            };
            self.meeting_restore_draft();
        }
        self.meeting_read_notes();
        self.meeting_send_analysis("state", false);
    }
}
fn read_receipt(directory: &Path, session: &Session) -> Option<Receipt> {
    read_scoped_receipt(directory, session.user.id.as_deref()?, &session.api_base_url)
}

fn read_scoped_receipt(directory: &Path, user_id: &str, api: &str) -> Option<Receipt> {
    let mut r = read_recording_receipt(directory, user_id, api)?;
    // The helper checkpoints final tokens independently from the UI process.
    let limit = if api.is_empty() { 16 } else { 8 } * 1024 * 1024;
    if let Some(saved) = read_json(&directory.join("transcript.json"), limit)
        && let Ok(transcript) = serde_json::from_value::<Transcript>(saved)
    {
        r.turns = transcript.turns;
        r.text = transcript.text;
        r.complete = transcript.complete;
    }
    Some(r)
}

fn read_recording_receipt(directory: &Path, user_id: &str, api: &str) -> Option<Receipt> {
    if directory.is_symlink() {
        return None;
    }
    let path = directory.join("receipt.json");
    if path.is_symlink() || std::fs::metadata(&path).ok()?.len() > 1024 * 1024 {
        return None;
    }
    let r: Receipt = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if r.user_id != user_id
        || r.api != api
        || !r.document_id.bytes().all(|b| b.is_ascii_alphanumeric())
        || directory.file_name()?.to_str()? != r.document_id
    {
        return None;
    }
    Some(r)
}
pub(crate) fn read_json(path: &Path, max: u64) -> Option<Value> {
    if path.is_symlink() || std::fs::metadata(path).ok()?.len() > max {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
fn health(label: String, level: f64) -> SourceHealth {
    let lower = label.to_lowercase();
    SourceHealth {
        available: !(lower.contains("unavailable")
            || lower.contains("denied")
            || lower.contains("stopped")
            || lower.contains("failed")
            || lower.contains("pending")),
        label,
        level: if level.is_finite() {
            level.clamp(0.0, 1.0) as f32
        } else {
            0.0
        },
    }
}
fn map_turns(turns: &[TranscriptTurn]) -> Vec<crate::meeting_view::TranscriptTurn> {
    turns
        .iter()
        .map(|t| crate::meeting_view::TranscriptTurn {
            id: t.id.clone(),
            speaker: t.speaker.clone(),
            start_seconds: t.start,
            text: t.text.clone(),
        })
        .collect()
}
fn cloud_reader_note(source: &Note, turns: &[TranscriptTurn]) -> MeetingNote {
    let mut note = source.reader_note(turns);
    let annotated: std::collections::HashSet<_> = source
        .sections
        .iter()
        .flat_map(|section| &section.paragraphs)
        .filter(|paragraph| paragraph.annotation.is_some())
        .map(|paragraph| paragraph.id.as_str())
        .collect();
    // Match Kanopy's presentation budget without rejecting valid model prose.
    let mut labels = note
        .sections
        .iter()
        .flat_map(|s| &s.points)
        .filter(|point| annotated.contains(point.id.as_str()))
        .filter_map(|p| {
            p.kind.as_ref().map(|kind| {
                (
                    p.id.clone(),
                    kind != "key_point",
                    p.evidence
                        .iter()
                        .filter_map(|e| e.start_seconds)
                        .fold(0.0, f64::max),
                )
            })
        })
        .collect::<Vec<_>>();
    labels.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.total_cmp(&a.2)));
    let visible: std::collections::HashSet<_> = labels.into_iter().take(4).map(|v| v.0).collect();
    for point in note.sections.iter_mut().flat_map(|s| &mut s.points) {
        if !visible.contains(&point.id) {
            point.kind = None;
        }
    }
    note
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use crate::meeting_view::MeetingSection;
    #[test]
    fn seeking_keeps_the_dropped_position_until_a_current_helper_receipt_arrives() {
        let mut state = State::default();
        state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
        state.meeting.playing = true;
        state.meeting.playback_position = 100.0;
        state.meeting_seek(400.0);
        state.meeting_capture_event(CaptureEvent::Playback {
            position: 100.05, duration: 535.0, playing: true, level: 0.2,
            seek_id: 0,
        });
        assert_eq!(state.meeting.playback_position, 400.0, "a queued pre-seek packet must not pull the thumb back");
        let first_seek = state.meeting.playback_seek_id;
        state.meeting_seek(300.0);
        state.meeting_capture_event(CaptureEvent::Playback {
            position: 400.0, duration: 535.0, playing: true, level: 0.2, seek_id: first_seek,
        });
        assert_eq!(state.meeting.playback_position, 300.0, "a previous drag sample is stale too");
        state.meeting_capture_event(CaptureEvent::Playback {
            position: 300.025, duration: 535.0, playing: true, level: 0.2,
            seek_id: state.meeting.playback_seek_id,
        });
        assert_eq!(state.meeting.playback_position, 300.025);
        assert!(state.meeting.playing);
        state.meeting.recorder_motion.timeline([0.0, 0.0, 200.0, 28.0]);
        state.meeting.recorder_motion.playback(1.0, state.meeting.playback_position, 535.0, true);
        assert!((state.meeting.recorder_motion.progress.get()[2] - 200.0 * 300.025 / 535.0).abs() < 0.01);
    }
    use super::*;
    fn live_section_note_state() -> (State, crate::Cache) {
        let mut state=State::default();
        let session=Session {access_token:"fixture-only-no-network".into(),api_base_url:"https://meeting-boundary-tests.convex.site".into(),user:client::User {id:Some(format!("boundary-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())),..Default::default()}};
        let cache=crate::Cache::for_session(&session).unwrap();
        state.connection.session=Some(session);
        state.meeting.document_id=Some("boundary-recording".into());
        state.meeting.phase=MeetingPhase::Recording;
        state.meeting.elapsed=12.0;
        state.meeting.live_note=Some(MeetingNote {title:"Capture boundary".into(),sections:vec![MeetingSection {id:"section-live".into(),heading:"Current section".into(),start_seconds:Some(0.0),..Default::default()}]});
        state.meeting_notes.document=Some("boundary-recording".into());
        state.meeting_note_select("section-live".into());
        (state,cache)
    }
    #[test]
    fn final_capture_event_stamps_the_last_uncheckpointed_note_keystrokes() {
        for interrupted in [false,true] {
            let (mut state,cache)=live_section_note_state();
            // No UI poll/checkpoint occurs between typing and the helper's
            // final duration. This is the last interval before recording stops.
            state.meeting_notes.draft=rune::TextEdit::new("Typed immediately before Stop");
            state.meeting_capture_event(CaptureEvent::Stopped {path:PathBuf::new(),duration:12.875,interrupted});
            state.meeting.playback_position=0.0;
            state.meeting_note_keep();
            let journal=cache.access(&||true,|s|s.read_annotation_journal("boundary-recording")).unwrap().unwrap();
            assert_eq!(journal.items[0].notes[0].media_time_ms,Some(12875));
            assert_eq!(journal.pending[0].write.pending_save.as_ref().unwrap().text,"Typed immediately before Stop");
            cache.erase().unwrap();
        }
    }
    #[test]
    fn capture_error_preserves_the_last_note_keystrokes_with_capture_time() {
        let (mut state,cache)=live_section_note_state();
        state.meeting.elapsed=14.25;
        state.meeting_notes.draft=rune::TextEdit::new("Typed before capture failed");
        state.meeting_capture_event(CaptureEvent::Error {message:"Fixture capture interruption".into()});
        assert_eq!(state.meeting.phase,MeetingPhase::Interrupted);
        state.meeting.playback_position=0.0;
        state.meeting_note_keep();
        let journal=cache.access(&||true,|s|s.read_annotation_journal("boundary-recording")).unwrap().unwrap();
        assert_eq!(journal.items[0].notes[0].media_time_ms,Some(14250));
        assert_eq!(journal.items[0].notes[0].text,"Typed before capture failed");
        cache.erase().unwrap();
    }
    #[test]
    fn notes_checkpoint_persists_new_baseline_even_when_text_is_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = State::default();
        state.meeting_runtime.root = Some(std::fs::canonicalize(directory.path()).unwrap());
        state.meeting_runtime.review_id = Some("recording".into());
        state.meeting.notes = rune::TextEdit::new("My draft");
        state.meeting_persist_draft();
        state.meeting.saved_notes = "My draft".into();
        state.meeting_runtime.notes_version = 42;
        state.meeting_persist_draft();
        let saved = read_json(
            &state
                .meeting_runtime
                .directory()
                .unwrap()
                .join("notes.json"),
            10000,
        )
        .unwrap();
        assert_eq!(saved["version"], 42);
        assert_eq!(saved["saved"], "My draft");
    }
    #[test]
    fn old_notes_reads_cannot_regress_an_acknowledged_save() {
        let mut state = State::default();
        state.meeting.document_id = Some("recording".into());
        state.meeting.notes = rune::TextEdit::new("New");
        state.meeting.saved_notes = "New".into();
        state.meeting_runtime.notes_version = 10;
        state.meeting_event(MeetingEvent::Notes(
            "recording".into(),
            false,
            Ok(Notes {
                document_id: "recording".into(),
                text: "Old".into(),
                updated_at: 5,
            }),
        ));
        assert_eq!(state.meeting.notes.text, "New");
        assert_eq!(state.meeting_runtime.notes_version, 10);
    }
    #[test]
    fn reselecting_a_loaded_recording_preserves_its_session_and_draft() {
        for phase in [MeetingPhase::Recording, MeetingPhase::Ready] {
            let mut state = State::default();
            state.meeting.document_id = Some("same".into());
            state.meeting.phase = phase;
            state.meeting.elapsed = 42.0;
            state.meeting.notes = rune::TextEdit::new("Unfinished note");
            state.meeting_select("same");
            assert_eq!(state.meeting.phase, phase);
            assert_eq!(state.meeting.elapsed, 42.0);
            assert_eq!(state.meeting.notes.text, "Unfinished note");
        }
    }
    #[test]
    fn a_selected_recording_waits_for_active_capture_then_loads_without_reselection() {
        for phase in [MeetingPhase::Preparing, MeetingPhase::Recording,
            MeetingPhase::Stopping, MeetingPhase::Uploading, MeetingPhase::Transcribing]
        {
            let mut state = State::default();
            state.shell.library_view = crate::layout::LibraryView::List;
            state.library.documents.push(Document {
                id: "next".into(), kind: "audio_recording".into(), ..Default::default()
            });
            state.meeting.document_id = Some("active".into());
            state.meeting.phase = phase;
            state.reader.selected = Some("next".into());
            let mut runtime = rune::Runtime::new(state, |_, _| rune::el(),
                (1120.0, 760.0), rune::Env::new(false, 1.0));
            runtime.update(|s, tx| { s.poll_meeting(tx); });
            assert_eq!(runtime.state.meeting.document_id.as_deref(), Some("active"));
            assert_eq!(runtime.state.meeting.phase, phase);
            runtime.update(|s, tx| {
                s.meeting.phase = MeetingPhase::Ready;
                s.poll_meeting(tx);
            });
            assert_eq!(runtime.state.meeting.document_id.as_deref(), Some("next"));
            assert!(runtime.state.recording_document_selected());
        }
    }
    #[test]
    fn switching_recordings_resets_per_document_network_locks() {
        let mut state = State::default();
        state.meeting.document_id = Some("old".into());
        state.meeting.phase = MeetingPhase::Interrupted;
        state.meeting_runtime.key_busy = true;
        state.meeting_runtime.upload_busy = true;
        state.meeting_runtime.final_stale = true;
        state.library.documents.push(Document {
            id: "next".into(),
            kind: "audio_recording".into(),
            ..Default::default()
        });
        state.meeting_select("next");
        assert!(!state.meeting_runtime.key_busy);
        assert!(!state.meeting_runtime.upload_busy);
        assert!(!state.meeting_runtime.final_stale);
    }
    #[test]
    fn saved_audio_key_failure_returns_to_an_actionable_retry_state() {
        let mut state = State::default();
        state.meeting.document_id = Some("recording".into());
        state.meeting.phase = MeetingPhase::Transcribing;
        state.meeting_runtime.key_busy = true;
        state.meeting_event(MeetingEvent::Key(
            "recording".into(),
            Err(ApiError::Network),
        ));
        assert_eq!(state.meeting.phase, MeetingPhase::Interrupted);
        assert!(state.meeting.error.is_some());
        assert!(!state.meeting_runtime.key_busy);
    }
    #[test]
    fn helper_failure_clears_playback_loading_and_playing() {
        let mut state = State::default();
        state.meeting.playing = true;
        state.meeting.playback_loading = true;
        state.meeting_capture_event(CaptureEvent::Error {
            message: "Helper interrupted".into(),
        });
        assert!(!state.meeting.playing);
        assert!(!state.meeting.playback_loading);
    }
    #[test]
    fn stop_is_independent_of_library_and_cloud_work() {
        let mut state = State::default();
        state.connection.busy = true;
        state.sync.syncing = true;
        state.meeting.phase = MeetingPhase::Recording;
        state.meeting_runtime.upload_busy = true;
        state.meeting_stop();
        assert!(state.meeting_runtime.stop_pending);
        assert_eq!(state.meeting.phase, MeetingPhase::Stopping);
    }
    #[test]
    fn preparing_accepts_stop_without_starting_a_helper() {
        let mut state = State::default();
        state.meeting.phase = MeetingPhase::Preparing;
        state.meeting_stop();
        assert!(state.meeting_runtime.stop_pending);
        assert!(state.meeting_runtime.capture.is_none());
    }
    #[test]
    fn health_does_not_hide_failed_source() {
        assert!(!health("Mac audio unavailable".into(), 0.8).available);
        assert!(health("Microphone connected".into(), 0.2).available);
    }
    #[test]
    fn local_receipts_cannot_cross_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let path = std::fs::canonicalize(dir.path())
            .unwrap()
            .join("document123");
        private_directory(&path).unwrap();
        let receipt = Receipt {
            request_id: "request".into(),
            document_id: "document123".into(),
            user_id: "one".into(),
            api: "https://test.convex.site".into(),
            title: "Meeting".into(),
            destination: "Work".into(),
            duration: 1.0,
            stopped: true,
            uploaded: false,
            complete: false,
            widget_dismissed: false,
            text: String::new(),
            turns: vec![],
        };
        write_private(
            &path.join("receipt.json"),
            &serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        let mut session = Session {
            access_token: String::new(),
            api_base_url: receipt.api.clone(),
            user: client::User {
                id: Some("two".into()),
                ..Default::default()
            },
        };
        assert!(read_receipt(&path, &session).is_none());
        session.user.id = Some("one".into());
        assert!(read_receipt(&path, &session).is_some());
    }

    #[test]
    #[ignore = "requires a synthetic recorder with a speech fixture and Apple Intelligence"]
    fn local_recording_publishes_evidence_cited_cards_before_stop() {
        use crate::meeting_processing::{Action, Engine};
        assert!(std::env::var_os("SAVIT_SYNTHETIC_AUDIO").is_some());
        let directory = tempfile::tempdir().unwrap();
        let cache = crate::Cache::local_at(directory.path().to_owned());
        let wait = |state: &mut State, ready: &dyn Fn(&State) -> bool| {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(60) {
                crate::poll(state, started.elapsed().as_secs_f64(), &mut Tx::default());
                if ready(state) { return; }
                std::thread::sleep(Duration::from_millis(15));
            }
            panic!("Recording did not reach the expected state: {:?} {:?} {:?}",
                state.meeting.phase, state.meeting.error, state.meeting.ai_error);
        };
        let open = || {
            let mut state = State::default();
            state.open_local_library(cache.clone());
            wait(&mut state, &State::can_import_files);
            assert!(state.connection.session.is_none());
            state
        };
        let mut state = open();
        crate::commands::Command::NewRecording.run(&mut state, &mut Tx::default());
        wait(&mut state, &|s| {
            s.meeting.phase == MeetingPhase::Recording
                && s.meeting.live_note.as_ref().is_some_and(|n| !n.sections.is_empty())
        });
        let id = state.meeting.document_id.clone().unwrap();
        let audio = state.meeting_audio_path().unwrap();
        assert!(state.meeting.transcript.is_empty());
        assert!(state.meeting.displayed_note().unwrap().sections.iter().any(|section| {
            section.points.iter().any(|point| {
                point.kind.is_some() && point.evidence.iter().any(|item|
                    item.start_seconds.is_some_and(|time| time <= state.meeting.elapsed)
                        && item.quote.contains("Thursday")
                )
            })
        }));
        let captured_bytes = std::fs::metadata(&audio).unwrap().len();
        assert!(captured_bytes > 44);
        let live_id = state.meeting.live_note.as_ref().unwrap().sections[0].id.clone();
        let live_file = audio.parent().unwrap().join("live-insights.json");
        let snapshot = read_json(&live_file, 16 * 1024 * 1024).unwrap();
        assert_eq!(
            snapshot["published"]["formatVersion"],
            crate::meeting_format::FORMAT_VERSION,
        );
        assert_eq!(snapshot["published"]["liveNote"]["sections"][0]["id"], live_id);
        state.meeting_stop();
        wait(&mut state, &|s| s.meeting.phase == MeetingPhase::Ready
            && !s.meeting_processing.live.contains_key(&id));
        assert!(state.meeting.ai_error.is_none(), "{:?}", state.meeting.ai_error);
        assert!(state.meeting.transcript_text.contains("Thursday"));
        assert!(state.meeting.playback_available);
        assert!(std::fs::metadata(&audio).unwrap().len() >= captured_bytes);
        assert!(cache.access(&|| true, |store| store.search_source("Thursday", None, false, 10))
            .unwrap().unwrap().contains(&id));
        state.start_meeting_processing(Action::Insights(Engine::OnDevice));
        wait(&mut state, &|s| s.meeting_processing.job.is_none());
        assert!(state.meeting.final_note.as_ref().is_some_and(|n| !n.sections.is_empty()),
            "{:?}", state.meeting_processing.error);
        state.meeting_checkpoint();
        drop(state);

        let mut reopened = open();
        reopened.select(id);
        assert!(reopened.meeting.live_note.as_ref().unwrap().sections.iter()
            .any(|section| section.id == live_id));
        assert!(reopened.meeting.final_note.as_ref().is_some_and(|n| !n.sections.is_empty()));
        assert!(reopened.meeting.transcript_text.contains("Thursday"));
    }

    #[test]
    #[ignore = "requires SAVIT_RECORDER_HELPER pointing to the synthetic native helper"]
    fn signed_out_recorder_captures_plays_and_recovers_without_network() {
        assert!(std::env::var_os("SAVIT_RECORDER_HELPER").is_some());
        let root = tempfile::tempdir().unwrap();
        let cache = crate::Cache::local_at(root.path().into());
        let wait = |state: &mut State, ready: &dyn Fn(&State) -> bool| {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                crate::poll(state, start.elapsed().as_secs_f64(), &mut Tx::default());
                if ready(state) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            panic!("Recording did not complete: {:?} {:?}", state.meeting.phase, state.meeting.error);
        };
        let open = || {
            let mut state = State::default();
            state.appearance.set_live_insights(false);
            state.open_local_library(cache.clone());
            wait(&mut state, &State::can_import_files);
            assert!(state.connection.session.is_none());
            state
        };
        let mut state = open();
        let mut tx = Tx::default();
        let workspace = "local-recording-workspace";
        state.write_organization_operation(crate::organization::Operation::WorkspaceCreate {
            name: "Interviews".into(), request_id: workspace.into(),
        }, &mut tx);
        wait(&mut state, &|state| state.library.workspace.as_deref() == Some(workspace));
        let record = crate::commands::Command::NewRecording;
        assert!(record.enabled(&state));
        record.run(&mut state, &mut tx);
        wait(&mut state, &|state| state.meeting.phase == MeetingPhase::Recording && state.meeting.elapsed > 1.0);
        assert!(state.meeting_processing.live.is_empty());
        let id = state.meeting.document_id.clone().unwrap();
        assert_eq!(state.library.document(&id).unwrap().workspace_id.as_deref(), Some(workspace));
        assert_eq!(state.meeting.destination, "Interviews");
        assert!(state.meeting_runtime.directory().unwrap().join("receipt.json").is_file());
        state.change_trash(&id, true, &mut tx);
        assert!(state.library.document(&id).unwrap().trashed_at.is_none());
        state.meeting_stop();
        wait(&mut state, &|state| state.meeting.phase == MeetingPhase::Ready);
        let wav = state.meeting_audio_path().unwrap();
        assert_eq!(&std::fs::read(&wav).unwrap()[..4], b"RIFF");
        state.meeting.notes = rune::TextEdit::new("Local notes");
        state.meeting_save_notes();
        assert!(state.meeting.notes_error.is_none());
        drop(state);

        let mut reopened = open();
        assert_eq!(reopened.library.document(&id).unwrap().workspace_id.as_deref(), Some(workspace));
        reopened.meeting_select(&id);
        assert_eq!(reopened.meeting.phase, MeetingPhase::Ready);
        assert_eq!(reopened.meeting.saved_notes, "Local notes");
        assert_eq!(reopened.meeting_audio_path(), Some(wav));
        reopened.meeting_toggle_playback();
        wait(&mut reopened, &|state| state.meeting.playing && state.meeting.playback_position > 0.0);
        reopened.meeting_toggle_playback();
        assert!(!reopened.meeting.playing);

        record.run(&mut reopened, &mut tx);
        wait(&mut reopened, &|state| state.meeting.phase == MeetingPhase::Recording && state.meeting.elapsed > 0.5);
        let interrupted = reopened.meeting.document_id.clone().unwrap();
        reopened.meeting_shutdown();
        drop(reopened);
        let mut recovered = open();
        wait(&mut recovered, &|state| state.meeting.phase == MeetingPhase::Ready && state.meeting.document_id.as_ref() == Some(&interrupted));
        assert!(recovered.meeting.playback_available);
    }

    #[test]
    #[ignore = "requires Apple Speech, Apple Intelligence and SAVIT_TEST_MEETING_AUDIO"]
    fn saved_local_meeting_can_be_processed_searched_and_reopened_without_a_session() {
        use crate::meeting_processing::{Action, Engine, SpeechEngine};
        let root = tempfile::tempdir().unwrap();
        let cache = crate::Cache::local_at(root.path().into());
        let id = "recordingtest123";
        let mut tx = Tx::default();
        let wait = |state: &mut State, condition: &dyn Fn(&State) -> bool| {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(90) {
                crate::poll(state, started.elapsed().as_secs_f64(), &mut Tx::default());
                if condition(state) { return; }
                std::thread::sleep(Duration::from_millis(15));
            }
            panic!("Local processing timed out");
        };
        let open = || {
            let mut state = State::default();
            state.open_local_library(cache.clone());
            wait(&mut state, &State::can_import_files);
            assert!(state.connection.session.is_none());
            state
        };
        let mut state = open();
        let document = Document {
            id: id.into(),
            title: "Recording QA".into(),
            source_key: format!("local-recording:{id}"),
            sidecar_revision: "local".into(),
            workspace_id: state.capture_workspace(),
            kind: "audio_recording".into(),
            ..Default::default()
        };
        let mut receipt = recording_receipt(&document, id.into(), cache.user.clone(), cache.api.clone(), "Personal".into());
        receipt.stopped = true;
        receipt.duration = 8.1;
        let fixture = std::env::var_os("SAVIT_TEST_MEETING_AUDIO").unwrap();
        let directory = cache.access(&|| true, |store| {
            let directory = local_recording_root(store)?.join(id);
            private_directory(&directory)?;
            write_private(&directory.join("receipt.json"), &serde_json::to_vec(&receipt).unwrap())?;
            std::fs::copy(&fixture, directory.join("audio.wav")).unwrap();
            store.upsert_documents(std::slice::from_ref(&document))?;
            Ok(directory)
        }).unwrap().unwrap();
        let original_audio = std::fs::read(directory.join("audio.wav")).unwrap();
        let speech = if std::env::var_os("SAVIT_TEST_FLUID_SPEECH").is_some() {
            assert!(crate::fluid_speech::installed());
            SpeechEngine::Fluid
        } else {
            SpeechEngine::Apple
        };
        state.library.insert_document(document);
        state.select(id.into());
        assert!(state.meeting.playback_available);
        state.meeting.notes = rune::TextEdit::new("My local QA note");
        state.meeting_save_notes();
        for action in [Action::Transcribe(speech), Action::Insights(Engine::OnDevice)] {
            state.start_meeting_processing(action);
            assert!(state.meeting_processing.job.is_some());
            wait(&mut state, &|state| state.meeting_processing.job.is_none());
            assert!(state.meeting_processing.error.is_none(), "{:?}", state.meeting_processing.error);
        }
        assert!(state.meeting.transcript_text.contains("Thursday"));
        assert!(state.meeting.final_note.as_ref().unwrap().sections.iter().any(|section|
            section.points.iter().any(|point| point.evidence.iter().any(|item| item.start_seconds.is_some()))));
        state.meeting_checkpoint();
        drop(state);

        let mut reopened = open();
        reopened.select(id.into());
        assert!(reopened.meeting.transcript_text.contains("Thursday"));
        assert!(reopened.meeting.displayed_note().is_some());
        assert_eq!(reopened.meeting.saved_notes, "My local QA note");
        assert_eq!(std::fs::read(directory.join("audio.wav")).unwrap(), original_audio);
        cache.access(&|| true, |store| {
            assert!(store.search_source("Thursday", None, false, 10)?.contains(&id.into()));
            Ok(())
        }).unwrap();
        reopened.meeting_seek(2.2);
        reopened.change_trash(id, true, &mut tx);
    }

    #[test]
    fn dismissed_recovery_notice_survives_receipt_reload_without_removing_audio_or_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("recovered123");
        private_directory(&path).unwrap();
        let audio = b"Saved audio must remain untouched";
        write_private(&path.join("audio.wav"), audio).unwrap();
        let session = Session {
            access_token: "test-only".into(), api_base_url: "https://test.convex.site".into(),
            user: client::User { id: Some("one".into()), ..Default::default() },
        };
        let receipt = Receipt {
            request_id: "request".into(), document_id: "recovered123".into(),
            user_id: "one".into(), api: session.api_base_url.clone(),
            title: "Recovered meeting".into(), destination: "Personal".into(),
            duration: 14.0, stopped: true, uploaded: false, complete: false,
            widget_dismissed: false, text: "Preserved transcript".into(), turns: vec![],
        };
        let mut state = State::default();
        state.meeting_runtime.root = Some(root.clone());
        state.meeting_load_receipt(receipt);
        state.meeting.notes = rune::TextEdit::new("An unfinished personal note");
        assert!(state.meeting.global_widget_visible());
        state.meeting_dismiss_widget();
        assert!(!state.meeting.global_widget_visible());
        assert_eq!(state.meeting.phase, MeetingPhase::Interrupted);
        assert!(state.meeting_runtime.capture.is_none());
        assert_eq!(std::fs::read(path.join("audio.wav")).unwrap(), audio);
        let saved = read_receipt(&path, &session).unwrap();
        assert!(saved.widget_dismissed);
        assert_eq!(saved.text, "Preserved transcript");
        assert!(!saved.uploaded);
        let mut reopened = State::default();
        reopened.meeting_runtime.root = Some(root);
        reopened.meeting_load_receipt(saved);
        assert!(!reopened.meeting.global_widget_visible());
        assert_eq!(reopened.meeting.notes.text, "An unfinished personal note");
        assert!(reopened.meeting.playback_available);
        assert_eq!(reopened.meeting.document_id.as_deref(), Some("recovered123"));
    }

    #[test]
    fn capture_and_background_work_cannot_be_dismissed_and_new_capture_clears_acknowledgment() {
        for phase in [MeetingPhase::Preparing, MeetingPhase::Recording, MeetingPhase::Stopping,
            MeetingPhase::Uploading, MeetingPhase::Transcribing] {
            let mut state = State::default();
            state.meeting.phase = phase;
            state.meeting_dismiss_widget();
            assert!(!state.meeting.widget_dismissed);
            assert!(state.meeting.global_widget_visible());
            assert_eq!(state.meeting.phase, phase);
        }
        let mut state = State::default(); state.demo = true;
        state.meeting.phase = MeetingPhase::Interrupted;
        state.meeting_dismiss_widget();
        assert!(!state.meeting.global_widget_visible());
        state.meeting_start(&mut Tx::default());
        assert!(state.meeting.global_widget_visible());
        assert!(!state.meeting.widget_dismissed);
        assert_eq!(state.meeting.phase, MeetingPhase::Recording);
    }
}
