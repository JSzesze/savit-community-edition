//! Original binaries: on-demand, account-scoped disk storage and native preview.
use crate::{
    ApiError, Cache, Event, State,
    client::{self, OriginalFile},
    store::OriginalStage,
};
use rune::Tx;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub file: OriginalFile,
    pub revision: String,
    pub sequence: u64,
    pub pinned: bool,
    pub local_path: Option<PathBuf>,
    pub preview_path: Option<PathBuf>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub document: String,
    pub version: String,
    pub serial: u64,
    pub open: bool,
    pub pin: Option<bool>,
}
pub(crate) struct Entry {
    pub snapshot: Snapshot,
    pub busy: bool,
    pub error: Option<String>,
    pub received: u64,
    pub total: Option<u64>,
    request: Option<Request>,
    retry: Instant,
    cancel: Arc<AtomicBool>,
    pin_after: Option<bool>,
}
#[derive(Default)]
pub(crate) struct Originals {
    pub entries: HashMap<String, Entry>,
    queue: VecDeque<Request>,
    running: HashSet<u64>,
    serial: u64,
}

impl State {
    pub(crate) fn imported_image_key(&self, document: &crate::Document) -> Option<String> {
        if !crate::library_filter::LibraryFilter::IMAGES.matches(document) || document.trashed_at.is_some() {
            return None;
        }
        let snapshot = &self.originals.entries.get(&document.id)?.snapshot;
        (snapshot.file.mime_type.starts_with("image/")
            && (document.sidecar_revision.is_empty() || document.sidecar_revision == snapshot.revision))
            .then(|| crate::assets::imported_image_key(&document.id, &snapshot.file.version))
    }

