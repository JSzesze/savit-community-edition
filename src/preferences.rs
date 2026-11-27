//! Small global appearance preferences, independent of account credentials and
//! document caches. Disk work runs on one ordered worker; callbacks only queue.

use crate::{
    layout::LayoutSettings, meeting_processing::live::Providers, reader_settings::ReaderSettings,
    theme::ThemeSettings,
};
use rune::Waker;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, SyncSender},
};
use std::thread::{self, JoinHandle};

const VERSION: u32 = 4;
const MAX_BYTES: u64 = 4096;
const LOAD_FAILURE: &str = "Your saved desktop preferences couldn’t be loaded. Using the defaults.";
const SAVE_FAILURE: &str =
    "Your desktop preferences couldn’t be saved. They will apply for this session.";

#[derive(Clone, Debug, PartialEq)]
pub enum PreferenceEvent {
    Loaded(DevicePreferences),
    Saved,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DevicePreferences {
    pub theme: ThemeSettings,
    pub layout: LayoutSettings,
    pub reader: ReaderSettings,
    pub live_insights_off: bool,
    pub live_providers: Providers,
}
impl From<ThemeSettings> for DevicePreferences {
    fn from(theme: ThemeSettings) -> Self {
        Self {
            theme,
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferenceFile {
    version: u32,
    theme: ThemeSettings,
    #[serde(default)]
    layout: LayoutSettings,
    #[serde(default)]
    reader: ReaderSettings,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    live_insights_off: bool,
    #[serde(default, skip_serializing_if = "Providers::is_default")]
    live_providers: Providers,
}

#[derive(Default)]
struct Pending {
    theme: Option<ThemeSettings>,
    layout: Option<LayoutSettings>,
    reader: Option<ReaderSettings>,
    live_insights_off: Option<bool>,
    live_providers: Option<Providers>,
}
#[derive(Default)]
struct Shared {
    latest: Mutex<Pending>,
    waker: Mutex<Option<Waker>>,
}

pub struct PreferenceStore {
    signal: Option<SyncSender<()>>,
    shared: Arc<Shared>,
    events: Receiver<PreferenceEvent>,
    event_sender: mpsc::Sender<PreferenceEvent>,
    worker: Option<JoinHandle<()>>,
}

impl PreferenceStore {
    pub fn start() -> Self {
        let path = crate::profile::data_directory().map(|root| root.join("preferences.json"));
        match path {
            Some(path) => Self::start_at(path),
            None => Self::spawn(None),
        }
    }

    /// Explicit file path for tests or a host's separately managed settings.
    /// Construction never reads or creates that file on the calling thread.
    pub fn start_at(path: impl AsRef<Path>) -> Self {
        Self::spawn(Some(path.as_ref().to_path_buf()))
    }

    fn spawn(path: Option<PathBuf>) -> Self {
        let (signal, wake) = mpsc::sync_channel(1);
        let (send, events) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let writer_shared = shared.clone();
        let fallback = send.clone();
        let worker = thread::Builder::new()
            .name("savit-preferences".into())
            .spawn(move || {
                let (mut settings, failed) = path
                    .as_deref()
                    .map(load)
                    .unwrap_or((DevicePreferences::default(), true));
                emit(&send, &writer_shared, PreferenceEvent::Loaded(settings));
                if failed {
                    emit(
                        &send,
                        &writer_shared,
                        PreferenceEvent::Failed(LOAD_FAILURE.into()),
                    );
                }
                // Capacity-one wakes plus a single latest-value slot bound memory
                // even while the user rapidly changes themes. A single writer means
                // an older fsync can never complete after a newer one.
                while wake.recv().is_ok() {
                    drain_latest(path.as_deref(), &writer_shared, &send, &mut settings);
                }
                // Sender closure is the shutdown barrier: finish the final queued
                // choice before exiting. PreferenceStore joins only during teardown.
                drain_latest(path.as_deref(), &writer_shared, &send, &mut settings);
            });
        let worker = match worker {
            Ok(worker) => Some(worker),
            Err(_) => {
                let _ = fallback.send(PreferenceEvent::Loaded(DevicePreferences::default()));
                let _ = fallback.send(PreferenceEvent::Failed(LOAD_FAILURE.into()));
                None
            }
        };
        Self {
            signal: Some(signal),
            shared,
            events,
            event_sender: fallback,
            worker,
        }
    }

    /// Attach after Rune setup. Waking now also covers a load that completed
    /// before the native event-loop callback became available.
    pub fn set_waker(&self, waker: Waker) {
        *self.shared.waker.lock().unwrap() = Some(waker.clone());
        waker();
    }

    pub fn poll(&self) -> Vec<PreferenceEvent> {
        self.events.try_iter().collect()
    }

    #[cfg(test)]
    pub fn save(&self, settings: impl Into<DevicePreferences>) {
        let settings = settings.into();
        self.queue(Pending {
            theme: Some(settings.theme),
            layout: Some(settings.layout),
            reader: Some(settings.reader),
            live_insights_off: Some(settings.live_insights_off),
            live_providers: Some(settings.live_providers),
        });
    }
    pub fn save_theme(&self, theme: ThemeSettings) {
        self.queue(Pending {
            theme: Some(theme),
            ..Default::default()
        });
    }
    pub fn save_layout(&self, layout: LayoutSettings) {
        self.queue(Pending {
            layout: Some(layout),
            ..Default::default()
        });
    }
    pub fn save_reader(&self, reader: ReaderSettings) {
        self.queue(Pending {
            reader: Some(reader),
            ..Default::default()
        });
    }
    pub fn save_live_insights(&self, enabled: bool) {
        self.queue(Pending {
            live_insights_off: Some(!enabled),
            ..Default::default()
        });
    }
    pub fn save_live_providers(&self, providers: Providers) {
        self.queue(Pending {
            live_providers: Some(providers),
            ..Default::default()
        });
    }
    fn queue(&self, patch: Pending) {
        let mut pending = self.shared.latest.lock().unwrap();
        if patch.theme.is_some() {
            pending.theme = patch.theme;
        }
        if patch.layout.is_some() {
            pending.layout = patch.layout;
        }
        if patch.reader.is_some() {
            pending.reader = patch.reader;
        }
        if patch.live_insights_off.is_some() {
            pending.live_insights_off = patch.live_insights_off;
        }
        if patch.live_providers.is_some() {
            pending.live_providers = patch.live_providers;
        }
        drop(pending);
        if let Some(signal) = &self.signal
            && matches!(
                signal.try_send(()),
                Err(mpsc::TrySendError::Disconnected(()))
            )
        {
            emit(
                &self.event_sender,
                &self.shared,
                PreferenceEvent::Failed(SAVE_FAILURE.into()),
            );
        }
    }
}

impl Drop for PreferenceStore {
    fn drop(&mut self) {
        drop(self.signal.take());
        // No callback blocks on disk. The app's teardown waits once so choosing
        // an appearance and immediately quitting still persists the final choice.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn emit(sender: &mpsc::Sender<PreferenceEvent>, shared: &Shared, event: PreferenceEvent) {
    let _ = sender.send(event);
    let wake = shared.waker.lock().unwrap().clone();
    if let Some(wake) = wake {
        wake();
    }
}

fn drain_latest(
    path: Option<&Path>,
    shared: &Shared,
    sender: &mpsc::Sender<PreferenceEvent>,
    current: &mut DevicePreferences,
) {
    loop {
        let patch = std::mem::take(&mut *shared.latest.lock().unwrap());
        if patch.theme.is_none()
            && patch.layout.is_none()
            && patch.reader.is_none()
            && patch.live_insights_off.is_none()
            && patch.live_providers.is_none()
        {
            break;
        }
        if let Some(theme) = patch.theme {
            current.theme = theme;
        }
        if let Some(layout) = patch.layout {
            current.layout = layout;
        }
        if let Some(reader) = patch.reader {
            current.reader = reader;
        }
        if let Some(off) = patch.live_insights_off {
            current.live_insights_off = off;
        }
        if let Some(providers) = patch.live_providers {
            current.live_providers = providers;
        }
        let event = if path.is_some_and(|path| write(path, *current).is_ok()) {
            PreferenceEvent::Saved
        } else {
            PreferenceEvent::Failed(SAVE_FAILURE.into())
        };
        emit(sender, shared, event);
    }
}

fn load(path: &Path) -> (DevicePreferences, bool) {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (DevicePreferences::default(), false);
        }
        Err(_) => return (DevicePreferences::default(), true),
    };
    let mut bytes = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_BYTES {
        return (DevicePreferences::default(), true);
    }
    match serde_json::from_slice::<PreferenceFile>(&bytes) {
        Ok(config) if (1..=VERSION).contains(&config.version) && config.layout.valid() => (
            DevicePreferences {
                theme: config.theme,
                layout: config.layout,
                reader: config.reader,
                live_insights_off: config.live_insights_off,
                live_providers: config.live_providers,
            },
            false,
        ),
        _ => (DevicePreferences::default(), true),
    }
}

fn write(path: &Path, settings: DevicePreferences) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| std::io::Error::other("Missing preference directory"))?;
    if fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(std::io::Error::other(
            "Unexpected preference directory link",
        ));
    }
    fs::create_dir_all(parent)?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    let bytes = serde_json::to_vec(&PreferenceFile {
        version: VERSION,
        theme: settings.theme,
        layout: settings.layout,
        reader: settings.reader,
        live_insights_off: settings.live_insights_off,
        live_providers: settings.live_providers,
    })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(std::io::Error::other("Preferences exceed size bound"));
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(".preferences-")
        .tempfile_in(parent)?;
    temporary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    temporary.write_all(&bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    File::open(parent)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Accent, Appearance, ThemeVariant};
    use std::time::{Duration, Instant};
    fn wait_for(
        store: &PreferenceStore,
        check: impl Fn(&PreferenceEvent) -> bool,
    ) -> Vec<PreferenceEvent> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut all = Vec::new();
        while Instant::now() < deadline {
            all.extend(store.poll());
            if all.iter().any(&check) {
                return all;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("preference worker did not produce expected event: {all:?}");
    }

    #[test]
    fn missing_file_loads_defaults_without_creating_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let store = PreferenceStore::start_at(&path);
        assert_eq!(
            wait_for(&store, |event| matches!(event, PreferenceEvent::Loaded(_))),
            vec![PreferenceEvent::Loaded(DevicePreferences::default())]
        );
        drop(store);
        assert!(!path.exists());
    }

