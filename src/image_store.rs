//! Account-scoped images. Selection changes replace interest, never ownership:
//! an in-flight decode is retained even after its article leaves the screen.
use crate::{Event, Worker, assets, sync::Cache, thumbnails};
use rune::{Image, ImageCache, Waker};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_QUEUE: usize = 48;
const MAX_READY: usize = 48;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const RETRY_AFTER: Duration = Duration::from_secs(60);
type Fetch = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;
type Active = Arc<dyn Fn() -> bool + Send + Sync>;
type Changed = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Original(String),
    Thumbnail(String, thumbnails::Style),
    Icon(String, bool),
}
impl Key {
    pub fn original(url: impl Into<String>) -> Self {
        Self::Original(url.into())
    }
    pub fn thumbnail(url: impl Into<String>, style: thumbnails::Style) -> Self {
        Self::Thumbnail(url.into(), style)
    }
    fn url(&self) -> &str {
        match self {
            Self::Original(url) | Self::Thumbnail(url, _) | Self::Icon(url, _) => url,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Consumer {
    Reader,
    Gallery,
    Icons,
    Preview,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Missing,
    Queued,
    Loading,
    Ready,
    Failed,
    Evicted,
}
#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub image: Option<Image>,
    pub dimensions: Option<[u32; 2]>,
    pub phase: Phase,
}
/// A stable layout slot may outlive its decoded pixels. The transparent image
/// is only a renderer adapter; Snapshot continues to report actual readiness.
#[derive(Clone)]
pub(crate) struct Presentation {
    pub image: Image,
    pub dimensions: [u32; 2],
}
#[derive(Default)]
struct Entry {
    value: Snapshot,
    touched: u64,
    failed_at: Option<Instant>,
}
#[derive(Default)]
struct Core {
    entries: HashMap<Key, Entry>,
    reader: HashSet<Key>,
    gallery: HashSet<Key>,
    icons: HashSet<Key>,
    preview: HashSet<Key>,
    pending: VecDeque<String>,
    busy: HashSet<String>,
    stopped: bool,
    clock: u64,
}
impl Core {
    fn pinned(&self, key: &Key) -> bool {
        self.reader.contains(key)
            || self.gallery.contains(key)
            || self.icons.contains(key)
            || self.preview.contains(key)
    }
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }
    fn trim(&mut self) {
        loop {
            let ready = self
                .entries
                .values()
                .filter(|e| e.value.image.is_some())
                .count();
            let pixels: u64 = self
                .entries
                .values()
                .filter(|e| e.value.image.is_some())
                .filter_map(|e| e.value.dimensions)
                .map(|[w, h]| u64::from(w) * u64::from(h))
                .sum();
            if ready <= MAX_READY && pixels <= MAX_PIXELS {
                break;
            }
            let oldest = self
                .entries
                .iter()
                .filter(|(key, e)| !self.pinned(key) && e.value.image.is_some())
                .min_by_key(|(_, e)| e.touched)
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else {
                break;
            };
            let entry = self.entries.get_mut(&key).unwrap();
            entry.value.image = None;
            entry.value.phase = Phase::Evicted;
        }
        // Dimensions survive pixel eviction. Only old, unpinned, idle metadata
        // is removed; active request sets themselves have fixed small bounds.
        while self.entries.len() > MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .filter(|(key, e)| {
                    !self.pinned(key) && !matches!(e.value.phase, Phase::Queued | Phase::Loading)
                })
                .min_by_key(|(_, e)| e.touched)
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else {
                break;
            };
            self.entries.remove(&key);
        }
    }
    fn enqueue(&mut self, url: &str) -> bool {
        if self.busy.contains(url) || self.pending.iter().any(|old| old == url) {
            return true;
        }
        if self.pending.len() == MAX_QUEUE {
            // Prefer current interests over jobs that have not started yet.
            let discard = self.pending.iter().position(|old| {
                !self
                    .entries
                    .keys()
                    .any(|key| key.url() == old && self.pinned(key))
            });
            if let Some(index) = discard {
                let old = self.pending.remove(index).unwrap();
                for (key, entry) in &mut self.entries {
                    if key.url() == old && entry.value.phase == Phase::Queued {
                        entry.value.phase = Phase::Missing;
                    }
                }
            } else {
                return false;
            }
        }
        self.pending.push_back(url.to_owned());
        true
    }
    fn prune_pending(&mut self) {
        let wanted: HashSet<_> = self
            .reader
            .iter()
            .chain(&self.gallery)
            .chain(&self.icons)
            .chain(&self.preview)
            .map(|key| key.url().to_owned())
            .collect();
        self.pending.retain(|url| wanted.contains(url));
        let pending: HashSet<_> = self.pending.iter().cloned().collect();
        for (key, entry) in &mut self.entries {
            if entry.value.phase == Phase::Queued
                && !pending.contains(key.url())
                && !self.busy.contains(key.url())
            {
                entry.value.phase = Phase::Missing;
            }
        }
    }
}

