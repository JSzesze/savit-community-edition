//! Native drop/paste intake for local and cloud libraries.
use crate::import_feedback::{Phase, Receipt, Source};
use crate::store::file_imports::{LocalIntake, MAX_BYTES, Pending, edit_local_intake};
use crate::{ApiError, Cache, Document, Event, State, Worker, client};
use rune::{ClipboardContent, ClipboardImage, Tx};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashSet, VecDeque},
    fs::OpenOptions,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) const WORD_MIME: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
pub(crate) const SLIDES_MIME: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

#[derive(Clone)]
pub(crate) enum Input {
    File(PathBuf),
    Image(ClipboardImage),
}
impl Input {
    fn name(&self) -> String {
        match self {
            Self::File(path) => {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let mut units = 0;
                let stem: String = stem
                    .chars()
                    .take_while(|c| {
                        units += c.len_utf16();
                        units <= 160
                    })
                    .collect();
                path.extension().map_or_else(
                    || stem.clone(),
                    |extension| format!("{stem}.{}", extension.to_string_lossy()),
                )
            }
            Self::Image(_) => "Pasted image.png".into(),
        }
    }
    fn bytes(&self) -> Result<Vec<u8>, ApiError> {
        match self {
            Self::Image(image) => Ok(image.png().to_vec()),
            Self::File(path) => {
                let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
                    .map_err(|_| ApiError::Other(format!("Could not open {}. Drop a readable file, rather than a folder or alias.", self.name())))?;
                let metadata = file
                    .metadata()
                    .map_err(|_| ApiError::Other("Could not inspect this file.".into()))?;
                if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_BYTES as u64 {
                    return Err(ApiError::Other(
                        "Choose a nonempty file of 32 MB or smaller.".into(),
                    ));
                }
                let mut bytes = Vec::new();
                file.take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| ApiError::Other("Could not read this file.".into()))?;
                Ok(bytes)
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct FileImports {
    pub key: crate::processing_keys::KeySettings,
    pub over: bool,
    pub incoming: VecDeque<(String, Input, String)>,
    pub pending: Vec<Pending>,
    pub busy: bool,
    staging: bool,
    loaded: bool,
    intake_failures: HashSet<String>,
    retry: VecDeque<String>,
    discard: VecDeque<String>,
    next_attempt: Option<Instant>,
}

pub(crate) struct Finished {
    receipt: Option<(String, bool)>,
    pending: Option<Vec<Pending>>,
    intake: Vec<LocalIntake>,
    saved: Option<Saved>,
    error: Option<ApiError>,
    discard: Option<(String, Result<(), ApiError>)>,
}

enum Saved {
    Local {
        document: Document,
        content: String,
        original: Option<crate::originals::Snapshot>,
    },
    Cloud(client::LinkStatus, String),
}

pub(crate) fn mime_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "avif" => "image/avif",
            "pdf" => "application/pdf",
            "docx" => WORD_MIME,
            "pptx" => SLIDES_MIME,
            "md" | "markdown" => "text/markdown",
            "txt" => "text/plain",
            _ => return None,
        },
    )
}

pub(crate) fn local_source_kind(mime_type: &str) -> Option<&'static str> {
    match mime_type {
        "application/pdf" => Some("pdf"),
        WORD_MIME => Some("word"),
        SLIDES_MIME => Some("slides"),
        "text/markdown" => Some("markdown"),
        "text/plain" => Some("text"),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/avif" => Some("image"),
        _ => None,
    }
}

fn request_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "file-{:x}-{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

impl State {
    pub(crate) fn imports_waiting_for_disk(&self) -> bool {
        !self.files.incoming.is_empty()
            || self.files.staging
            || self
                .import_feedback
                .entries
                .iter()
                .any(|entry| entry.phase == Phase::Discarding)
    }

    pub(crate) fn can_import_files(&self) -> bool {
        self.page == crate::state::Page::Library
            && !self.library.trash
            && !self.capture.open
            && !self.x_bookmarks.open
            && !self.quick.open
            && (self.is_local_library() || self.connection.session.is_some())
            && !self.connection.busy
            && self.capture_workspace().is_some()
    }

    pub(crate) fn paste_content(&mut self, content: &ClipboardContent, tx: &mut Tx) {
        if !content.files().is_empty() {
            self.drop_files(content.files(), tx);
        } else if let Some(image) = content.image() {
            self.enqueue_files(vec![Input::Image(image.clone())], tx);
        } else {
            self.paste_link(content.text(), tx);
        }
    }

    pub(crate) fn drop_files(&mut self, files: &[PathBuf], tx: &mut Tx) {
        let mut seen = HashSet::new();
        let inputs = files
            .iter()
            .filter(|path| seen.insert((*path).clone()))
            .map(|path| Input::File(path.clone()))
            .collect();
        self.enqueue_files(inputs, tx);
    }

    fn enqueue_files(&mut self, inputs: Vec<Input>, tx: &mut Tx) {
        self.files.over = false;
        if !self.can_import_files() {
            return;
        }
        let Some(workspace) = self.capture_workspace() else {
            return;
        };
        let batch = self.import_feedback.begin_batch();
        let local = self.is_local_library();
        let mut accepted = Vec::new();
        let mut intake = Vec::new();
        self.import_feedback.rejection = None;
        for input in inputs {
            let name = input.name();
            let supported = match &input {
                Input::File(path) => {
                    mime_type(path).is_some_and(|mime| !local || (path.is_absolute() && local_source_kind(mime).is_some()))
                }
                Input::Image(_) => true,
            };
            if !supported {
                self.import_feedback.rejection = Some((
                    format!("Couldn’t add {name}"),
                    if local {
                        "Choose a PDF, Word document, PowerPoint deck, image, Markdown or plain text file for On This Mac."
                    } else {
                        "Use an image, PDF, Word document, PowerPoint deck, Markdown or plain text file."
                    }
                    .into(),
                ));
                continue;
            }
            if self.files.incoming.len() + self.files.pending.len() + accepted.len() >= 64 {
                self.import_feedback.rejection = Some((
                    if local {
                        "Import queue is full"
                    } else {
                        "Upload queue is full"
                    }
                    .into(),
                    if local {
                        "Retry or discard failed imports, or wait for active imports to finish."
                    } else {
                        "Let existing files upload before adding more."
                    }
                    .into(),
                ));
                break;
            }
            let id = request_id();
            if local && let Input::File(path) = &input {
                intake.push(LocalIntake {
                    id: id.clone(), workspace: workspace.clone(), path: path.clone(), error: None,
                });
            }
            accepted.push((input, Receipt {
                id: id.clone(),
                batch,
                workspace: workspace.clone(),
                title: name,
                source: Source::File,
                phase: Phase::Queued,
                error: None,
                document: None,
                retryable: false,
            }));
        }
        if let Some(cache) = &self.local_library && !intake.is_empty()
            && let Err(error) = edit_local_intake(cache.root.as_deref(), |entries| {
                entries.extend(intake);
                Ok(())
            })
        {
            self.import_feedback.rejection = Some(("Couldn’t queue these files".into(), error));
            tx.instant();
            return;
        }
        for (input, receipt) in accepted {
            self.files
                .incoming
                .push_back((receipt.workspace.clone(), input, receipt.id.clone()));
            self.import_feedback.add(receipt);
            self.import_feedback.notify(batch);
        }
        tx.instant();
    }

    pub(crate) fn retry_file_import(&mut self, id: &str, tx: &mut Tx) {
        if self.is_local_library()
            && !self
                .import_feedback
                .get(id)
                .is_some_and(|entry| entry.phase == Phase::Failed && entry.retryable)
        {
            return;
        }
        if !self.files.intake_failures.contains(id)
            && !self.files.pending.iter().any(|pending| pending.id == id)
        {
            return;
        }
        if !self.files.retry.iter().any(|receipt| receipt == id) {
            self.files.retry.push_back(id.to_owned());
        }
        self.files.next_attempt = None;
        if let Some(entry) = self.import_feedback.get(id) {
            self.import_feedback.notify(entry.batch);
        }
        self.import_feedback.set(id, Phase::Queued, None, false);
        tx.instant();
    }

    pub(crate) fn can_discard_file_import(&self, receipt: &Receipt) -> bool {
        self.is_local_library()
            && !receipt.is_link()
            && receipt.phase == Phase::Failed
            && receipt.document.is_none()
    }

    pub(crate) fn discard_file_import(&mut self, id: &str, tx: &mut Tx) {
        let Some(receipt) = self.import_feedback.get(id) else {
            return;
        };
        if !self.can_discard_file_import(receipt) {
            return;
        }
        self.files.discard.push_back(id.to_owned());
        self.import_feedback.set(id, Phase::Discarding, receipt.error.clone(), false);
        tx.instant();
    }

