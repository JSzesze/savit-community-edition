//! State ownership for the connection, local library, reader, search, and appearance.
//! Defaults construct memory only. Device preferences are started explicitly by setup.
pub(crate) use crate::library::LibraryState;
pub(crate) use crate::search::SearchState;
use crate::{Session, preferences, theme};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Library,
    Settings,
}

#[derive(Default)]
pub(crate) struct ConnectionState {
    pub session: Option<Session>,
    pub busy: bool,
}

#[derive(Default)]
pub(crate) struct ReaderState {
    pub youtube: crate::youtube::Playback,
    #[cfg(target_os = "macos")]
    pub youtube_host: Option<Rc<std::cell::RefCell<crate::youtube::macos::Host>>>,
    #[cfg(target_os = "macos")]
    pub office_preview_host: Option<Rc<std::cell::RefCell<crate::office_preview::Host>>>,
    pub minimap: crate::ui::reader_minimap::Minimap,
    pub transcript_open: bool,
    pub search_passage: Option<crate::semantic_search::OpenPassage>,
    pub scroll: Rc<Cell<[f32; 2]>>,
    pub selected: Option<String>,
    pub source: Option<String>,
    pub x_previews: crate::x_bookmark_reader::Previews,
    pub source_mapping: Option<crate::ui::PreparedSource>,
    pub book_outline: Option<(String, String, crate::book_outline::Presentation)>,
    pub book_anchors: Vec<crate::book_outline::Anchor>,
    pub related: Vec<crate::related_links::Link>,
    pub related_for: Option<(String, String)>,
    pub related_preview: Option<usize>,
    pub related_visible: HashSet<usize>,
    pub related_collapsed: bool,
    pub related_limit: usize,
    pub sources: HashMap<String, (String, String)>,
    pub source_order: VecDeque<String>,
    pub source_requests: HashSet<String>,
    // Volatile availability, keyed by document + source generation. A true
    // value means the server rejected a preview; no preview body is cached.
    pub source_pending: HashMap<String, bool>,
    pub loading_reading: bool,
    pub fetching_source: bool,
    pub error: Option<String>,
    pub max_scroll: Rc<Cell<[f32; 2]>>,
    pub viewport_height: Rc<Cell<f32>>,
    pub reflow_fraction: Option<f32>,
}

pub(crate) struct SyncState {
    pub syncing: bool,
    pub sync_status: String,
    pub offline: bool,
    pub next_sync: Instant,
}
impl Default for SyncState {
    fn default() -> Self {
        Self {
            syncing: false,
            sync_status: String::new(),
            offline: false,
            next_sync: Instant::now() + Duration::from_secs(60),
        }
    }
}

#[derive(Default)]
pub(crate) struct AppearanceState {
    pub settings: theme::ThemeSettings,
    pub error: Option<String>,
    pub layout: crate::layout::LayoutSettings,
    pub reader: crate::reader_settings::ReaderSettings,
    pub live_insights_off: bool,
    live_insights_changed: bool,
    pub live_providers: crate::meeting_processing::live::Providers,
    live_providers_changed: bool,
    reader_changed: bool,
    layout_changed: bool,
    store: Option<preferences::PreferenceStore>,
    user_changed: bool,
}
impl AppearanceState {
    pub fn start(&mut self, wake: rune::Waker) {
        let store = preferences::PreferenceStore::start();
        store.set_waker(wake);
        self.store = Some(store);
    }

    pub fn set(&mut self, settings: theme::ThemeSettings) {
        self.settings = settings;
        // Even choosing the currently displayed default overrides a late load.
        self.user_changed = true;
        self.error = None;
        if let Some(store) = &self.store {
            store.save_theme(settings);
        }
    }