    pub(crate) fn original_snapshots(&mut self, values: Vec<Snapshot>) {
        let mut images_changed = false;
        for mut snapshot in values {
            let id = snapshot.file.document_id.clone();
            if !self.library.documents.iter().any(|d| {
                d.id == id
                    && d.trashed_at.is_none()
                    && (d.sidecar_revision.is_empty() || d.sidecar_revision == snapshot.revision)
            }) {
                continue;
            }
            if snapshot.file.mime_type.starts_with("image/") {
                images_changed |= self.originals.entries.get(&id).is_none_or(|entry| {
                    snapshot.sequence >= entry.snapshot.sequence
                        && (entry.snapshot.file.version != snapshot.file.version
                            || entry.snapshot.revision != snapshot.revision
                            || entry.snapshot.local_path != snapshot.local_path)
                });
            }
            let mut pin_after = None;
            if let Some(entry) = self.originals.entries.get_mut(&id) {
                if snapshot.sequence < entry.snapshot.sequence {
                    continue;
                }
                if entry.snapshot.file.version == snapshot.file.version {
                    if let Some(pin) = entry
                        .pin_after
                        .or_else(|| entry.request.as_ref().and_then(|r| r.pin))
                    {
                        snapshot.pinned = pin;
                    }
                    entry.snapshot = snapshot;
                    continue;
                }
                entry.cancel.store(true, Ordering::SeqCst);
                pin_after = entry
                    .pin_after
                    .take()
                    .or_else(|| entry.request.as_ref().and_then(|r| r.pin));
                if let Some(pin) = pin_after {
                    snapshot.pinned = pin;
                }
            }
            self.originals.entries.insert(
                id,
                Entry {
                    snapshot,
                    busy: false,
                    error: None,
                    received: 0,
                    total: None,
                    request: None,
                    retry: Instant::now(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    pin_after,
                },
            );
        }
        if images_changed {
            if self.is_gallery() {
                if let Some(style) = self.gallery.image_style {
                    self.request_gallery_images(self.gallery.visible.clone(), style);
                }
            } else {
                self.request_reader_images();
            }
        }
    }
    pub(crate) fn forget_original(&mut self, document: &str) {
        if let Some(entry) = self.originals.entries.remove(document) {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }
    pub(crate) fn prune_originals(&mut self) {
        let removed: Vec<_> = self
            .originals
            .entries
            .keys()
            .filter(|id| {
                !self
                    .library
                    .documents
                    .iter()
                    .any(|d| &d.id == *id && d.trashed_at.is_none())
            })
            .cloned()
            .collect();
        for id in removed {
            self.forget_original(&id);
        }
    }
    pub(crate) fn can_open_original(&self, document: &str) -> bool {
        if self.library.trash
            || !self
                .library
                .documents
                .iter()
                .any(|d| d.id == document && d.trashed_at.is_none())
        {
            return false;
        }
        if let Some(entry) = self.originals.entries.get(document) {
            return !entry.busy
                && (entry.snapshot.local_path.is_some()
                    || (!self.is_local_library() && !self.sync.offline));
        }
        self.library
            .documents
            .iter()
            .find(|d| d.id == document)
            .and_then(crate::menus::source_url)
            .is_some()
    }
    pub(crate) fn open_original(&mut self, tx: &mut Tx) {
        if let Some(id) = self.reader.selected.clone() {
            self.open_document_original(&id, tx);
        }
    }
    pub(crate) fn open_document_original(&mut self, document: &str, tx: &mut Tx) {
        if !self.can_open_original(document) {
            return;
        }
        if self.originals.entries.contains_key(document) {
            self.request_original(document.into(), true, None, tx);
            return;
        }
        if let Some(url) = self
            .library
            .documents
            .iter()
            .find(|d| d.id == document)
            .and_then(crate::menus::source_url)
        {
            client::open_link(url);
        }
    }
    pub(crate) fn open_book_pdf_page(&self, document: &str, page: usize) {
        if page == 0 || self.demo || self.sync.offline || !self.can_open_original(document) {
            return;
        }
        let Some(session) = self.connection.session.clone() else { return; };
        let Some(entry) = self.originals.entries.get(document) else { return; };
        let file = entry.snapshot.file.clone();
        if file.mime_type != "application/pdf" {
            return;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            if let Ok(ticket) = client::original_pdf_preview(&session, &file)
                && ticket.file.document_id == file.document_id
                && ticket.file.id == file.id
                && ticket.file.version == file.version
                && session.user.id.as_deref() == Some(ticket.user_id.as_str())
                && let Ok(mut url) = reqwest::Url::parse(&ticket.url)
                && url.scheme() == "https"
                && worker.active()
            {
                url.set_fragment(Some(&format!("page={page}")));
                client::open_link(url.as_str());
            }
        });
    }
    pub(crate) fn request_original(
        &mut self,
        document: String,
        open: bool,
        pin: Option<bool>,
        tx: &mut Tx,
    ) {
        if self.library.trash || (self.is_local_library() && pin.is_some()) {
            return;
        }
        if self.demo {
            if let Some(pin) = pin
                && let Some(entry) = self.originals.entries.get_mut(&document)
            {
                entry.snapshot.pinned = pin;
                tx.instant();
            }
            return;
        }
        let Some(entry) = self.originals.entries.get_mut(&document) else {
            return;
        };
        if entry.busy {
            if let Some(pin) = pin {
                entry.pin_after = Some(pin);
                entry.snapshot.pinned = pin;
                if !pin && entry.request.as_ref().is_some_and(|r| !r.open) {
                    entry.cancel.store(true, Ordering::SeqCst);
                }
                tx.instant();
            }
            return;
        }
        self.originals.serial += 1;
        let request = Request {
            document,
            version: entry.snapshot.file.version.clone(),
            serial: self.originals.serial,
            open,
            pin,
        };
        entry.busy = true;
        entry.error = None;
        entry.received = 0;
        entry.total = entry.snapshot.file.size;
        entry.request = Some(request.clone());
        if let Some(pin) = pin {
            entry.snapshot.pinned = pin;
        }
        entry.cancel = Arc::new(AtomicBool::new(false));
        self.originals.queue.push_back(request);
        self.menu_signature.clear();
        tx.instant();
        tx.wake_after(Duration::ZERO);
    }
    pub(crate) fn poll_originals(&mut self, tx: &mut Tx) -> bool {
        if self.demo || self.connection.busy {
            return false;
        }
        let Some(cache) = self.library_cache() else {
            return false;
        };
        let session = self.connection.session.clone();
        let download = session.is_some() && !self.sync.offline;
        let pins: Vec<_> = self
            .originals
            .entries
            .iter_mut()
            .filter_map(|(id, e)| {
                if !e.busy {
                    e.pin_after.take().map(|pin| (id.clone(), pin))
                } else {
                    None
                }
            })
            .collect();
        for (id, pin) in pins {
            self.request_original(id, false, Some(pin), tx);
        }
        if download {
            let pending: Vec<_> = self
                .originals
                .entries
                .iter()
                .filter(|(_, e)| {
                    e.snapshot.pinned
                        && e.snapshot.local_path.is_none()
                        && !e.busy
                        && Instant::now() >= e.retry
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in pending {
                self.request_original(id, false, None, tx);
            }
        }
        let mut changed = false;
        while self.originals.running.len() < 2 {
            let Some(request) = self.originals.queue.pop_front() else {
                break;
            };
            let Some(entry) = self.originals.entries.get(&request.document) else {
                continue;
            };
            if entry.request.as_ref() != Some(&request) {
                continue;
            }
            let file = entry.snapshot.file.clone();
            let cancel = entry.cancel.clone();
            let worker = self.worker();
            let session = session.clone();
            let cache = cache.clone();
            self.originals.running.insert(request.serial);
            changed = true;
            std::thread::spawn(move || {
                let result = run_with_ticket(
                    &cache,
                    &file,
                    &request,
                    download,
                    &|| worker.active() && !cancel.load(Ordering::SeqCst),
                    &|bytes, total| {
                        worker.send(Event::OriginalProgress(request.clone(), bytes, total))
                    },
                    &|| {
                        let session = session.as_ref().ok_or(ApiError::Unauthorized)?;
                        client::original_ticket(session, &file)
                    },
                );
                if result.is_err() && worker.active()
                    && let Ok(Some(values)) = cache.access(&|| worker.active(), |s| s.load_originals())
                {
                    worker.send(Event::OriginalSnapshots(values));
                }
                worker.send(Event::OriginalFinished(request, result));
            });
        }
        if session.is_some() && self
            .originals
            .entries
            .values()
            .any(|e| e.snapshot.pinned && e.snapshot.local_path.is_none() && !e.busy)
        {
            tx.wake_after(Duration::from_secs(60));
        }
        changed
    }
    pub(crate) fn original_progress(&mut self, request: Request, bytes: u64, total: Option<u64>) {
        if let Some(entry) = self.originals.entries.get_mut(&request.document)
            && entry.request.as_ref() == Some(&request)
        {
            entry.received = bytes;
            entry.total = total;
        }
    }
    pub(crate) fn original_finished(
        &mut self,
        request: Request,
        result: Result<Vec<Snapshot>, ApiError>,
        tx: &mut Tx,
    ) {
        self.originals.running.remove(&request.serial);
        if !self
            .originals
            .entries
            .get(&request.document)
            .is_some_and(|e| e.request.as_ref() == Some(&request))
        {
            return;
        }
        let mut pin_after = None;
        if let Some(entry) = self.originals.entries.get_mut(&request.document) {
            entry.busy = false;
            entry.request = None;
            pin_after = entry.pin_after.take();
        }
        match result {
            Ok(values) => {
                self.original_snapshots(values);
                if request.open {
                    if let Some(path) = self
                        .originals
                        .entries
                        .get(&request.document)
                        .and_then(|e| e.snapshot.local_path.as_ref())
                    {
                        // Quick Look previews downloaded content without executing it or editing the saved original.
                        let _ = std::process::Command::new("/usr/bin/qlmanage")
                            .arg("-p")
                            .arg(path)
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn();
                    }
                }
            }
            Err(error) => {
                if matches!(error, ApiError::Unauthorized) {
                    self.fail(error);
                    tx.instant();
                    return;
                }
                if let Some(entry) = self.originals.entries.get_mut(&request.document) {
                    entry.error = Some(error.message());
                    entry.retry = Instant::now() + Duration::from_secs(60);
                }
            }
        }
        if let Some(pin) = pin_after {
            self.request_original(request.document, false, Some(pin), tx);
        }
        tx.instant();
        tx.wake_after(Duration::ZERO);
    }
}

fn run_with_ticket(
    cache: &Cache,
    file: &OriginalFile,
    request: &Request,
    download: bool,
    active: &impl Fn() -> bool,
    progress: &impl Fn(u64, Option<u64>),
    ticket_provider: &impl Fn() -> Result<client::OriginalTicket, ApiError>,
) -> Result<Vec<Snapshot>, ApiError> {
    let snapshots = cache
        .access(active, |s| {
            if let Some(pin) = request.pin {
                s.pin_original(file, pin)?;
            }
            s.load_originals()
        })?
        .ok_or_else(|| ApiError::Other("Download cancelled.".into()))?;
    let current = snapshots
        .iter()
        .find(|s| s.file.document_id == file.document_id && s.file.version == file.version)
        .ok_or_else(|| ApiError::Other("This original changed. Sync and try again.".into()))?;
    if current.local_path.is_some() {
        cache
            .access(active, |s| {
                s.touch_original(file)?;
                s.trim_originals(
                    Some(&file.document_id),
                    crate::store::originals::CACHE_BUDGET,
                )?;
                s.load_originals()
            })?
            .ok_or_else(|| ApiError::Other("Download cancelled.".into()))
    } else if !request.open && !current.pinned {
        cache
            .access(active, |s| {
                s.trim_originals(None, crate::store::originals::CACHE_BUDGET)?;
                s.load_originals()
            })?
            .ok_or_else(|| ApiError::Other("Download cancelled.".into()))
    } else if !download {
        if request.open {
            Err(ApiError::Other("Connect to download this original.".into()))
        } else {
            Ok(snapshots)
        }
    } else {
        let mut result = None;
        for attempt in 0..2 {
            if !active() {
                return Err(ApiError::Other("Download cancelled.".into()));
            }
            let ticket = ticket_provider()?;
            if ticket.user_id != cache.user {
                return Err(ApiError::Unauthorized);
            }
            if ticket.file.document_id != file.document_id
                || ticket.file.id != file.id
                || ticket.file.version != file.version
            {
                return Err(ApiError::Other(
                    "This original changed. Sync and try again.".into(),
                ));
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| ApiError::Other("Could not check download expiry.".into()))?
                .as_millis() as u64;
            if ticket.expires_at <= now {
                if attempt == 0 {
                    continue;
                }
                return Err(ApiError::Other(
                    "The download link expired. Try again.".into(),
                ));
            }
            let url = reqwest::Url::parse(&ticket.url)
                .map_err(|_| ApiError::Other("Invalid original-file download address.".into()))?;
            if url.scheme() != "https"
                || url
                    .host_str()
                    .is_none_or(|h| !h.ends_with(".r2.cloudflarestorage.com"))
                || !url.username().is_empty()
                || url.password().is_some()
                || url.port_or_known_default() != Some(443)
            {
                return Err(ApiError::Other(
                    "Invalid original-file download address.".into(),
                ));
            }
            let response = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(600))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| ApiError::Network)?
                .get(url)
                .send()
                .map_err(|_| ApiError::Network)?;
            if matches!(response.status().as_u16(), 401 | 403) && attempt == 0 {
                continue;
            }
            if !response.status().is_success() {
                return Err(ApiError::Other(
                    "The original could not be downloaded. Try again.".into(),
                ));
            }
            let expected = ticket.file.size.or(response.content_length());
            let stage = cache
                .access(active, |s| s.stage_original(file))?
                .ok_or_else(|| ApiError::Other("Download cancelled.".into()))?;
            result = Some(stream(
                response,
                stage,
                expected,
                file.sha256.as_deref(),
                active,
                progress,
            )?);
            break;
        }
        let (stage, bytes, digest) = result
            .ok_or_else(|| ApiError::Other("The download link expired. Try again.".into()))?;
        cache
            .access(active, |s| {
                s.commit_original(file, stage, bytes, &digest)?;
                s.trim_originals(
                    Some(&file.document_id),
                    crate::store::originals::CACHE_BUDGET,
                )?;
                s.load_originals()
            })?
            .ok_or_else(|| ApiError::Other("Download cancelled.".into()))
    }
}

pub(crate) fn stream(
    mut input: impl Read,
    mut stage: OriginalStage,
    expected: Option<u64>,
    digest: Option<&str>,
    active: &impl Fn() -> bool,
    progress: &impl Fn(u64, Option<u64>),
) -> Result<(OriginalStage, u64, String), ApiError> {
    let limit = crate::store::originals::MAX_FILE_BYTES;
    if expected.is_some_and(|n| n > limit) {
        return Err(ApiError::Other(
            "This original exceeds the supported download size.".into(),
        ));
    }
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    let mut updated = Instant::now();
    loop {
        if !active() {
            return Err(ApiError::Other("Download cancelled.".into()));
        }
        let n = input.read(&mut buffer).map_err(|_| ApiError::Network)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > limit || expected.is_some_and(|n| bytes > n) {
            return Err(ApiError::Other(
                "The original file size did not match. Try again.".into(),
            ));
        }
        stage
            .file
            .write_all(&buffer[..n])
            .map_err(|_| ApiError::Other("Could not save this original on disk.".into()))?;
        hash.update(&buffer[..n]);
        if updated.elapsed() >= Duration::from_millis(150) {
            progress(bytes, expected);
            updated = Instant::now();
        }
    }
    let hash: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if expected.is_some_and(|n| n != bytes)
        || digest.is_some_and(|h| !h.eq_ignore_ascii_case(&hash))
    {
        return Err(ApiError::Other(
            "The original file could not be verified. Try again.".into(),
        ));
    }
    progress(bytes, expected);
    Ok((stage, bytes, hash))
}

#[cfg(test)]
mod tests;

/// Exercise the real disk/download boundary with an ephemeral ticket on stdin.
/// Emits aggregate results only; neither URL, credentials nor document text are logged.
pub(crate) fn verify() -> Result<(), ApiError> {
    #[derive(serde::Deserialize)]
    struct Input {
        api: String,
        user: String,
        ticket: client::OriginalTicket,
    }
    let mut input = String::new();
    std::io::stdin()
        .take(32768)
        .read_to_string(&mut input)
        .map_err(|_| ApiError::Other("Cannot read verification input.".into()))?;
    let input: Input = serde_json::from_str(&input)
        .map_err(|_| ApiError::Other("Invalid verification input.".into()))?;
    let cache = Cache {
        api: input.api,
        user: input.user,
        root: None,
    };
    let file = &input.ticket.file;
    let before = cache
        .access(&|| true, |s| s.load_originals())?
        .unwrap_or_default();
    let cached = before.iter().any(|s| {
        s.file.version == file.version
            && s.file.document_id == file.document_id
            && s.local_path.is_some()
    });
    let request = Request {
        document: file.document_id.clone(),
        version: file.version.clone(),
        serial: 1,
        open: true,
        pin: None,
    };
    let rows = run_with_ticket(&cache, file, &request, true, &|| true, &|_, _| {}, &|| {
        Ok(input.ticket.clone())
    })?;
    let path = rows
        .iter()
        .find(|s| s.file == *file)
        .and_then(|s| s.local_path.as_ref())
        .ok_or_else(|| ApiError::Other("No saved original after download.".into()))?;
    let bytes = std::fs::metadata(path)
        .map_err(|_| ApiError::Other("No cached file.".into()))?
        .len();
    let start = Instant::now();
    run_with_ticket(&cache, file, &request, false, &|| true, &|_, _| {}, &|| {
        panic!("Cached original requested a ticket")
    })?;
    println!(
        "{}",
        serde_json::json!({"downloaded":!cached,"bytes":bytes,"offlineReopen":true,"offlineTicketRequests":0,"offlineMs":start.elapsed().as_secs_f64()*1000.0})
    );
    Ok(())
}