    pub(crate) fn poll_file_imports(&mut self, tx: &mut Tx) -> bool {
        if self.demo || self.files.busy || self.connection.busy {
            return false;
        }
        let local = self.is_local_library();
        let session = if local {
            if self.capture_workspace().is_none() {
                return false;
            }
            None
        } else {
            let Some(session) = self.connection.session.clone() else {
                return false;
            };
            Some(session)
        };
        let Some(cache) = self.library_cache() else {
            return false;
        };
        // Finish already staged local files first so batches can make progress
        // through the staged-byte cap without rejecting the remaining intake.
        let next_input = if !local
            || (self.files.discard.is_empty()
                && self.files.loaded
                && !self.files.pending.iter().any(|file| file.error.is_none()))
        {
            self.files.incoming.pop_front()
        } else {
            None
        };
        let job = if let Some((workspace, input, id)) = next_input {
            self.import_feedback.set(&id, Phase::Staging, None, false);
            Job::Stage(workspace, input, id)
        } else if let Some(id) = self.files.discard.pop_front() {
            Job::Discard(id)
        } else if let Some(id) = self.files.retry.pop_front() {
            Job::Retry(id)
        } else if !self.files.loaded {
            if self
                .files
                .next_attempt
                .is_some_and(|at| Instant::now() < at)
            {
                return false;
            }
            Job::Load
        } else {
            if let Some(at) = self.files.next_attempt
                && Instant::now() < at
            {
                tx.wake_after(at.saturating_duration_since(Instant::now()));
                return false;
            }
            let Some(pending) = self
                .files
                .pending
                .iter()
                .find(|p| p.error.is_none())
                .cloned()
            else {
                return false;
            };
            let phase =
                if local || pending.analyze_image_locally && pending.image_analysis.is_none() {
                    Phase::Reading
                } else {
                    Phase::Uploading
                };
            self.import_feedback.set(&pending.id, phase, None, false);
            Job::Publish(pending)
        };
        self.files.busy = true;
        let worker = self.worker();
        self.files.staging = matches!(&job, Job::Stage(..));
        std::thread::spawn(move || run(worker, cache, session, job));
        true
    }

    pub(crate) fn file_import_finished(&mut self, result: Finished, tx: &mut Tx) {
        self.files.busy = false;
        self.files.staging = false;
        if let Some(pending) = result.pending {
            for file in &pending {
                if self.import_feedback.get(&file.id).is_none() {
                    let batch = self.import_feedback.begin_batch();
                    self.import_feedback.add(Receipt {
                        id: file.id.clone(),
                        batch,
                        workspace: file.workspace.clone(),
                        title: file.file_name.clone(),
                        source: Source::File,
                        phase: if file.error.is_some() {
                            Phase::Failed
                        } else {
                            Phase::Queued
                        },
                        error: file.error.clone(),
                        document: None,
                        retryable: file.error.is_some(),
                    });
                    if self.local_library.is_some() && file.error.is_some() {
                        self.import_feedback.notify(batch);
                    }
                }
            }
            self.files.pending = pending;
            self.files.loaded = true;
        }
        self.restore_local_intake(result.intake);
        if let Some((id, outcome)) = result.discard {
            match outcome {
                Ok(()) => {
                    self.files.intake_failures.remove(&id);
                    self.files.pending.retain(|file| file.id != id);
                    self.files.incoming.retain(|(_, _, receipt)| receipt != &id);
                    self.import_feedback.remove_pending(&id);
                }
                Err(error) => {
                    let retryable = self.files.intake_failures.contains(&id)
                        || self.files.pending.iter().any(|file| file.id == id && file.error.is_some());
                    if let Some(entry) = self.import_feedback.get_mut(&id) {
                        entry.phase = Phase::Failed;
                        entry.retryable = retryable;
                    }
                    self.import_feedback.rejection =
                        Some(("Couldn’t discard this import".into(), error.message()));
                }
            }
            tx.instant();
        }
        self.files.next_attempt = result.error.as_ref().map(|_| {
            let delay = Duration::from_secs(30);
            tx.wake_after(delay);
            Instant::now() + delay
        });
        if let Some(error) = result.error {
            if matches!(error, ApiError::Unauthorized) {
                self.fail(error);
                return;
            }
            if let Some((id, staged)) = &result.receipt {
                let cached = self.files.intake_failures.contains(id)
                    || (*staged && self.files.pending.iter().any(|file| file.id == *id));
                let offline = cached && matches!(error, ApiError::Network);
                self.import_feedback.set(
                    id,
                    if offline {
                        Phase::Offline
                    } else {
                        Phase::Failed
                    },
                    Some(if offline {
                        "Saved on this Mac. Upload will retry when you’re online.".into()
                    } else {
                        error.message()
                    }),
                    cached,
                );
            } else {
                self.import_feedback.rejection =
                    Some(("Couldn’t load pending imports".into(), error.message()));
            }
        } else if let Some((id, _)) = &result.receipt {
            self.import_feedback.set(id, Phase::Queued, None, false);
        }
        if let Some(Saved::Local {
            document,
            content,
            original,
        }) = result.saved
        {
            if let Some((id, _)) = result.receipt {
                self.import_feedback
                    .acknowledge(&id, &document, Phase::Ready);
            }
            let id = document.id.clone();
            let key = document.source_key.clone();
            self.library.insert_document(document);
            self.source_received(id.clone(), key, content, tx);
            self.original_snapshots(original.into_iter().collect());
            if self.reader.selected.is_none()
                && self
                    .library
                    .document(&id)
                    .is_some_and(|document| self.library.visible(document))
            {
                self.restore_selection(id);
            }
            tx.instant();
        } else if let Some(Saved::Cloud(status, source)) = result.saved {
            let processing = status.stage == "processing";
            let document = status.document.clone();
            if let Some((id, _)) = result.receipt {
                self.import_feedback
                    .acknowledge(&id, &document, Phase::Extracting);
            }
            self.library.insert_document(document.clone());
            self.capture.imports.insert(
                document.id.clone(),
                crate::capture::Import {
                    document,
                    stage: status.stage.clone(),
                    error: status.error.clone(),
                },
            );
            let status_id = status.document.id.clone();
            self.capture_progress(status, tx);
            self.sync.next_sync = Instant::now();
            if processing
                && let Some(session) = self.connection.session.clone()
                && let Ok(cache) = Cache::for_session(&session)
            {
                let worker = self.worker();
                std::thread::spawn(move || watch(worker, cache, session, source, status_id));
            }
        }
    }

    fn restore_local_intake(&mut self, intake: Vec<LocalIntake>) {
        for entry in intake {
            if self.files.pending.iter().any(|pending| pending.id == entry.id) {
                continue;
            }
            let input = Input::File(entry.path);
            let failed = entry.error.is_some();
            if failed {
                self.files.intake_failures.insert(entry.id.clone());
            } else {
                self.files.intake_failures.remove(&entry.id);
                if !self.files.incoming.iter().any(|(_, _, id)| id == &entry.id) {
                    self.files.incoming.push_back((entry.workspace.clone(), input.clone(), entry.id.clone()));
                }
            }
            if self.import_feedback.get(&entry.id).is_none() {
                let batch = self.import_feedback.begin_batch();
                self.import_feedback.add(Receipt {
                    id: entry.id,
                    batch,
                    workspace: entry.workspace,
                    title: input.name(),
                    source: Source::File,
                    phase: if failed { Phase::Failed } else { Phase::Queued },
                    error: entry.error,
                    document: None,
                    retryable: failed,
                });
                if failed {
                    self.import_feedback.notify(batch);
                }
            }
        }
    }
}

enum Job {
    Load,
    Stage(String, Input, String),
    Publish(Pending),
    Retry(String),
    Discard(String),
}