    #[test]
    fn save_is_atomic_private_and_restored_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let settings = ThemeSettings {
            appearance: Appearance::Dark,
            variant: ThemeVariant::Slate,
            accent: Accent::Violet,
        };
        let store = PreferenceStore::start_at(&path);
        store.save(settings);
        wait_for(&store, |event| matches!(event, PreferenceEvent::Saved));
        drop(store);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        let restored = PreferenceStore::start_at(&path);
        assert!(
            wait_for(&restored, |event| matches!(
                event,
                PreferenceEvent::Loaded(_)
            ))
            .contains(&PreferenceEvent::Loaded(settings.into()))
        );
    }

    #[test]
    fn rapid_changes_then_immediate_teardown_keep_the_final_choice() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let store = PreferenceStore::start_at(&path);
        for _ in 0..200 {
            store.save(ThemeSettings {
                appearance: Appearance::Light,
                variant: ThemeVariant::Paper,
                ..Default::default()
            });
            store.save(ThemeSettings::default());
        }
        let final_choice = ThemeSettings {
            appearance: Appearance::Dark,
            variant: ThemeVariant::Slate,
            ..Default::default()
        };
        store.save(final_choice);
        drop(store);
        assert_eq!(load(&path), (final_choice.into(), false));
    }

    #[test]
    fn corrupt_oversized_and_future_files_fall_back_with_plain_feedback() {
        for bytes in [
            b"{broken".to_vec(),
            vec![b'x'; MAX_BYTES as usize + 1],
            br#"{"version":99,"theme":{"appearance":"dark","variant":"paper"}}"#.to_vec(),
            br#"{"version":1,"theme":{"appearance":"future","variant":"paper"}}"#.to_vec(),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("preferences.json");
            fs::write(&path, bytes).unwrap();
            let store = PreferenceStore::start_at(&path);
            let events = wait_for(&store, |event| matches!(event, PreferenceEvent::Failed(_)));
            assert!(events.contains(&PreferenceEvent::Loaded(DevicePreferences::default())));
            assert!(events.iter().any(
                |event| matches!(event,PreferenceEvent::Failed(message) if message==LOAD_FAILURE)
            ));
        }
    }

    #[test]
    fn failed_save_does_not_expose_filesystem_details() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("not-a-directory");
        fs::write(&parent, "x").unwrap();
        let store = PreferenceStore::start_at(parent.join("preferences.json"));
        store.save(ThemeSettings::default());
        let events = wait_for(
            &store,
            |event| matches!(event,PreferenceEvent::Failed(message) if message==SAVE_FAILURE),
        );
        assert!(
            events
                .iter()
                .filter_map(|event| if let PreferenceEvent::Failed(message) = event {
                    Some(message)
                } else {
                    None
                })
                .all(|message| !message.contains(temp.path().to_str().unwrap()))
        );
    }

    #[test]
    fn attaching_a_late_waker_also_drains_already_loaded_preferences() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let temp = tempfile::tempdir().unwrap();
        let store = PreferenceStore::start_at(temp.path().join("preferences.json"));
        thread::sleep(Duration::from_millis(10));
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        store.set_waker(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(wakes.load(Ordering::SeqCst) > 0);
        assert!(
            wait_for(&store, |event| matches!(event, PreferenceEvent::Loaded(_)))
                .iter()
                .any(|event| matches!(event, PreferenceEvent::Loaded(_)))
        );
    }
    #[test]
    fn early_theme_and_layout_edits_merge_with_the_fields_loaded_from_disk() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let original = DevicePreferences {
            theme: ThemeSettings {
                appearance: Appearance::Dark,
                variant: ThemeVariant::Paper,
                ..Default::default()
            },
            layout: LayoutSettings {
                sources_width: 350.0,
                navigation_collapsed: Some(true),
                ..Default::default()
            },
            reader: ReaderSettings::default(),
            live_insights_off: false,
            live_providers: Providers::default(),
        };
        write(&path, original).unwrap();
        let store = PreferenceStore::start_at(&path);
        store.save_theme(ThemeSettings::default());
        drop(store);
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.layout, original.layout);
        assert_eq!(saved.theme, ThemeSettings::default());
        write(&path, original).unwrap();
        let store = PreferenceStore::start_at(&path);
        store.save_layout(LayoutSettings::default());
        drop(store);
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.theme, original.theme);
        assert_eq!(saved.layout, LayoutSettings::default());
    }
    #[test]
    fn v1_appearance_preferences_migrate_without_losing_the_theme() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        fs::write(
            &path,
            br#"{"version":1,"theme":{"appearance":"dark","variant":"paper"}}"#,
        )
        .unwrap();
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.theme.variant, ThemeVariant::Paper);
        assert_eq!(saved.layout, LayoutSettings::default());
    }
    #[test]
    fn reader_choices_survive_restart_and_independent_early_edits() {
        use crate::reader_settings::{LineSpacing, ReadingWidth, TextSize};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let original = DevicePreferences {
            theme: ThemeSettings {
                appearance: Appearance::Dark,
                variant: ThemeVariant::Slate,
                ..Default::default()
            },
            layout: LayoutSettings {
                sources_width: 350.0,
                ..Default::default()
            },
            reader: ReaderSettings {
                text_size: TextSize::ExtraLarge,
                line_spacing: LineSpacing::Roomy,
                width: ReadingWidth::Wide,
            },
            live_insights_off: false,
            live_providers: Providers::default(),
        };
        write(&path, original).unwrap();
        let store = PreferenceStore::start_at(&path);
        store.save_theme(ThemeSettings::default());
        drop(store);
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.reader, original.reader);
        assert_eq!(saved.layout, original.layout);
        write(&path, original).unwrap();
        let store = PreferenceStore::start_at(&path);
        store.save_reader(ReaderSettings::default());
        drop(store);
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.reader, ReaderSettings::default());
        assert_eq!(saved.theme, original.theme);
        assert_eq!(saved.layout, original.layout);
    }

    #[test]
    fn v3_preferences_gain_default_accent_and_save_an_independent_choice() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        fs::write(
            &path,
            br#"{"version":3,"theme":{"appearance":"dark","variant":"savit"}}"#,
        )
        .unwrap();
        let (mut saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.theme.accent, Accent::Default);
        assert_eq!(
            saved.layout.library_view,
            crate::layout::LibraryView::Gallery
        );
        assert!(!saved.layout.gallery_dither);
        saved.theme.accent = Accent::Teal;
        let store = PreferenceStore::start_at(&path);
        store.save_theme(saved.theme);
        drop(store);
        assert_eq!(load(&path), (saved, false));
    }

    #[test]
    fn live_insights_choice_is_saved_alongside_other_device_preferences() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preferences.json");
        let preferences = DevicePreferences::default();
        write(&path, preferences).unwrap();
        let store = PreferenceStore::start_at(&path);
        let providers = Providers {
            speech: crate::meeting_processing::live::Speech::Soniox,
            insights: crate::meeting_processing::Engine::Byok,
        };
        store.save_live_providers(providers);
        store.save_live_insights(false);
        drop(store);
        assert_eq!(
            load(&path),
            (
                DevicePreferences {
                    live_insights_off: true,
                    live_providers: providers,
                    ..preferences
                },
                false
            )
        );
    }

    #[test]
    fn gallery_and_accent_choices_survive_restart_and_independent_edits() {
        use crate::layout::LibraryView;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let original = DevicePreferences {
            theme: ThemeSettings {
                appearance: Appearance::Dark,
                accent: Accent::Violet,
                ..Default::default()
            },
            layout: LayoutSettings {
                library_view: LibraryView::Gallery,
                gallery_dither: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let store = PreferenceStore::start_at(&path);
        store.save(original);
        drop(store);
        assert_eq!(load(&path), (original, false));
        let bytes: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(bytes["version"], 4);
        let restored = PreferenceStore::start_at(&path);
        assert!(
            wait_for(&restored, |e| matches!(e, PreferenceEvent::Loaded(_)))
                .contains(&PreferenceEvent::Loaded(original))
        );
        restored.save_reader(ReaderSettings::default());
        drop(restored);
        assert_eq!(load(&path), (original, false));
    }

    #[test]
    fn v2_layout_preferences_default_the_new_reading_controls() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        fs::write(&path, br#"{"version":2,"theme":{"appearance":"dark","variant":"paper"},"layout":{"navigation_width":200,"sources_width":350,"navigation_collapsed":true,"sources_visible":false}}"#).unwrap();
        let (saved, failed) = load(&path);
        assert!(!failed);
        assert_eq!(saved.theme.variant, ThemeVariant::Paper);
        assert_eq!(saved.layout.sources_width, 350.0);
        assert_eq!(saved.layout.navigation_collapsed, Some(true));
        assert_eq!(saved.reader, ReaderSettings::default());
    }
}