pub(crate) struct Store {
    core: Arc<(Mutex<Core>, Condvar)>,
    // Rune's cache holds weak entries. Entry is the sole persistent strong owner.
    _decoder: Arc<ImageCache>,
    placeholder: Image,
}
impl Store {
    pub fn new(cache: Cache, worker: Worker, waker: Waker, session: Option<crate::client::Session>) -> Self {
        let active_worker = worker.clone();
        let fetch_worker = worker.clone();
        let fetch_cache = cache.clone();
        Self::spawn(
            cache,
            Arc::new(ImageCache::new(waker)),
            Arc::new(move || active_worker.active()),
            Arc::new(move || worker.send(Event::ImagesChanged)),
            Arc::new(move |key| {
                assets::fetch_reader_image(session.as_ref(), &fetch_cache, &|| fetch_worker.active(), key)
            }),
        )
    }
    fn spawn(
        cache: Cache,
        decoder: Arc<ImageCache>,
        active: Active,
        changed: Changed,
        fetch: Fetch,
    ) -> Self {
        let core = Arc::new((Mutex::new(Core::default()), Condvar::new()));
        let placeholder = placeholder(&decoder);
        for index in 0..2 {
            let (core, cache, decoder, active, changed, fetch) = (
                core.clone(),
                cache.clone(),
                decoder.clone(),
                active.clone(),
                changed.clone(),
                fetch.clone(),
            );
            let _ = std::thread::Builder::new()
                .name(format!("savit-images-{index}"))
                .spawn(move || run(core, cache, decoder, active, changed, fetch));
        }
        Self {
            core,
            _decoder: decoder,
            placeholder,
        }
    }
    /// Replaces interest and pins. It performs no disk, HTTP or decoding work.
    pub fn set_requests(&self, consumer: Consumer, keys: impl IntoIterator<Item = Key>) {
        let mut core = self.core.0.lock().unwrap();
        if core.stopped {
            return;
        }
        let limit = match consumer {
            Consumer::Reader => 17, // A social avatar can accompany the sixteen article images.
            Consumer::Gallery => 48,
            Consumer::Icons => 96,
            Consumer::Preview => 4,
        };
        let keys: Vec<_> = keys
            .into_iter()
            .filter(|key| !key.url().is_empty())
            .take(limit)
            .collect();
        let previous = match consumer {
            Consumer::Reader => std::mem::take(&mut core.reader),
            Consumer::Gallery => std::mem::take(&mut core.gallery),
            Consumer::Icons => std::mem::take(&mut core.icons),
            Consumer::Preview => std::mem::take(&mut core.preview),
        };
        match consumer {
            Consumer::Reader => core.reader = keys.iter().cloned().collect(),
            Consumer::Gallery => core.gallery = keys.iter().cloned().collect(),
            Consumer::Icons => core.icons = keys.iter().cloned().collect(),
            Consumer::Preview => core.preview = keys.iter().cloned().collect(),
        }
        core.prune_pending();
        for key in keys {
            let touched = core.tick();
            let entry = core.entries.entry(key.clone()).or_default();
            entry.touched = touched;
            let retry = entry.value.phase == Phase::Failed
                && entry
                    .failed_at
                    .is_some_and(|at| at.elapsed() >= RETRY_AFTER);
            let reactivate = entry.value.phase == Phase::Evicted && !previous.contains(&key);
            if entry.value.phase == Phase::Missing || retry || reactivate {
                entry.value.phase = Phase::Queued;
            }
            if entry.value.phase == Phase::Queued && !core.enqueue(key.url()) {
                core.entries.get_mut(&key).unwrap().value.phase = Phase::Missing;
            }
        }
        core.trim();
        self.core.1.notify_all();
    }
    pub fn clear_requests(&self, consumer: Consumer) {
        self.set_requests(consumer, std::iter::empty());
    }
    pub fn get_snapshot(&self, key: &Key) -> Snapshot {
        let mut core = self.core.0.lock().unwrap();
        let touched = core.tick();
        core.entries
            .get_mut(key)
            .map(|entry| {
                entry.touched = touched;
                entry.value.clone()
            })
            .unwrap_or_default()
    }
    /// Short-lived handles for a view, drawn from its existing request set.
    /// No Markdown parsing, loading, or second retained image cache is needed.
    pub fn presentation_images(&self, consumer: Consumer) -> HashMap<String, Presentation> {
        let mut core = self.core.0.lock().unwrap();
        let keys: Vec<_> = match consumer {
            Consumer::Reader => &core.reader,
            Consumer::Gallery => &core.gallery,
            Consumer::Icons => &core.icons,
            Consumer::Preview => &core.preview,
        }
        .iter()
        .filter(|key| {
            matches!(
                (consumer, key),
                (Consumer::Reader, Key::Original(_)) | (Consumer::Gallery, Key::Thumbnail(_, _))
            )
        })
        .cloned()
        .collect();
        keys.into_iter()
            .filter_map(|key| {
                let touched = core.tick();
                let entry = core.entries.get_mut(&key)?;
                entry.touched = touched;
                let dimensions = entry.value.dimensions?;
                Some((
                    key.url().to_owned(),
                    Presentation {
                        image: entry
                            .value
                            .image
                            .clone()
                            .unwrap_or_else(|| self.placeholder.clone()),
                        dimensions,
                    },
                ))
            })
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        let decoder = Arc::new(ImageCache::new(Arc::new(|| {})));
        let placeholder = placeholder(&decoder);
        Self {
            core: Arc::new((Mutex::new(Core::default()), Condvar::new())),
            _decoder: decoder,
            placeholder,
        }
    }
    #[cfg(test)]
    pub(crate) fn with_fetch_for_tests(cache: Cache, worker: Worker, fetch: Fetch) -> Self {
        let active_worker = worker.clone();
        let wake = worker.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
        Self::spawn(
            cache,
            Arc::new(ImageCache::new(wake)),
            Arc::new(move || active_worker.active()),
            Arc::new(move || worker.send(Event::ImagesChanged)),
            fetch,
        )
    }
    #[cfg(test)]
    pub(crate) fn insert_ready(&self, key: Key, image: Image) {
        let dimensions = image.size().expect("seed image must already be decoded");
        complete(&self.core, &key, Some((image, dimensions)));
    }
    #[cfg(test)]
    pub(crate) fn insert_failed(&self, key: Key) {
        complete(&self.core, &key, None);
    }
    #[cfg(test)]
    pub(crate) fn requested_keys(&self, consumer: Consumer) -> Vec<Key> {
        let core = self.core.0.lock().unwrap();
        match consumer {
            Consumer::Reader => &core.reader,
            Consumer::Gallery => &core.gallery,
            Consumer::Icons => &core.icons,
            Consumer::Preview => &core.preview,
        }
        .iter()
        .cloned()
        .collect()
    }
}
fn placeholder(decoder: &ImageCache) -> Image {
    let image = decoder.rgba(1, 1, vec![0; 4]);
    image.wait().expect("valid transparent pixel");
    image
}
impl Drop for Store {
    fn drop(&mut self) {
        let mut core = self.core.0.lock().unwrap();
        core.stopped = true;
        core.pending.clear();
        core.reader.clear();
        core.gallery.clear();
        core.icons.clear();
        core.preview.clear();
        core.entries.clear();
        // Window teardown does not wait for HTTP. Cache::access checks stopped
        // again under the account lifecycle lock before any eventual disk write.
        self.core.1.notify_all();
    }
}
fn complete(core: &Arc<(Mutex<Core>, Condvar)>, key: &Key, result: Option<(Image, [u32; 2])>) {
    let mut core = core.0.lock().unwrap();
    if core.stopped {
        return;
    }
    let touched = core.tick();
    let entry = core.entries.entry(key.clone()).or_default();
    entry.touched = touched;
    match result {
        Some((image, dimensions)) => {
            entry.value.dimensions = Some(dimensions);
            if u64::from(dimensions[0]) * u64::from(dimensions[1]) <= MAX_PIXELS {
                entry.value.image = Some(image);
                entry.value.phase = Phase::Ready;
                entry.failed_at = None;
            } else {
                entry.value.image = None;
                entry.value.phase = Phase::Failed;
                // Oversize is a terminal decode limitation, not a network retry.
                entry.failed_at = None;
            }
        }
        None => {
            entry.value.image = None;
            entry.value.phase = Phase::Failed;
            entry.failed_at = Some(Instant::now());
        }
    }
    core.trim();
}
fn run(
    core: Arc<(Mutex<Core>, Condvar)>,
    cache: Cache,
    decoder: Arc<ImageCache>,
    active: Active,
    changed: Changed,
    fetch: Fetch,
) {
    loop {
        let url = {
            let mut state = core.0.lock().unwrap();
            while state.pending.is_empty() && !state.stopped && active() {
                state = core.1.wait(state).unwrap();
            }
            if state.stopped || !active() {
                return;
            }
            // Reading pixels take precedence over gallery covers and site identities.
            let next = state
                .pending
                .iter()
                .position(|url| state.reader.iter().any(|key| key.url() == url))
                .or_else(|| {
                    state
                        .pending
                        .iter()
                        .position(|url| state.gallery.iter().any(|key| key.url() == url))
                })
                .unwrap_or(0);
            let url = state.pending.remove(next).unwrap();
            state.busy.insert(url.clone());
            url
        };
        let is_active = || active() && !core.0.lock().unwrap().stopped;
        let mut original: Option<Arc<[u8]>> = None;
        let mut attempted_original = false;
        let mut cached_original = false;
        let mut original_saved = false;
        loop {
            let keys = {
                let mut state = core.0.lock().unwrap();
                let keys: Vec<_> = state
                    .entries
                    .iter_mut()
                    .filter_map(|(key, entry)| {
                        if key.url() == url && entry.value.phase == Phase::Queued {
                            entry.value.phase = Phase::Loading;
                            Some(key.clone())
                        } else {
                            None
                        }
                    })
                    .collect();
                if keys.is_empty() {
                    state.busy.remove(&url);
                }
                keys
            };
            if keys.is_empty() {
                break;
            }
            for key in keys {
                if !is_active() {
                    return;
                }
                let mut result = None;
                let disk_key = match &key {
                    Key::Thumbnail(_, style) => Some(format!(
                        "savit-thumbnail:{}",
                        thumbnails::cache_key(&url, *style)
                    )),
                    Key::Icon(_, dark) => Some(icon_disk_key(&url, *dark)),
                    _ => None,
                };
                if let Some(disk_key) = disk_key
                    && let Some(bytes) = assets::read(&cache, &disk_key, &is_active)
                {
                    result = decode(&decoder, &bytes);
                }
                if result.is_none() {
                    if !attempted_original {
                        attempted_original = true;
                        original = assets::read(&cache, &url, &is_active).map(Into::into);
                        cached_original = original.is_some();
                        // Validate before trusting disk: corrupt cache is repaired
                        // by the same bounded request used for a cache miss.
                        if original
                            .as_ref()
                            .is_some_and(|bytes| !valid_original(bytes))
                        {
                            original = None;
                        }
                        if original.is_none() && is_active() {
                            cached_original = false;
                            original = fetch(&url)
                                .filter(|bytes| valid_original(bytes))
                                .map(Into::into);
                        }
                    }
                    if let Some(bytes) = &original {
                        result = render(&key, bytes, &decoder, &cache, &is_active);
                    }
                    if result.is_none() && cached_original && is_active() {
                        cached_original = false;
                        original = fetch(&url)
                            .filter(|bytes| valid_original(bytes))
                            .map(Into::into);
                        if let Some(bytes) = &original {
                            result = render(&key, bytes, &decoder, &cache, &is_active);
                        }
                    }
                    // Persist originals only after a successful decode/transform.
                    // Header-valid but truncated downloads never become disk hits.
                    if result.is_some() && !cached_original && !original_saved {
                        if let Some(bytes) = &original {
                            assets::write(&cache, &url, bytes, &is_active);
                        }
                        original_saved = true;
                    }
                }
                if !is_active() {
                    return;
                }
                complete(&core, &key, result);
                changed();
            }
        }
    }
}
fn icon_disk_key(url: &str, dark: bool) -> String {
    format!(
        "savit-site-icon-v3:{}:{url}",
        if dark { "dark" } else { "light" }
    )
}
fn render(
    key: &Key,
    bytes: &[u8],
    decoder: &ImageCache,
    cache: &Cache,
    active: &impl Fn() -> bool,
) -> Option<(Image, [u32; 2])> {
    match key {
        Key::Original(_) => decode(decoder, bytes),
        Key::Icon(url, dark) => {
            let encoded = thumbnails::render_icon(bytes, *dark)?;
            let ready = decode(decoder, &encoded)?;
            assets::write(cache, &icon_disk_key(url, *dark), &encoded, active);
            Some(ready)
        }
        Key::Thumbnail(url, style) => {
            let encoded = thumbnails::render(bytes, *style)?;
            let ready = decode(decoder, &encoded)?;
            assets::write(
                cache,
                &format!("savit-thumbnail:{}", thumbnails::cache_key(url, *style)),
                &encoded,
                active,
            );
            Some(ready)
        }
    }
}
fn svg(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).contains("<svg")
}
fn valid_original(bytes: &[u8]) -> bool {
    if svg(bytes) {
        return svg_tree(bytes).is_some();
    }
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return false;
    };
    reader.into_dimensions().is_ok_and(|(w, h)| {
        w > 0 && h > 0 && w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= MAX_PIXELS
    })
}
fn svg_pixels(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let tree = svg_tree(bytes)?;
    let size = tree.size();
    let scale = 2.0f32.min(4096.0 / size.width().max(size.height()));
    let w = (size.width() * scale).round().max(1.0) as u32;
    let h = (size.height() * scale).round().max(1.0) as u32;
    let mut canvas = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut canvas.as_mut(),
    );
    let pixels = canvas
        .pixels()
        .iter()
        .flat_map(|p| {
            let p = p.demultiply();
            [p.red(), p.green(), p.blue(), p.alpha()]
        })
        .collect();
    Some((w, h, pixels))
}
fn svg_tree(bytes: &[u8]) -> Option<resvg::usvg::Tree> {
    let mut options = resvg::usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    resvg::usvg::Tree::from_data(bytes, &options).ok()
}
fn decode(decoder: &ImageCache, bytes: &[u8]) -> Option<(Image, [u32; 2])> {
    let image = if svg(bytes) {
        let (w, h, pixels) = svg_pixels(bytes)?;
        decoder.rgba(w, h, pixels)
    } else {
        if !valid_original(bytes) {
            return None;
        }
        decoder.load(Arc::<[u8]>::from(bytes))
    };
    let dimensions = image.wait().ok()?;
    Some((image, dimensions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    const PNG: &[u8] = include_bytes!("../assets/savit-icon.png");
    fn cache(root: &std::path::Path, user: &str) -> Cache {
        Cache {
            api: "https://image-tests.convex.site".into(),
            user: user.into(),
            root: Some(root.into()),
        }
    }
    fn wait(check: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if check() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("image worker did not finish");
    }
    fn spawn(cache: Cache, fetch: Fetch) -> Store {
        Store::spawn(
            cache,
            Arc::new(ImageCache::new(Arc::new(|| {}))),
            Arc::new(|| true),
            Arc::new(|| {}),
            fetch,
        )
    }
    fn ready(store: &Store, key: &Key) -> bool {
        store.get_snapshot(key).phase == Phase::Ready
    }
    fn gate() -> Arc<(Mutex<bool>, Condvar)> {
        Arc::new((Mutex::new(false), Condvar::new()))
    }
    fn open(gate: &Arc<(Mutex<bool>, Condvar)>) {
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
    }
    fn blocked(gate: &Arc<(Mutex<bool>, Condvar)>) {
        let mut ready = gate.0.lock().unwrap();
        while !*ready {
            ready = gate.1.wait(ready).unwrap();
        }
    }
    #[test]
    fn offscreen_completion_survives_navigation_and_url_fetch_is_shared() {
        let root = tempfile::tempdir().unwrap();
        let entered = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let release = gate();
        let (e, c, g) = (entered.clone(), calls.clone(), release.clone());
        let store = spawn(
            cache(root.path(), "one"),
            Arc::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
                e.store(true, Ordering::SeqCst);
                blocked(&g);
                Some(PNG.to_vec())
            }),
        );
        let original = Key::original("https://example.com/shared.png");
        let thumb = Key::thumbnail(original.url(), thumbnails::Style::default());
        store.set_requests(Consumer::Reader, [original.clone()]);
        wait(|| entered.load(Ordering::SeqCst));
        store.clear_requests(Consumer::Reader);
        store.set_requests(Consumer::Gallery, [thumb.clone()]);
        open(&release);
        wait(|| ready(&store, &original) && ready(&store, &thumb));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let first = store.get_snapshot(&original);
        store.set_requests(Consumer::Reader, [original.clone()]);
        assert_eq!(
            store.get_snapshot(&original).image.unwrap().id(),
            first.image.unwrap().id()
        );
        assert!(first.dimensions.is_some());
        assert_eq!(store.requested_keys(Consumer::Gallery), vec![thumb]);
    }
    #[test]
    fn original_and_derivatives_reopen_offline_and_stay_account_scoped() {
        let root = tempfile::tempdir().unwrap();
        let owner = cache(root.path(), "one");
        let url = "https://example.com/offline.png";
        let keys = vec![
            Key::original(url),
            Key::thumbnail(url, thumbnails::Style::default()),
            Key::thumbnail(
                url,
                thumbnails::Style::new(true, rune::Color::BLACK, rune::Color::WHITE),
            ),
        ];
        {
            let store = spawn(owner.clone(), Arc::new(|_| Some(PNG.to_vec())));
            store.set_requests(Consumer::Reader, keys.clone());
            wait(|| keys.iter().all(|key| ready(&store, key)));
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let store = spawn(
            owner.clone(),
            Arc::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
                None
            }),
        );
        store.set_requests(Consumer::Reader, keys.clone());
        wait(|| keys.iter().all(|key| ready(&store, key)));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(assets::read(&owner, url, &|| true).unwrap(), PNG);
        assert!(assets::read(&cache(root.path(), "other"), url, &|| true).is_none());
    }
    #[test]
    fn corrupt_disk_image_is_repaired_and_bad_downloads_are_not_persisted() {
        let root = tempfile::tempdir().unwrap();
        let owner = cache(root.path(), "one");
        let url = "https://example.com/corrupt.png";
        assets::write(&owner, url, &PNG[..PNG.len() / 2], &|| true);
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let store = spawn(
            owner.clone(),
            Arc::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
                Some(PNG.to_vec())
            }),
        );
        let key = Key::original(url);
        store.set_requests(Consumer::Reader, [key.clone()]);
        wait(|| ready(&store, &key));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(assets::read(&owner, url, &|| true).unwrap(), PNG);
        let bad = "https://example.com/not-a-picture.png";
        let store = spawn(
            owner.clone(),
            Arc::new(|_| Some(PNG[..PNG.len() / 2].to_vec())),
        );
        let key = Key::original(bad);
        store.set_requests(Consumer::Reader, [key.clone()]);
        wait(|| store.get_snapshot(&key).phase == Phase::Failed);
        assert!(assets::read(&owner, bad, &|| true).is_none());
    }
    #[test]
    fn teardown_during_fetch_cannot_restore_erased_account_assets() {
        let root = tempfile::tempdir().unwrap();
        let owner = cache(root.path(), "one");
        let entered = Arc::new(AtomicBool::new(false));
        let e = entered.clone();
        let release = gate();
        let g = release.clone();
        let store = spawn(
            owner.clone(),
            Arc::new(move |_| {
                e.store(true, Ordering::SeqCst);
                blocked(&g);
                Some(PNG.to_vec())
            }),
        );
        let core = store.core.clone();
        let url = "https://example.com/disconnected.png";
        store.set_requests(Consumer::Reader, [Key::original(url)]);
        wait(|| entered.load(Ordering::SeqCst));
        drop(store);
        owner.erase().unwrap();
        open(&release);
        wait(|| Arc::strong_count(&core) == 1);
        assert!(assets::read(&owner, url, &|| true).is_none());
    }
    #[test]
    fn view_snapshots_include_only_the_consumers_requested_renditions() {
        let store = Store::for_tests();
        let decoder = ImageCache::new(Arc::new(|| {}));
        let original = decoder.rgba(2, 2, vec![255; 16]);
        original.wait().unwrap();
        let thumbnail = decoder.rgba(2, 2, vec![0; 16]);
        thumbnail.wait().unwrap();
        let url = "https://example.com/requested.png";
        let original_key = Key::original(url);
        let thumbnail_key = Key::thumbnail(url, thumbnails::Style::default());
        let other_key = Key::original("https://example.com/unrequested.png");
        store.insert_ready(original_key.clone(), original.clone());
        store.insert_ready(thumbnail_key.clone(), thumbnail.clone());
        store.insert_ready(other_key.clone(), original.clone());
        // Mixed input must never let a derivative replace the reader original,
        // or let an original bypass the gallery's requested thumbnail style.
        store.set_requests(
            Consumer::Reader,
            [original_key.clone(), thumbnail_key.clone()],
        );
        store.set_requests(Consumer::Gallery, [thumbnail_key, other_key]);
        let reader = store.presentation_images(Consumer::Reader);
        let gallery = store.presentation_images(Consumer::Gallery);
        assert_eq!(reader.len(), 1);
        assert_eq!(gallery.len(), 1);
        assert_eq!(reader[url].image.id(), original.id());
        assert_eq!(gallery[url].image.id(), thumbnail.id());
        drop(reader);
        drop(gallery);
        store.clear_requests(Consumer::Reader);
        store.clear_requests(Consumer::Gallery);
        assert!(store.presentation_images(Consumer::Reader).is_empty());
        assert!(store.presentation_images(Consumer::Gallery).is_empty());
        assert_eq!(
            store.get_snapshot(&original_key).image.unwrap().id(),
            original.id()
        );
    }
    #[test]
    fn pixel_eviction_preserves_presentation_without_changing_actual_readiness() {
        let store = Store::for_tests();
        let decoder = ImageCache::new(Arc::new(|| {}));
        let image = decoder.rgba(2, 2, vec![255; 16]);
        image.wait().unwrap();
        let old = Key::original("https://example.com/evicted.png");
        let ready = Key::original("https://example.com/ready.png");
        let unknown = Key::original("https://example.com/unknown.png");
        // Simulate three 8Mp entries without allocating large test images. The
        // budget uses each entry's dimensions, and count remains below48.
        for key in [
            &old,
            &ready,
            &Key::original("https://example.com/other.png"),
        ] {
            complete(&store.core, key, Some((image.clone(), [4096, 2048])));
        }
        let before = store.get_snapshot(&old);
        assert_eq!(before.phase, Phase::Evicted);
        assert!(before.image.is_none());
        assert_eq!(before.dimensions, Some([4096, 2048]));
        store.set_requests(
            Consumer::Reader,
            [old.clone(), ready.clone(), unknown.clone()],
        );
        let entry_count = store.core.0.lock().unwrap().entries.len();
        for phase in [Phase::Queued, Phase::Loading, Phase::Evicted, Phase::Failed] {
            store
                .core
                .0
                .lock()
                .unwrap()
                .entries
                .get_mut(&old)
                .unwrap()
                .value
                .phase = phase;
            let presented = store.presentation_images(Consumer::Reader);
            assert_eq!(presented[old.url()].dimensions, [4096, 2048]);
            assert_eq!(presented[old.url()].image.id(), store.placeholder.id());
            assert_eq!(presented[old.url()].image.size(), Some([1, 1]));
            assert_eq!(presented[ready.url()].image.id(), image.id());
            assert!(!presented.contains_key(unknown.url()));
            let actual = store.get_snapshot(&old);
            assert_eq!(actual.phase, phase);
            assert!(actual.image.is_none());
            assert_eq!(store.core.0.lock().unwrap().entries.len(), entry_count);
        }
    }
    #[test]
    fn lru_evicts_pixels_but_keeps_dimensions_and_active_pins() {
        let store = Store::for_tests();
        let decoder = ImageCache::new(Arc::new(|| {}));
        let image = decoder.rgba(2, 2, vec![255; 16]);
        image.wait().unwrap();
        let pinned = Key::original("https://example.com/pinned");
        store.set_requests(Consumer::Reader, [pinned.clone()]);
        store.insert_ready(pinned.clone(), image.clone());
        let old = Key::original("https://example.com/0");
        for index in 0..MAX_READY + 2 {
            store.insert_ready(
                Key::original(format!("https://example.com/{index}")),
                image.clone(),
            );
        }
        let snapshot = store.get_snapshot(&old);
        assert_eq!(snapshot.phase, Phase::Evicted);
        assert!(snapshot.image.is_none());
        assert_eq!(snapshot.dimensions, Some([2, 2]));
        assert!(store.get_snapshot(&pinned).image.is_some());
        for index in 0..MAX_ENTRIES + 20 {
            store.insert_ready(
                Key::original(format!("https://example.com/meta/{index}")),
                image.clone(),
            );
        }
        let core = store.core.0.lock().unwrap();
        assert!(core.entries.len() <= MAX_ENTRIES);
        assert!(
            core.entries
                .values()
                .filter(|entry| entry.value.image.is_some())
                .count()
                <= MAX_READY
        );
    }
    #[test]
    fn rapid_interest_changes_keep_queue_and_metadata_bounded() {
        let store = Store::for_tests();
        for index in 0..1000 {
            store.set_requests(
                Consumer::Reader,
                [Key::original(format!("https://example.com/{index}"))],
            );
        }
        let core = store.core.0.lock().unwrap();
        assert_eq!(core.pending.len(), 1);
        assert!(core.entries.len() <= MAX_ENTRIES);
        assert_eq!(
            core.entries
                .values()
                .filter(|e| e.value.phase == Phase::Queued)
                .count(),
            1
        );
    }
    #[test]
    fn leaving_gallery_discards_only_queued_work_and_reader_runs_next() {
        let root = tempfile::tempdir().unwrap();
        let entered = Arc::new(AtomicUsize::new(0));
        let e = entered.clone();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let c = calls.clone();
        let release = gate();
        let g = release.clone();
        let store = spawn(
            cache(root.path(), "one"),
            Arc::new(move |url| {
                c.lock().unwrap().push(url.to_owned());
                if url.contains("gallery") {
                    e.fetch_add(1, Ordering::SeqCst);
                    blocked(&g);
                }
                Some(PNG.to_vec())
            }),
        );
        store.set_requests(
            Consumer::Gallery,
            (0..48).map(|index| {
                Key::thumbnail(
                    format!("https://example.com/gallery-{index}.png"),
                    thumbnails::Style::default(),
                )
            }),
        );
        wait(|| entered.load(Ordering::SeqCst) == 2);
        store.clear_requests(Consumer::Gallery);
        let reader = Key::original("https://example.com/reader.png");
        store.set_requests(Consumer::Reader, [reader.clone()]);
        assert_eq!(store.core.0.lock().unwrap().pending.len(), 1);
        open(&release);
        wait(|| ready(&store, &reader));
        assert_eq!(calls.lock().unwrap().len(), 3);
        wait(|| {
            store
                .core
                .0
                .lock()
                .unwrap()
                .entries
                .iter()
                .filter(|(key, entry)| {
                    key.url().contains("gallery") && entry.value.phase == Phase::Ready
                })
                .count()
                == 2
        });
        assert_eq!(
            store
                .core
                .0
                .lock()
                .unwrap()
                .entries
                .iter()
                .filter(|(key, entry)| key.url().contains("gallery")
                    && entry.value.phase == Phase::Ready)
                .count(),
            2
        );
    }
    #[test]
    fn svg_keeps_natural_aspect_ratio_and_cannot_read_local_image_hrefs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("secret.png");
        std::fs::write(&path, PNG).unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="424" height="172"><image href="file://{}" width="424" height="172"/></svg>"#,
            path.display()
        );
        let (w, h, pixels) = svg_pixels(svg.as_bytes()).unwrap();
        assert_eq!([w, h], [848, 344]);
        assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0));
    }
    #[test]
    fn site_icon_derivatives_share_downloads_and_restore_from_disk() {
        let root = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let store = spawn(
            cache(root.path(), "icons"),
            Arc::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Some(PNG.to_vec())
            }),
        );
        let url = "https://example.com/favicon.ico";
        let original = Key::original(url);
        let icon = Key::Icon(url.into(), false);
        let dark_icon = Key::Icon(url.into(), true);
        store.set_requests(Consumer::Reader, [original.clone()]);
        store.set_requests(Consumer::Icons, [icon.clone(), dark_icon.clone()]);
        wait(|| ready(&store, &original) && ready(&store, &icon) && ready(&store, &dark_icon));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(
            store
                .get_snapshot(&icon)
                .dimensions
                .unwrap()
                .into_iter()
                .all(|v| v <= 40)
        );
        drop(store);
        let restored = spawn(
            cache(root.path(), "icons"),
            Arc::new(|_| panic!("cached icon must not refetch")),
        );
        restored.set_requests(Consumer::Icons, [icon.clone(), dark_icon.clone()]);
        wait(|| ready(&restored, &icon) && ready(&restored, &dark_icon));
    }

    #[test]
    fn ico_downloads_are_decoded_to_bounded_png_icons() {
        use image::ImageEncoder;
        let mut ico = Vec::new();
        image::codecs::ico::IcoEncoder::new(&mut ico)
            .write_image(
                &[20, 80, 180, 255].repeat(16 * 16),
                16,
                16,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert!(valid_original(&ico));
        let png = thumbnails::render_icon(&ico, false).unwrap();
        let picture = image::load_from_memory(&png).unwrap();
        assert!(picture.width() <= 40 && picture.height() <= 40);
    }
}