fn run(worker: Worker, cache: Cache, session: Option<client::Session>, job: Job) {
    let receipt = match &job {
        Job::Stage(_, _, id) => Some((id.clone(), false)),
        Job::Publish(file) => Some((file.id.clone(), true)),
        Job::Retry(id) => Some((id.clone(), true)),
        Job::Load | Job::Discard(_) => None,
    };
    let mut saved = None;
    let mut intake = Vec::new();
    let mut discard = None;
    let local = session.is_none();
    let result = (|| -> Result<(), ApiError> {
        match job {
            Job::Load => {
                if local {
                    intake = edit_local_intake(cache.root.as_deref(), |entries| Ok(entries.clone()))
                        .map_err(ApiError::Other)?;
                }
            }
            Job::Retry(id) => {
                if local {
                    let retry = edit_local_intake(cache.root.as_deref(), |entries| {
                        let entry = entries.iter_mut().find(|entry| entry.id == id);
                        Ok(entry.map(|entry| {
                            entry.error = None;
                            entry.clone()
                        }))
                    }).map_err(ApiError::Other)?;
                    intake.extend(retry);
                }
                cache.access(&|| worker.active(), |store| store.retry_import(&id))?;
            }
            Job::Discard(id) => {
                let outcome = cache
                    .access(&|| worker.active(), |store| {
                        store.discard_local_import(cache.root.as_deref(), &id)
                    })
                    .map(|_| ());
                discard = Some((id, outcome));
            }
            Job::Stage(workspace, input, id) => {
                let staged = stage_input(&cache, &|| worker.active(), local, workspace, input, id.clone());
                if local && worker.active() {
                    match &staged {
                        Ok(()) => remove_local_intake(&cache, &id)?,
                        Err(error) => {
                            let failed = edit_local_intake(cache.root.as_deref(), |entries| {
                                Ok(entries.iter_mut().find(|entry| entry.id == id).map(|entry| {
                                    entry.error = Some(error.message());
                                    entry.clone()
                                }))
                            }).map_err(ApiError::Other)?;
                            intake.extend(failed);
                        }
                    }
                }
                staged?;
            }
            Job::Publish(mut pending) => {
                let publish = if let Some(session) = &session {
                    upload(&worker, &cache, session, &mut pending).map(|published| {
                        published.map(|(status, source)| Saved::Cloud(status, source))
                    })
                } else {
                    save_local(&worker, &cache, &mut pending)
                };
                if let Err(error) = &publish {
                    if !matches!(error, ApiError::Network | ApiError::Unauthorized) {
                        pending.error = Some(error.message());
                        cache.access(&|| worker.active(), |s| s.update_import(&pending))?;
                    }
                }
                if let Some(published) = publish? {
                    if local && worker.active() {
                        // If the app stopped between staging and removing the
                        // intake receipt, clear it before dropping the snapshot.
                        remove_local_intake(&cache, &pending.id)?;
                    }
                    cache.access(&|| worker.active(), |s| {
                        if let Saved::Cloud(status, _) = &published {
                            s.upsert_documents(std::slice::from_ref(&status.document))?;
                        }
                        s.finish_import(&pending.id)
                    })?;
                    saved = Some(published);
                }
            }
        }
        Ok(())
    })();
    let pending = cache.access(&|| worker.active(), |s| s.pending_imports());
    let (pending, error) = match pending {
        Ok(value) => (value, result.err()),
        Err(error) => (None, Some(error)),
    };
    worker.send(Event::FileImport(Finished {
        receipt,
        pending,
        intake,
        saved,
        error,
        discard,
    }));
}

fn remove_local_intake(cache: &Cache, id: &str) -> Result<(), ApiError> {
    edit_local_intake(cache.root.as_deref(), |entries| {
        entries.retain(|entry| entry.id != id);
        Ok(())
    }).map_err(ApiError::Other)
}

fn stage_input(
    cache: &Cache,
    active: &impl Fn() -> bool,
    local: bool,
    workspace: String,
    input: Input,
    id: String,
) -> Result<(), ApiError> {
    let bytes = input.bytes()?;
    let file_name = input.name();
    let mime_type = mime_type(Path::new(&file_name))
        .ok_or_else(|| ApiError::Other("Unsupported file format.".into()))?;
    if local && matches!(local_source_kind(mime_type), Some("markdown" | "text")) {
        local_text(mime_type, &bytes).map_err(ApiError::Other)?;
    }
    let pending = Pending {
        id,
        workspace,
        file_name,
        mime_type: mime_type.into(),
        analyze_image_locally: mime_type.starts_with("image/"),
        image_analysis: None,
        extracted_text: None,
        pdf_reading: None,
        file_size: bytes.len() as u64,
        sha256: Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        uploaded: false,
        error: None,
    };
    cache.access(active, |store| store.stage_import(&pending, &bytes))?;
    Ok(())
}

fn local_text<'a>(mime_type: &str, bytes: &'a [u8]) -> Result<(&'static str, &'a str), String> {
    let kind = match mime_type {
        "text/markdown" => "markdown",
        "text/plain" => "text",
        _ => return Err("Choose a Markdown or plain text file for On This Mac.".into()),
    };
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or("This file isn’t valid UTF-8 text. Save it as UTF-8 and try again.")?;
    Ok((kind, text))
}

pub(crate) fn push_literal_markdown(markdown: &mut String, text: &str) {
    for character in text.chars() {
        if matches!(character, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '~' | '|') {
            markdown.push('\\');
        }
        markdown.push(character);
    }
}

fn save_local(
    worker: &Worker,
    cache: &Cache,
    pending: &mut Pending,
) -> Result<Option<Saved>, ApiError> {
    let active = || worker.active();
    let Some(bytes) = cache.access(&active, |store| store.import_bytes(pending))? else {
        return Ok(None);
    };
    let kind = local_source_kind(&pending.mime_type);
    let mut preview = None;
    let (source_kind, content, image_title) = if let Some(kind @ ("pdf" | "word" | "slides")) = kind {
        if pending.extracted_text.is_none() || kind == "slides" {
            let Some(text) = (match kind {
                "word" => {
                    let text = crate::image_analysis::read_word(&bytes)?;
                    let mut markdown = String::with_capacity(text.len());
                    push_literal_markdown(&mut markdown, &text);
                    Some(markdown)
                }
                "slides" => crate::powerpoint::extract(&bytes, active)?.map(|deck| {
                    preview = deck.preview;
                    deck.text
                }),
                _ => crate::pdf_import::extract(&bytes, active)?.map(|result| {
                    pending.pdf_reading = Some(result.metadata);
                    result.text
                }),
            }) else {
                return Ok(None);
            };
            if pending.extracted_text.is_none() {
                pending.extracted_text = Some(text);
                cache.access(&active, |store| store.update_import(pending))?;
            }
        }
        (kind, pending.extracted_text.as_deref().expect("Extracted text staged").to_owned(), None)
    } else if kind == Some("image") {
        if pending.image_analysis.is_none() {
            pending.image_analysis = Some(crate::image_analysis::analyze(&bytes)?);
            cache.access(&active, |store| store.update_import(pending))?;
        }
        let analysis = pending.image_analysis.as_ref().expect("image analysis persisted");
        let text = analysis.text.trim();
        let content = match analysis.description.as_deref().filter(|caption| !caption.trim().is_empty()) {
            Some(caption) if !text.is_empty() => format!("{caption}\n\n## Recognized text\n\n{text}"),
            Some(caption) => caption.to_owned(),
            None => text.to_owned(),
        };
        ("image", content, analysis.title.as_deref().map(str::trim).filter(|title| {
            !title.is_empty() && !title.contains('\0') && title.chars().count() <= 120
        }))
    } else {
        let (kind, text) = local_text(&pending.mime_type, &bytes).map_err(ApiError::Other)?;
        (kind, text.to_owned(), None)
    };
    cache.access(&|| worker.active(), |store| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let title = Path::new(&pending.file_name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.trim().is_empty())
            .unwrap_or(&pending.file_name);
        let document = Document {
            id: pending.id.clone(),
            title: image_title.unwrap_or(title).to_owned(),
            kind: "text_document".into(),
            source_kind: Some(source_kind.into()),
            created_at: now,
            updated_at: now,
            source_key: format!("local:{}", pending.sha256),
            sidecar_revision: "local".into(),
            workspace_id: Some(pending.workspace.clone()),
            ..Default::default()
        };
        let document = store.commit_local_import(&document, &content, pending, &bytes, preview.as_deref())?;
        let content = store.read_source(&document.id)?.unwrap_or(content);
        let original = store
            .load_originals_for_document(&document.id)
            .ok()
            .and_then(|values| values.into_iter().next());
        Ok(Saved::Local {
            document,
            content,
            original,
        })
    })
}

#[derive(Deserialize)]
struct Prepared {
    #[serde(rename = "userId")]
    user_id: String,
    #[serde(rename = "sourceFileId")]
    source_file_id: String,
    #[serde(rename = "contentType")]
    content_type: String,
    document: Document,
    stage: String,
    #[serde(default, rename = "localImageAnalysis")]
    local_image_analysis: bool,
}
#[derive(Deserialize)]
struct Ticket {
    #[serde(rename = "userId")]
    user_id: String,
    #[serde(rename = "uploadUrl")]
    url: String,
}