    pub fn set_layout(&mut self, layout: crate::layout::LayoutSettings) {
        self.layout = layout;
        self.layout_changed = true;
        self.error = None;
        if let Some(store) = &self.store {
            store.save_layout(layout);
        }
    }
    pub fn set_reader(&mut self, reader: crate::reader_settings::ReaderSettings) {
        self.reader = reader;
        self.reader_changed = true;
        self.error = None;
        if let Some(store) = &self.store {
            store.save_reader(reader);
        }
    }
    pub fn begin_layout_change(&mut self) {
        self.layout_changed = true;
    }
    pub fn set_live_insights(&mut self, enabled: bool) {
        self.live_insights_off = !enabled;
        self.live_insights_changed = true;
        self.error = None;
        if let Some(store) = &self.store {
            store.save_live_insights(enabled);
        }
    }
    pub fn set_live_providers(&mut self, providers: crate::meeting_processing::live::Providers) {
        self.live_providers = providers;
        self.live_providers_changed = true;
        self.error = None;
        if let Some(store) = &self.store {
            store.save_live_providers(providers);
        }
    }
    pub fn poll(&mut self) -> bool {
        let events = self
            .store
            .as_ref()
            .map(|store| store.poll())
            .unwrap_or_default();
        let changed = !events.is_empty();
        for event in events {
            self.apply(event);
        }
        changed
    }

    fn apply(&mut self, event: preferences::PreferenceEvent) {
        match event {
            preferences::PreferenceEvent::Loaded(settings) => {
                if !self.user_changed {
                    self.settings = settings.theme;
                }
                if !self.layout_changed {
                    self.layout = settings.layout;
                }
                if !self.reader_changed {
                    self.reader = settings.reader;
                }
                if !self.live_insights_changed {
                    self.live_insights_off = settings.live_insights_off;
                }
                if !self.live_providers_changed {
                    self.live_providers = settings.live_providers;
                }
            }
            preferences::PreferenceEvent::Saved => self.error = None,
            preferences::PreferenceEvent::Failed(message) => self.error = Some(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    #[test]
    fn preferences_still_load_after_authenticated_workers_are_cancelled() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preferences.json");
        let settings = theme::ThemeSettings {
            appearance: theme::Appearance::Dark,
            variant: theme::ThemeVariant::Slate,
            ..Default::default()
        };
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "theme": settings,
            }))
            .unwrap(),
        )
        .unwrap();
        let mut state = crate::State::default();
        state.appearance.store = Some(preferences::PreferenceStore::start_at(&path));
        let old_worker = state.worker();
        old_worker.send(crate::Event::Update(crate::Update::Documents(vec![
            Document {
                id: "stale-account-document".into(),
                ..Default::default()
            },
        ])));
        state.clear_session();
        let deadline = Instant::now() + Duration::from_secs(3);
        while state.appearance.settings != settings && Instant::now() < deadline {
            crate::poll(&mut state, 0.0, &mut rune::Tx::default());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(state.appearance.settings, settings);
        assert!(state.library.documents.is_empty());
        assert!(!old_worker.active());
    }

    #[test]
    fn late_preference_load_cannot_override_a_user_choice() {
        let mut appearance = AppearanceState::default();
        // An explicit choice of the default is still an interaction.
        appearance.set(theme::ThemeSettings::default());
        appearance.apply(preferences::PreferenceEvent::Loaded(
            theme::ThemeSettings {
                appearance: theme::Appearance::Dark,
                variant: theme::ThemeVariant::Slate,
                ..Default::default()
            }
            .into(),
        ));
        assert_eq!(appearance.settings, theme::ThemeSettings::default());
    }

    #[test]
    fn preference_load_errors_are_nonfatal_and_remain_in_appearance() {
        let mut appearance = AppearanceState::default();
        appearance.apply(preferences::PreferenceEvent::Loaded(
            theme::ThemeSettings {
                appearance: theme::Appearance::Light,
                variant: theme::ThemeVariant::Paper,
                ..Default::default()
            }
            .into(),
        ));
        appearance.apply(preferences::PreferenceEvent::Failed(
            "Future settings version".into(),
        ));
        assert_eq!(appearance.settings.variant, theme::ThemeVariant::Paper);
        assert_eq!(appearance.error.as_deref(), Some("Future settings version"));
        assert!(appearance.store.is_none());
    }
}