fn request<T: serde::de::DeserializeOwned>(
    session: &client::Session,
    body: serde_json::Value,
) -> Result<T, ApiError> {
    client::validate_session(session)?;
    client::decode(
        client::cloud_client()?
            .post(format!("{}/api/v1/desktop/files", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&body)
            .send()
            .map_err(|_| ApiError::Network)?,
    )
}

fn upload(
    worker: &Worker,
    cache: &Cache,
    session: &client::Session,
    pending: &mut Pending,
) -> Result<Option<(client::LinkStatus, String)>, ApiError> {
    if !worker.active() {
        return Ok(None);
    }
    let mut body = serde_json::json!({ "operation": "prepare", "workspaceId": pending.workspace,
        "fileName": pending.file_name, "mimeType": pending.mime_type, "fileSize": pending.file_size,
        "requestId": pending.id, "contentHash": pending.sha256 });
    if pending.analyze_image_locally {
        if pending.image_analysis.is_none() {
            let Some(bytes) = cache.access(&|| worker.active(), |s| s.import_bytes(pending))?
            else {
                return Ok(None);
            };
            pending.image_analysis = Some(crate::image_analysis::analyze(&bytes)?);
            cache.access(&|| worker.active(), |s| s.update_import(pending))?;
        }
        body["operation"] = serde_json::json!("prepareLocalImage");
        body["localImageAnalysis"] = serde_json::json!(pending.image_analysis);
    }
    if !worker.active() {
        return Ok(None);
    }
    worker.send(Event::FileUploadStarted(pending.id.clone()));
    let prepared: Prepared = request(session, body)?;
    if prepared.user_id != cache.user {
        return Err(ApiError::Unauthorized);
    }
    if prepared.local_image_analysis != pending.analyze_image_locally {
        return Err(ApiError::Other(
            "Savit couldn’t confirm on-device processing for this import.".into(),
        ));
    }
    if !worker.active() {
        return Ok(None);
    }
    worker.send(Event::FilePrepared(
        pending.id.clone(),
        prepared.document.id.clone(),
    ));
    if prepared.stage == "uploading" {
        if !pending.uploaded {
            let Some(bytes) = cache.access(&|| worker.active(), |s| s.import_bytes(pending))?
            else {
                return Ok(None);
            };
            let ticket: Ticket = request(
                session,
                serde_json::json!({ "operation": "upload", "sourceFileId": prepared.source_file_id }),
            )?;
            if ticket.user_id != cache.user {
                return Err(ApiError::Unauthorized);
            }
            let url = reqwest::Url::parse(&ticket.url)
                .map_err(|_| ApiError::Other("Invalid file upload URL.".into()))?;
            if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
                return Err(ApiError::Other("Invalid file upload URL.".into()));
            }
            if !worker.active() {
                return Ok(None);
            }
            let response = client::cloud_client()?
                .put(url)
                .header("Content-Type", &prepared.content_type)
                .timeout(Duration::from_secs(120))
                .body(bytes)
                .send()
                .map_err(|_| ApiError::Network)?;
            if !response.status().is_success() {
                return Err(ApiError::Network);
            }
            pending.uploaded = true;
            cache.access(&|| worker.active(), |s| s.update_import(pending))?;
        }
    }
    if !worker.active() {
        return Ok(None);
    }
    let status: client::LinkStatus = request(
        session,
        serde_json::json!({
        "operation": if prepared.stage == "uploading" { "complete" } else { "status" }, "sourceFileId": prepared.source_file_id }),
    )?;
    if status.user_id != cache.user || status.document.id != prepared.document.id {
        return Err(ApiError::Unauthorized);
    }
    Ok(Some((status, prepared.source_file_id)))
}

fn watch(worker: Worker, cache: Cache, session: client::Session, source: String, document: String) {
    let deadline = Instant::now() + Duration::from_secs(600);
    while worker.active() && Instant::now() < deadline {
        match request::<client::LinkStatus>(
            &session,
            serde_json::json!({ "operation": "status", "sourceFileId": source }),
        ) {
            Ok(status) if status.user_id == cache.user => {
                let done = matches!(status.stage.as_str(), "completed" | "failed" | "cancelled");
                let _ = cache.access(&|| worker.active(), |s| {
                    s.upsert_documents(std::slice::from_ref(&status.document))
                });
                worker.send(Event::LinkProgress(status));
                if done {
                    return;
                }
            }
            Err(ApiError::Unauthorized) | Ok(_) => {
                worker.send(Event::Failed(ApiError::Unauthorized));
                return;
            }
            Err(_) => {}
        }
        for _ in 0..20 {
            if !worker.active() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if worker.active() {
        worker.send(Event::LinkWatchFailed(
            document,
            "Updates are temporarily unavailable. The file is saved in your Library.".into(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll_for(state: &mut State, timeout: Duration, ready: impl Fn(&State) -> bool) {
        let started = Instant::now();
        let mut tx = Tx::default();
        while started.elapsed() < timeout {
            crate::application::poll(state, started.elapsed().as_secs_f64(), &mut tx);
            assert!(state.error.is_none(), "{:?}", state.error);
            if ready(state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let failures = state.import_feedback.entries.iter().filter_map(|entry| entry.error.as_deref()).collect::<Vec<_>>();
        panic!("Local import test timed out. Import errors: {failures:?}");
    }

    fn poll_until(state: &mut State, ready: impl Fn(&State) -> bool) {
        poll_for(state, Duration::from_secs(10), ready);
    }

    fn click(runtime: &mut rune::Runtime<State>, key: &str) {
        runtime.frame(0.0);
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("Missing control {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
    }

    #[test]
    fn built_in_local_workspaces_keep_imports_moves_and_search_scoped_after_reopen() {
        use crate::{collections::Query, info::Change, organization::{Editor, Operation}, store::LOCAL_WORKSPACE_ID};

        let root = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        let personal = files.path().join("Personal.md");
        let shared = files.path().join("Shared.md");
        let planning = files.path().join("Planning.md");
        let body = "A note about the amber almanac.";
        for path in [&personal, &shared, &planning] {
            std::fs::write(path, body).unwrap();
        }
        let cache = Cache::local_at(root.path().into());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        assert_eq!(state.library.workspace.as_deref(), Some(LOCAL_WORKSPACE_ID));
        let mut tx = Tx::default();
        state.drop_files(&[personal, shared], &mut tx);
        poll_until(&mut state, |s| s.library.documents.len() == 2);
        let shared_id = state.library.documents.iter().find(|doc| doc.title == "Shared").unwrap().id.clone();

        let mut runtime = rune::Runtime::new(state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0));
        click(&mut runtime, "workspace-trigger");
        runtime.frame(0.2);
        click(&mut runtime, "workspace-picker-item3");
        assert!(matches!(runtime.state.organization.editor, Some(Editor::WorkspaceCreate)));
        runtime.state.organization.name = rune::TextEdit::new("Work");
        runtime.state.submit_organization(&mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        let work = runtime.state.library.workspaces.iter().find(|w| w.name == "Work").unwrap().clone();
        assert_eq!(runtime.state.library.workspace.as_deref(), Some(work.id.as_str()));
        runtime.state.edit_organization(Editor::WorkspaceEdit(work.clone()), &mut tx);
        runtime.state.organization.name = rune::TextEdit::new("Studio");
        runtime.state.submit_organization(&mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        assert_eq!(runtime.state.library.workspace.as_deref(), Some(work.id.as_str()));

        runtime.state.drop_files(&[planning], &mut tx);
        poll_until(&mut runtime.state, |s| s.library.documents.len() == 3);
        let planning_id = runtime.state.library.visible_documents().next().unwrap().id.clone();
        assert_eq!(runtime.state.library.document(&planning_id).unwrap().title, "Planning");
        runtime.state.write_organization_operation(Operation::CollectionCreate {
            workspace_id: work.id.clone(),
            name: "Research".into(),
            query: Query { assigned_document_ids: Some(vec![planning_id.clone()]), ..Default::default() },
            request_id: "local-studio-research".into(),
        }, &mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        assert_eq!(runtime.state.library.visible_documents().count(), 1);

        runtime.state.switch_workspace(None, &mut tx);
        runtime.state.open_gallery_document(shared_id.clone(), &mut tx);
        runtime.state.toggle_info(&mut tx);
        runtime.state.save_info(Change::Workspace(work.id.clone()), &mut tx);
        poll_until(&mut runtime.state, |s| s.info.busy.is_none());
        assert_eq!(runtime.state.library.document(&shared_id).unwrap().workspace_id.as_deref(), Some(work.id.as_str()));
        assert_eq!(runtime.state.reader.selected.as_deref(), Some(shared_id.as_str()));
        runtime.state.switch_workspace(Some(work.id.clone()), &mut tx);
        poll_until(&mut runtime.state, |s| s.library.workspace_saves.0.iter().all(|save| save.is_finished()));
        drop(runtime);

        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, State::can_import_files);
        assert!(reopened.connection.session.is_none());
        assert_eq!(reopened.library.workspace.as_deref(), Some(work.id.as_str()));
        assert!(reopened.library.workspaces.iter().any(|w| w.id == work.id && w.name == "Studio"));
        assert!(reopened.library.workspaces.iter().any(|w| w.id == LOCAL_WORKSPACE_ID && w.is_default));
        reopened.search.edit = rune::TextEdit::new("amber almanac");
        poll_until(&mut reopened, |s| s.search.hits.as_ref().is_some_and(|hits| hits.len() == 2 && hits.contains(&shared_id) && hits.contains(&planning_id)));
        reopened.switch_workspace(None, &mut tx);
        reopened.search.edit = rune::TextEdit::new("amber almanac");
        poll_until(&mut reopened, |s| s.search.hits.as_ref().is_some_and(|hits| hits.len() == 3));
        poll_until(&mut reopened, |s| s.library.workspace_saves.0.iter().all(|save| save.is_finished()));
        drop(reopened);

        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, State::can_import_files);
        assert!(reopened.library.workspace.is_none());
        assert_eq!(reopened.capture_workspace().as_deref(), Some(LOCAL_WORKSPACE_ID));

        cache.access(&|| true, |store| {
            assert_eq!(store.read_source(&shared_id)?.as_deref(), Some(body));
            let original = store.load_originals_for_document(&shared_id)?.pop().unwrap();
            assert_eq!(std::fs::read(original.local_path.unwrap()).unwrap(), body.as_bytes());
            Ok(())
        }).unwrap();
    }

    #[test]
    fn local_tags_and_collections_reopen_with_manual_and_rule_membership() {
        use crate::{collections::Query, organization::Operation};
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Field notes.md");
        std::fs::write(&source, "A creek flows beside an old maple.").unwrap();
        let cache = Cache::local_at(root.path().into());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        let mut tx = Tx::default();
        state.drop_files(&[source], &mut tx);
        poll_until(&mut state, |s| !s.library.documents.is_empty());
        let id = state.library.documents[0].id.clone();
        let mut runtime = rune::Runtime::new(state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0));
        click(&mut runtime, "gallery-local-collection");
        runtime.state.organization.name = rune::TextEdit::new("Field work");
        runtime.state.organization.tags = rune::TextEdit::new("forestry");
        runtime.state.submit_organization(&mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        assert_eq!(runtime.state.library.collections.len(), 1, "{:?}", runtime.state.organization.error);
        let collection_id = runtime.state.library.collections[0].id.clone();
        assert_eq!(runtime.state.library.visible_documents().count(), 0);
        runtime.state.show_library_home(&mut tx);
        runtime.state.open_gallery_document(id.clone(), &mut tx);
        runtime.state.toggle_info(&mut tx);
        runtime.state.save_info(crate::info::Change::CreateTag("Forestry".into()), &mut tx);
        poll_until(&mut runtime.state, |s| s.library.document(&id).is_some_and(|d| d.tags == ["Forestry"]));
        runtime.state.write_organization_operation(Operation::CollectionAssign {
            id: collection_id.clone(), document_ids: vec![id.clone(), id.clone()],
        }, &mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        assert!(runtime.state.library.collections[0].query.assigns(&id));
        let version = runtime.state.library.collections[0].updated_at;
        runtime.state.write_organization_operation(Operation::CollectionUpdate {
            id: collection_id.clone(), name: "Field trips".into(), query: Query {
                tags: vec!["forestry".into()], ..Default::default()
            }, expected_updated_at: version,
        }, &mut tx);
        poll_until(&mut runtime.state, |s| !s.organization.busy);
        drop(runtime);

        let mut reopened = State::default();
        reopened.open_local_library(cache);
        poll_until(&mut reopened, State::can_import_files);
        assert!(reopened.connection.session.is_none());
        let collection = reopened.library.collections[0].clone();
        assert_eq!(collection.name, "Field trips");
        assert_eq!(collection.query.assigned_document_ids.as_deref(), Some(std::slice::from_ref(&id)));
        assert!(collection.includes(reopened.library.document(&id).unwrap()));
        reopened.switch_collection(Some(collection_id.clone()), &mut tx);
        reopened.search.edit = rune::TextEdit::new("maple");
        poll_until(&mut reopened, |s| s.search.hits.as_ref().is_some_and(|hits| hits.contains(&id)));
        reopened.write_organization_operation(Operation::CollectionDelete {
            id: collection_id, expected_updated_at: collection.updated_at,
        }, &mut tx);
        poll_until(&mut reopened, |s| !s.organization.busy);
        assert!(reopened.library.collections.is_empty());
        assert!(reopened.library.document(&id).is_some());
    }

    #[test]
    #[ignore = "requires the built Vision helper and SAVIT_OCR_SMOKE_IMAGE"]
    fn local_image_drop_and_paste_use_vision_and_reopen_offline() {
        let root = tempfile::tempdir().unwrap();
        let source = PathBuf::from(std::env::var_os("SAVIT_OCR_SMOKE_IMAGE").unwrap());
        let expected = std::fs::read(&source).unwrap();
        let image = ClipboardImage::from_png(expected.clone()).unwrap();
        let cache = Cache::local_at(root.path().into());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        let mut tx = Tx::default();
        state.drop_files(&[source], &mut tx);
        poll_for(&mut state, Duration::from_secs(45), |s| s.library.documents.len() == 1);
        state.paste_content(&ClipboardContent::new("").with_image(image), &mut tx);
        poll_for(&mut state, Duration::from_secs(45), |s| s.library.documents.len() == 2);
        drop(state);
        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, State::can_import_files);
        reopened.search.edit = rune::TextEdit::new("JUNIPER PROTOCOL");
        poll_until(&mut reopened, |s| s.search.hits.as_ref().is_some_and(|hits| hits.len() == 2));
        for document in &reopened.library.documents {
            assert_eq!(document.source_kind.as_deref(), Some("image"));
            let original = reopened.originals.entries[&document.id].snapshot.local_path.as_ref().unwrap();
            assert_eq!(std::fs::read(original).unwrap(), expected);
        }
        assert!(reopened.connection.session.is_none());
    }

    #[test]
    #[ignore = "requires the built PDF helper and SAVIT_PDF_SMOKE_DIR fixtures"]
    fn local_pdf_embedded_and_scanned_pages_reopen_without_network() {
        let root = tempfile::tempdir().unwrap();
        let fixtures = PathBuf::from(std::env::var_os("SAVIT_PDF_SMOKE_DIR").unwrap());
        let pdf = fixtures.join("Field manual.pdf");
        let expected = std::fs::read(&pdf).unwrap();
        let cache = Cache::local_at(root.path().into());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.drop_files(vec![pdf], Some((850.0, 210.0)));
        runtime.frame(0.0);
        poll_for(&mut runtime.state, Duration::from_secs(45), |s| s.library.documents.len() == 1);
        drop(runtime);

        let mut reopened = State::default();
        reopened.open_local_library(cache);
        poll_until(&mut reopened, State::can_import_files);
        assert!(reopened.connection.session.is_none());
        let document = &reopened.library.documents[0];
        assert_eq!(document.source_kind.as_deref(), Some("pdf"));
        let document = document.clone();
        let id = document.id.clone();
        let original = reopened.originals.entries[&id].snapshot.local_path.as_ref().unwrap();
        assert_eq!(std::fs::read(original).unwrap(), expected);
        let mut tx = Tx::default();
        reopened.search.edit = rune::TextEdit::new("JUNIPER PROTOCOL");
        poll_until(&mut reopened, |s| s.search.hits.as_ref().is_some_and(|hits| hits.contains(&id)));
        reopened.open_gallery_document(id.clone(), &mut tx);
        poll_until(&mut reopened, |s| {
            s.reader.source.as_ref().is_some_and(|text| {
                let text = text.to_uppercase();
                text.find("EMBEDDED FIELD NOTES").zip(text.find("JUNIPER PROTOCOL"))
                    .is_some_and(|(embedded, scanned)| embedded < scanned)
                    && text.contains("TRANSFER COMPLETE")
            })
        });
        poll_until(&mut reopened, |s| s.pdf_reading(&document).is_some());
        let pdf = reopened.pdf_reading(&document).unwrap();
        assert_eq!(pdf.page_count, 2);
        assert_eq!(pdf.coverage.pages_processed, 2);
        assert_eq!(pdf.coverage.pages_ocr, 1);
        reopened.begin_search_passage(
            &document, None, Some(crate::quick_search::Query::parse("\"JUNIPER PROTOCOL\"").unwrap()), &mut tx,
        );
        poll_until(&mut reopened, |s| s.pdf_search_page(&document) == Some(2));
        let raw = &reopened.reader.sources[&id].1;
        let range = reopened.active_search_passage().unwrap().range.clone();
        assert_eq!(&raw[range], "JUNIPER PROTOCOL");
        assert!(reopened.can_open_original(&id));
    }

    #[test]
    #[ignore = "requires the built PDF helper and Partial manual.pdf in SAVIT_PDF_SMOKE_DIR"]
    fn partial_pdf_retains_text_and_shows_coverage_in_the_reader() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(root.path().into());
        let pdf = PathBuf::from(std::env::var_os("SAVIT_PDF_SMOKE_DIR").unwrap())
            .join("Partial manual.pdf");
        let original = std::fs::read(&pdf).unwrap();
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        state.drop_files(&[pdf], &mut Tx::default());
        poll_for(&mut state, Duration::from_secs(45), |s| s.library.documents.len() == 1);
        drop(state);

        let mut reopened = State::default();
        reopened.open_local_library(cache);
        poll_until(&mut reopened, State::can_import_files);
        let document = reopened.library.documents[0].clone();
        reopened.open_gallery_document(document.id.clone(), &mut Tx::default());
        poll_until(&mut reopened, |s| s.pdf_reading(&document).is_some()
            && s.reader.sources.contains_key(&document.id));
        let metadata = reopened.pdf_reading(&document).unwrap();
        assert_eq!(metadata.coverage.kind, crate::pdf_import::CoverageKind::Partial);
        assert_eq!(metadata.page_starts.iter().map(|start| start.page).collect::<Vec<_>>(), [1, 3]);
        let snapshot = reopened.originals.entries[&document.id].snapshot.local_path.as_ref().unwrap();
        assert_eq!(std::fs::read(snapshot).unwrap(), original);
        let mut runtime = rune::Runtime::new(
            reopened, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("pdf-extraction-coverage").is_some());
    }

    #[test]
    #[ignore = "requires the built Office extraction helper and SAVIT_WORD_SMOKE_DIR fixtures"]
    fn local_word_paste_and_search_reopen_without_network() {
        let fixtures = PathBuf::from(std::env::var_os("SAVIT_WORD_SMOKE_DIR").unwrap());
        let temporary = tempfile::tempdir().unwrap();
        let root = std::env::var_os("SAVIT_WORD_SMOKE_LIBRARY")
            .map(PathBuf::from)
            .unwrap_or_else(|| temporary.path().to_owned());
        let source = fixtures.join("Field manual.docx");
        let expected = std::fs::read(&source).unwrap();
        let cache = Cache::local_at(root);
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.paste_content(ClipboardContent::new("Field manual.docx").with_files([source]));
        runtime.frame(0.0);
        poll_until(&mut runtime.state, |s| s.library.documents.len() == 1);
        drop(runtime);

        let mut state = State::default();
        state.open_local_library(cache);
        poll_until(&mut state, State::can_import_files);
        assert!(state.connection.session.is_none());
        let document = &state.library.documents[0];
        assert_eq!(document.source_kind.as_deref(), Some("word"));
        let id = document.id.clone();
        let original = state.originals.entries[&id].snapshot.local_path.as_ref().unwrap();
        assert_eq!(original.extension().and_then(|ext| ext.to_str()), Some("docx"));
        assert_eq!(std::fs::read(original).unwrap(), expected);
        state.search.edit = rune::TextEdit::new("River checkpoint");
        poll_until(&mut state, |s| s.search.hits.as_ref().is_some_and(|hits| hits.contains(&id)));
        state.open_gallery_document(id, &mut Tx::default());
        poll_until(&mut state, |s| s.reader.source.as_ref().is_some_and(|text| {
            text.contains("JUNIPER PROTOCOL") && text.contains("River checkpoint")
        }));
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find(crate::office_preview::SLOT).is_some());
        runtime.update(State::open_reader_find);
        runtime.frame(0.0);
        assert!(runtime.find(crate::office_preview::SLOT).is_none());
        assert!(runtime.find("source-markdown").is_some());
    }

    #[test]
    #[ignore = "requires the formatted deck in SAVIT_SLIDES_SMOKE_DIR"]
    fn local_powerpoint_drop_preview_and_search_reopen_without_network() {
        let fixtures = PathBuf::from(std::env::var_os("SAVIT_SLIDES_SMOKE_DIR").unwrap());
        let temporary = tempfile::tempdir().unwrap();
        let root = std::env::var_os("SAVIT_SLIDES_SMOKE_LIBRARY")
            .map(PathBuf::from)
            .unwrap_or_else(|| temporary.path().to_owned());
        let source = fixtures.join("Marsh Survey.pptx");
        let original_bytes = std::fs::read(&source).unwrap();
        let cache = Cache::local_at(root);
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.drop_files(vec![source], Some((850.0, 210.0)));
        runtime.frame(0.0);
        poll_until(&mut runtime.state, |s| s.library.documents.len() == 1);
        drop(runtime);

        let mut state = State::default();
        state.open_local_library(cache);
        poll_until(&mut state, State::can_import_files);
        assert!(state.connection.session.is_none());
        let document = &state.library.documents[0];
        assert_eq!(document.source_kind.as_deref(), Some("slides"));
        let id = document.id.clone();
        let files = &state.originals.entries[&id].snapshot;
        let original = files.local_path.as_ref().unwrap();
        let preview = files.preview_path.as_ref().unwrap();
        assert_eq!(original.extension().and_then(|ext| ext.to_str()), Some("pptx"));
        assert_eq!(std::fs::read(original).unwrap(), original_bytes);
        assert_ne!(preview, original);
        let mut preview = zip::ZipArchive::new(std::fs::File::open(preview).unwrap()).unwrap();
        let mut relationships = String::new();
        preview.by_name("ppt/slides/_rels/slide1.xml.rels").unwrap()
            .read_to_string(&mut relationships).unwrap();
        assert!(relationships.contains("/slideLayout"));
        assert!(!relationships.contains("/notesSlide"));
        state.search.edit = rune::TextEdit::new("Stable channel");
        poll_until(&mut state, |s| s.search.hits.as_ref().is_some_and(|hits| hits.contains(&id)));
        state.open_gallery_document(id, &mut Tx::default());
        poll_until(&mut state, |s| s.reader.source.is_some());
        let body = state.reader.source.as_deref().unwrap();
        assert!(body.contains("## Slide 1\n\nSurvey plan\n\nEstuary transect"));
        assert!(body.contains("## Slide 2\n\nField findings\n\nSediment trend"));
        assert!(body.contains("Stable channel"));
        assert!(!body.contains("Notes-only private phrase"));
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find(crate::office_preview::SLOT).is_some());
        runtime.update(State::open_reader_find);
        runtime.frame(0.0);
        assert!(runtime.find(crate::office_preview::SLOT).is_none());
        assert!(runtime.find("source-markdown").is_some());
    }

    #[test]
    fn local_library_import_search_edits_and_trash_survive_reopen_without_credentials() {
        let root = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        let markdown = files.path().join("Field notes.MD");
        let text = files.path().join("Journal.txt");
        let invalid = files.path().join("Damaged.txt");
        let markdown_source = "# Field notes\n\nA juniper trail leads past the ridge.\n";
        let text_source = "An entry with a distinctive lantern.\n";
        std::fs::write(&markdown, markdown_source).unwrap();
        std::fs::write(&text, text_source).unwrap();
        std::fs::write(&invalid, [0xff]).unwrap();
        let cache = Cache::local_at(root.path().to_owned());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, State::can_import_files);
        assert!(state.connection.session.is_none());

        let mut runtime = rune::Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            rune::Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.drop_files(
            vec![markdown.clone(), files.path().join("Unsupported.xlsx")],
            Some((850.0, 210.0)),
        );
        runtime.frame(0.0);
        assert!(
            runtime
                .state
                .import_feedback
                .rejection
                .as_ref()
                .is_some_and(|(_, detail)| detail.contains("Markdown or plain text"))
        );
        assert!(runtime.find("drop-rejection-toast").is_some());
        runtime.paste_content(ClipboardContent::new("Journal.txt").with_files([text.clone()]));
        runtime.frame(0.0);
        assert!(!runtime.state.capture.open && runtime.state.capture.queued.is_empty());
        poll_until(&mut runtime.state, |state| {
            state.library.documents.len() == 2
        });

        let markdown_id = runtime
            .state
            .library
            .documents
            .iter()
            .find(|d| d.title == "Field notes")
            .unwrap()
            .id
            .clone();
        let text_id = runtime
            .state
            .library
            .documents
            .iter()
            .find(|d| d.title == "Journal")
            .unwrap()
            .id
            .clone();
        for id in [&markdown_id, &text_id] {
            let receipt = runtime.state.import_feedback.get(id).unwrap();
            assert_eq!(receipt.phase, Phase::Ready);
            assert_eq!(receipt.document.as_ref(), Some(id));
        }
        runtime.state.drop_files(&[invalid], &mut Tx::default());
        poll_until(&mut runtime.state, |state| {
            state.import_feedback.entries.iter().any(|entry| {
                entry.phase == Phase::Failed
                    && entry
                        .error
                        .as_ref()
                        .is_some_and(|error| error.contains("UTF-8"))
            })
        });
        assert_eq!(runtime.state.library.documents.len(), 2);

        let mut tx = Tx::default();
        runtime.state.open_gallery_document(markdown_id.clone(), &mut tx);
        poll_until(&mut runtime.state, |state| state.annotations.source_ready);
        runtime.state.toggle_info(&mut tx);
        runtime.state.info.title = rune::TextEdit::new("Ridge field notes");
        runtime.state.info_title_changed(&mut tx);
        runtime.state.rename_from_info(&mut tx);
        poll_until(&mut runtime.state, |state| {
            state.library.document(&markdown_id).is_some_and(|doc| doc.title == "Ridge field notes")
        });
        runtime.state.toggle_info(&mut tx);

        let quote = "juniper trail";
        let start = markdown_source.find(quote).unwrap();
        runtime.state.annotation_selection(Some(start..start + quote.len()), quote.into(), &mut tx);
        runtime.state.create_highlight_note(&mut tx);
        runtime.state.annotations.draft = rune::TextEdit::new("Return in spring");
        runtime.state.save_annotation_note(&mut tx);
        let has_note = |state: &State| {
            state.annotations.items.iter().any(|item| {
                item.anchor.exact == quote && item.notes.iter().any(|note| note.text == "Return in spring")
            })
        };
        poll_until(&mut runtime.state, has_note);

        let _ = std::fs::remove_file(markdown);
        let _ = std::fs::remove_file(text);
        drop(runtime);

        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, State::can_import_files);
        assert_eq!(reopened.library.documents.len(), 2);
        assert_eq!(reopened.library.document(&markdown_id).unwrap().title, "Ridge field notes");
        assert!(reopened.reader.sources.is_empty());
        for (id, source) in [(&markdown_id, markdown_source), (&text_id, text_source)] {
            let path = reopened.originals.entries[id]
                .snapshot
                .local_path
                .as_ref()
                .unwrap();
            assert_eq!(std::fs::read_to_string(path).unwrap(), source);
        }
        reopened.search.edit = rune::TextEdit::new("juniper");
        poll_until(&mut reopened, |state| {
            state
                .search
                .hits
                .as_ref()
                .is_some_and(|hits| hits.contains(&markdown_id) && !hits.contains(&text_id))
        });
        reopened.open_gallery_document(markdown_id.clone(), &mut tx);
        poll_until(&mut reopened, |state| {
            has_note(state) && state.reader.source.as_deref() == Some(markdown_source)
        });
        reopened.change_trash(&markdown_id, true, &mut tx);
        reopened.undo_trash(&markdown_id, &mut tx);
        poll_until(&mut reopened, |state| state.deletion.pending.is_empty());
        assert!(reopened.library.document(&markdown_id).unwrap().trashed_at.is_none());

        reopened.change_trash(&markdown_id, true, &mut tx);
        poll_until(&mut reopened, |state| state.deletion.pending.is_empty());
        assert!(!reopened.library.visible_documents().any(|doc| doc.id == markdown_id));
        cache
            .access(&|| true, |store| {
                assert!(store.pending_imports()?.is_empty());
                assert!(store.search_source("juniper", None, false, 10)?.is_empty());
                assert_eq!(store.search_source("juniper", None, true, 10)?, [markdown_id.clone()]);
                Ok(())
            })
            .unwrap();
        drop(reopened);

        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, State::can_import_files);
        assert!(reopened.library.document(&markdown_id).unwrap().trashed_at.is_some());
        assert!(!reopened.originals.entries.contains_key(&markdown_id));
        let mut runtime = rune::Runtime::new(reopened, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0));
        click(&mut runtime, "trash-nav");
        let (x, y) = runtime.find(&format!("gallery-doc-{markdown_id}")).unwrap();
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        click(&mut runtime, "document-actions-item0");
        poll_until(&mut runtime.state, |state| {
            state.deletion.pending.is_empty() && state.originals.entries.contains_key(&markdown_id)
        });
        assert!(!runtime.state.library.visible_documents().any(|doc| doc.id == markdown_id));
        runtime.state.show_library_home(&mut tx);
        assert!(runtime.state.can_open_original(&markdown_id));
        runtime.state.open_gallery_document(markdown_id.clone(), &mut tx);
        poll_until(&mut runtime.state, |state| has_note(state) && state.reader.source.as_deref() == Some(markdown_source));
        drop(runtime);

        let mut restored = State::default();
        restored.open_local_library(cache);
        poll_until(&mut restored, State::can_import_files);
        assert!(restored.library.visible_documents().any(|doc| doc.id == markdown_id));
        assert!(restored.can_open_original(&markdown_id));
        assert!(restored.connection.session.is_none());
    }

    #[test]
    fn local_imports_resume_after_quit_before_and_after_staging() {
        let root = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        let first = files.path().join("first.md");
        let second = files.path().join("second.txt");
        std::fs::write(&first, "# First").unwrap();
        std::fs::write(&second, "Second").unwrap();
        let cache = Cache::local_at(root.path().into());
        let mut state = State::default();
        state.open_local_library(cache.clone());
        poll_until(&mut state, |s| s.can_import_files() && !s.files.busy);
        let mut tx = Tx::default();
        state.drop_files(&[first.clone(), second.clone()], &mut tx);
        let (workspace, input, first_id) = state.files.incoming.pop_front().unwrap();
        let second_id = state.files.incoming.front().unwrap().2.clone();
        // Interrupt after the first snapshot commits and before the receipt is removed.
        stage_input(&cache, &|| true, true, workspace, input, first_id.clone()).unwrap();
        assert!(state.is_local_library());
        assert!(state.imports_waiting_for_disk());

        assert_eq!(edit_local_intake(cache.root.as_deref(), |entries| Ok(entries.len())).unwrap(), 2);
        drop(state);
        std::fs::remove_file(first).unwrap();
        // The second file has a receipt and has not been copied yet.
        let mut reopened = State::default();
        reopened.open_local_library(cache.clone());
        poll_until(&mut reopened, |s| s.library.documents.len() == 2);
        assert!(reopened.library.document(&first_id).is_some());
        assert!(reopened.library.document(&second_id).is_some());
        assert!(edit_local_intake(cache.root.as_deref(), |entries| Ok(entries.is_empty())).unwrap());
    }

    #[test]
    fn unavailable_local_intake_surfaces_after_restart_and_can_be_retried() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("source.txt");
        std::fs::write(&file, "Recoverable content").unwrap();
        let cache = Cache::local_at(root.path().into());
        let open = || {
            let mut state = State::default();
            state.open_local_library(cache.clone());
            poll_until(&mut state, |s| s.can_import_files() && !s.files.busy);
            state
        };
        let mut state = open();
        let mut tx = Tx::default();
        state.drop_files(std::slice::from_ref(&file), &mut tx);
        let id = state.files.incoming.front().unwrap().2.clone();
        drop(state);
        std::fs::remove_file(&file).unwrap();

        let failed = |state: &State| state.import_feedback.get(&id)
            .is_some_and(|entry| entry.phase == Phase::Failed && entry.retryable);
        let mut state = open();
        poll_until(&mut state, failed);
        drop(state);
        let mut reopened = open();
        assert!(failed(&reopened));
        assert!(reopened.import_feedback.notice.is_some());
        assert!(reopened.files.incoming.is_empty());
        std::fs::write(&file, "Recoverable content").unwrap();
        reopened.retry_file_import(&id, &mut tx);
        poll_until(&mut reopened, |state| state.library.document(&id).is_some());
    }

    #[test]
    fn discarding_failed_local_imports_reclaims_queue_capacity_across_reopen() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(root.path().into());
        let missing = root.path().join("Missing.md");
        let available = root.path().join("Available.md");
        std::fs::write(&available, "# Next import").unwrap();
        let open = || {
            let mut state = State::default();
            state.open_local_library(cache.clone());
            poll_until(&mut state, |s| s.can_import_files() && s.files.loaded && !s.files.busy);
            state
        };
        let mut state = open();
        state.drop_files(&[missing.clone()], &mut Tx::default());
        let missing_id = state.files.incoming.front().unwrap().2.clone();
        poll_until(&mut state, |s| s.files.intake_failures.contains(&missing_id));
        let workspace = state.capture_workspace().unwrap();
        let bytes = [0xff];
        let staged = Pending {
            id: request_id(),
            workspace: workspace.clone(),
            file_name: "Damaged.txt".into(),
            mime_type: "text/plain".into(),
            file_size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect(),
            analyze_image_locally: false,
            image_analysis: None,
            extracted_text: None,
            pdf_reading: None,
            uploaded: false,
            error: Some("Invalid UTF-8".into()),
        };
        cache.access(&|| true, |s| s.stage_import(&staged, &bytes)).unwrap();
        edit_local_intake(cache.root.as_deref(), |entries| {
            entries.push(LocalIntake {
                id: staged.id.clone(), workspace: workspace.clone(), path: available.clone(), error: None,
            });
            entries.extend((2..64).map(|i| LocalIntake {
                id: format!("failed-{i}"), workspace: workspace.clone(), path: missing.clone(), error: Some("Missing file".into()),
            }));
            Ok(())
        }).unwrap();
        drop(state);

        let mut state = open();
        let mut tx = Tx::default();
        state.drop_files(std::slice::from_ref(&available), &mut tx);
        assert!(state.files.incoming.is_empty());
        assert!(state.import_feedback.rejection.as_ref().unwrap().1.contains("queue is full"));
        state.import_feedback.dismiss();
        state.import_feedback.rejection = None;
        let mut runtime = rune::Runtime::new(state, crate::ui::view, (1120.0, 760.0), rune::Env::new(false, 1.0));
        click(&mut runtime, "import-discard-failed-63");
        poll_until(&mut runtime.state, |s| s.import_feedback.get("failed-63").is_none());
        runtime.state.drop_files(std::slice::from_ref(&available), &mut tx);
        let available_id = runtime.state.files.incoming.front().unwrap().2.clone();
        poll_until(&mut runtime.state, |s| s.library.document(&available_id).is_some());

        runtime.state.discard_file_import(&staged.id, &mut tx);
        runtime.state.retry_file_import(&staged.id, &mut tx);
        assert!(runtime.state.files.retry.is_empty());
        poll_until(&mut runtime.state, |s| s.import_feedback.get(&staged.id).is_none());
        cache.access(&|| true, |s| {
            assert!(s.pending_imports()?.is_empty());
            assert!(s.import_bytes(&staged).is_err());
            Ok(())
        }).unwrap();
        drop(runtime);

        let reopened = open();
        assert!(reopened.import_feedback.get("failed-63").is_none());
        assert!(reopened.import_feedback.get(&staged.id).is_none());
        assert!(reopened.library.document(&staged.id).is_none());
        assert!(reopened.library.document(&available_id).is_some());
        assert!(reopened.import_feedback.get(&missing_id).is_some());
    }

    #[test]
    fn receipts_keep_a_single_slot_through_cache_recovery_offline_and_server_acknowledgement() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut tx = Tx::default();
        state.drop_files(&[PathBuf::from("/fixtures/report.pdf")], &mut tx);
        let id = state.files.incoming.pop_front().unwrap().2;
        let file = Pending {
            id: id.clone(),
            workspace: "personal".into(),
            file_name: "report.pdf".into(),
            mime_type: "application/pdf".into(),
            file_size: 100,
            sha256: "sample".into(),
            analyze_image_locally: false,
            image_analysis: None,
            extracted_text: None,
            pdf_reading: None,
            uploaded: false,
            error: None,
        };
        state.file_import_finished(
            Finished {
                receipt: Some((id.clone(), false)),
                pending: Some(vec![file.clone()]),
                intake: Vec::new(),
                saved: None,
                error: None,
                discard: None,
            },
            &mut tx,
        );
        assert_eq!(state.import_feedback.get(&id).unwrap().phase, Phase::Queued);
        let document = Document {
            id: "server-report".into(),
            title: "report".into(),
            kind: "text_document".into(),
            workspace_id: Some("personal".into()),
            ..Default::default()
        };
        state.import_feedback.prepared(&id, document.id.clone());
        state.library.insert_document(document.clone());
        assert!(!state.library_entries().iter().any(|entry| matches!(entry, crate::import_feedback::LibraryEntry::Document(d, _) if d.id == document.id)));
        state.file_import_finished(
            Finished {
                receipt: Some((id.clone(), true)),
                pending: Some(vec![file]),
                intake: Vec::new(),
                saved: None,
                error: Some(ApiError::Network),
                discard: None,
            },
            &mut tx,
        );
        assert_eq!(
            state.import_feedback.get(&id).unwrap().phase,
            Phase::Offline
        );
        assert!(state.import_feedback.get(&id).unwrap().retryable);
        state.retry_file_import(&id, &mut tx);
        assert_eq!(state.files.retry.pop_front().as_deref(), Some(id.as_str()));
        state.file_import_finished(
            Finished {
                receipt: Some((id.clone(), true)),
                pending: Some(vec![]),
                intake: Vec::new(),
                saved: Some(Saved::Cloud(
                    client::LinkStatus {
                        user_id: "preview".into(),
                        document: document.clone(),
                        stage: "completed".into(),
                        error: None,
                    },
                    "source".into(),
                )),
                error: None,
                discard: None,
            },
            &mut tx,
        );
        assert_eq!(state.import_feedback.get(&id).unwrap().phase, Phase::Ready);
        let entries = state.library_entries();
        assert_eq!(entries[0].key(), id);
        assert!(
            matches!(entries[0], crate::import_feedback::LibraryEntry::Document(d, _) if d.id == document.id)
        );
        assert_eq!(entries.iter().filter(|entry| entry.key() == id).count(), 1);
    }

    /// An isolated paired development account and synthetic file are supplied by the caller.
    #[test]
    #[ignore = "requires an isolated development session and a synthetic file"]
    fn file_import_live_smoke() {
        let session: client::Session = serde_json::from_str(
            &std::env::var("SAVIT_FILE_IMPORT_SESSION").expect("verification session"),
        )
        .unwrap();
        let path =
            PathBuf::from(std::env::var("SAVIT_FILE_IMPORT_PATH").expect("synthetic file path"));
        let needle = std::env::var("SAVIT_FILE_IMPORT_NEEDLE").expect("expected OCR text");
        let manifest = client::manifest(&session, None).unwrap();
        let workspaces = manifest.workspaces.unwrap();
        let workspace = workspaces[0].id.clone();
        let cache = Cache::for_session(&session).unwrap();
        let mut state = State::default();
        state.connection.session = Some(session.clone());
        state.library.workspaces = workspaces;
        state.library.workspace = Some(workspace.clone());
        state.drop_files(&[path], &mut Tx::default());
        assert_eq!(state.files.incoming.len(), 1);
        let deadline = Instant::now() + Duration::from_secs(240);
        let mut saved_id = None;
        while Instant::now() < deadline {
            state.poll_file_imports(&mut Tx::default());
            while let Ok((_, event)) = state.receiver.try_recv() {
                match event {
                    Event::FileImport(value) => {
                        if let Some(error) = &value.error {
                            panic!("Import failed: {}", error.message());
                        }
                        if let Some(Saved::Cloud(status, _)) = &value.saved {
                            saved_id = Some(status.document.id.clone());
                        }
                        state.file_import_finished(value, &mut Tx::default());
                    }
                    Event::LinkProgress(status) => {
                        state.capture_progress(status, &mut Tx::default())
                    }
                    _ => {}
                }
            }
            if let Some(id) = &saved_id {
                if let Some(import) = state.capture.imports.get(id)
                    && import.stage == "failed"
                {
                    panic!(
                        "Extraction failed: {}",
                        import.error.as_deref().unwrap_or("unknown error")
                    );
                }
                let sources = client::sources(&session, std::slice::from_ref(id)).unwrap();
                if let Some(source) = sources.sources.first()
                    && source.ready
                {
                    let text = source.content.as_ref().unwrap();
                    assert!(
                        text.to_lowercase().contains(&needle.to_lowercase()),
                        "Expected phrase missing from extracted source"
                    );
                    crate::sync::run(
                        &crate::sync::HttpRemote(session.clone()),
                        &cache,
                        None,
                        &|| true,
                        &|_| {},
                    )
                    .unwrap();
                    cache
                        .access(&|| true, |s| {
                            assert_eq!(
                                s.search_source(&needle, Some(&workspace), false, 20)?,
                                vec![id.clone()]
                            );
                            assert!(s.pending_imports()?.is_empty());
                            Ok(())
                        })
                        .unwrap();
                    println!(
                        "Verified native staging, R2 upload, extraction, queue completion and desktop FTS"
                    );
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(2000));
        }
        panic!("File did not become searchable before the verification deadline");
    }
}
