mod ai;
#[cfg(test)]
mod annotation_selection_tests;
mod annotations;
mod book_outline;
mod application;
mod assets;
mod capture;
mod client;
mod collections;
mod commands;
mod date_groups;
mod deletion;
mod document_type;
mod effects;
mod file_imports;
mod fluid_speech;
mod import_feedback;
mod image_analysis;
mod gallery;
#[cfg(test)]
mod image_navigation_tests;
mod image_store;
mod info;
mod info_tags;
mod layout;
mod library;
mod library_controller;
mod library_filter;
mod local_links;
#[cfg(target_os = "macos")]
mod native_reader_view;
mod pdf_import;
mod powerpoint;
mod processing_keys;
#[cfg(target_os = "macos")]
mod office_preview;
#[cfg(test)]
mod library_scaling;
mod meeting;
mod meeting_capture;
mod meeting_format;
mod meeting_processing;
mod meeting_notes;
mod meeting_overlay;
mod meeting_view;
mod menus;
mod navigation;
mod organization;
mod originals;
mod overview;
mod performance;
mod playground;
mod playground_identity;
mod playground_primitives;
mod playground_reader_accents;
mod playground_recording;
#[cfg(test)]
mod playground_tests;
mod preferences;
mod profile;
mod quick_search;
mod semantic_search;
mod reader_cache;
mod reader_controller;
mod reader_settings;
mod reading;
mod recorder_motion;
mod related_links;
mod scenes;
mod search;
// Keep the local component's full material/FX API available alongside Solid.
#[allow(dead_code)]
mod segmented;
mod session;
mod sidecars;
mod site_icons;
mod state;
mod store;
mod sync;
#[cfg(test)]
mod text_range_tests;
mod theme;
mod thumbnails;
mod ui;
mod unfurl;
#[cfg(test)]
mod virtual_estimates_tests;
mod workspace;
mod x_bookmarks;
mod x_bookmark_reader;
mod youtube;

use application::poll;
use client::{ApiError, Document, Session};
use rune::{AppSpec, Tx, Waker};
use scenes::library_scene;
use session::setup;
use state::{
    AppearanceState, ConnectionState, LibraryState, Page, ReaderState, SearchState, SyncState,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender},
};
#[cfg(test)]
use std::time::{Duration, Instant};
use sync::{Cache, Update};

enum Event {
    #[cfg(target_os = "macos")]
    YouTubePlayback(String, u64, youtube::Phase),
    OrganizationWritten(
        organization::Operation,
        Result<organization::Written, ApiError>,
    ),
    CollectionRestored(Option<String>),
    FileImport(file_imports::Finished),
    LocalLink(local_links::Finished),
    LocalLinkArtwork(Option<Document>),
    ProcessingKey(processing_keys::ProcessingKey, Result<bool, String>),
    FileUploadStarted(String),
    FilePrepared(String, String),
    MeetingNotes(
        String,
        Result<store::annotation_journal::AnnotationJournal, ApiError>,
    ),
    Meeting(meeting::MeetingEvent),
    MeetingProcessing(meeting_processing::Finished),
    LiveMeeting(meeting_processing::live::Update),
    FluidSpeechProgress(u64),
    FluidSpeechChanged(Result<(), String>),
    OriginalSnapshots(Vec<originals::Snapshot>),
    OriginalProgress(originals::Request, u64, Option<u64>),
    OriginalFinished(
        originals::Request,
        Result<Vec<originals::Snapshot>, ApiError>,
    ),
    AiLocalDone(ai::Request, Option<ApiError>),
    AnnotationsLocalDone(annotations::Request, Option<ApiError>),
    DocumentNotesCached(annotations::Request, Option<annotations::DocumentNotes>),
    AnnotationsCached(annotations::Request, client::Annotations),
    AnnotationsRead(annotations::Request, Result<client::Annotations, ApiError>),
    AnnotationWritten(
        annotations::Request,
        annotations::Write,
        Result<client::AnnotationWrite, ApiError>,
    ),
    AiCached(ai::Request, client::AiDocument),
    AiRead(ai::Request, Result<client::AiDocument, ApiError>),
    AiMutation(
        ai::Request,
        ai::Operation,
        Result<client::AiMutationResult, ApiError>,
    ),
    TrashSaved(Document, Option<String>),
    TrashFailed(String, ApiError),
    InfoSaved(Document, Option<String>),
    InfoTags(u64, String, Result<Vec<String>, ApiError>),
    InfoFailed(String, ApiError),
    LinkSaved(Document),
    LinkProgress(client::LinkStatus),
    LinkSaveFailed(ApiError),
    LinkWatchFailed(String, String),
    XBookmarks(u64, Result<x_bookmarks::Response, ApiError>),
    XBookmarkCheckFinished {
        manual: bool,
        result: Result<usize, ApiError>,
    },
    XPreviews(std::time::Instant, Vec<String>, Result<Vec<client::Source>, ApiError>),
    CacheReady,
    CachedLibrary(Vec<Document>, Vec<x_bookmark_reader::CachedSource>),
    WorkspaceRestored(Option<String>),
    ReadingRestored(reading::Positions),
    Update(Update),
    SyncDone(sync::Summary),
    BookOutlineLoaded(String, String, book_outline::Presentation),
    SourceDownloading(String, String),
    SourceFailed(String, String, ApiError),
    ImagesChanged,
    Unfurled(String, Option<unfurl::Preview>),
    ReaderFindResults(ui::reader_find::Request, Vec<ui::reader_find::Found>, bool),
    SearchResults(search::Request, Vec<String>),
    QuickResults(quick_search::Request, Result<quick_search::Results, String>),
    QuickSemanticResults(quick_search::Request, Vec<quick_search::Hit>),
    SemanticIndexed { wrote: bool, retry: bool },
    SemanticModelDownloaded(bool),
    QuickPreview(quick_search::PreviewRequest, Result<Option<quick_search::PreviewContent>, String>),
    Failed(ApiError),
    SyncFailed(ApiError),
}

pub struct State {
    organization: organization::Organization,
    meeting_notes: meeting_notes::MeetingNotes,
    meeting: meeting_view::MeetingView,
    meeting_runtime: meeting::MeetingRuntime,
    meeting_processing: meeting_processing::Processing,
    meeting_overlay: Option<meeting_overlay::MeetingOverlay>,
    page: Page,
    shell: layout::ShellState,
    app: Option<rune::AppHandle<State>>,
    menu_signature: Vec<bool>,
    document_menu: Option<menus::DocumentMenu>,
    info: info::InfoState,
    deletion: deletion::DeletionState,
    connection: ConnectionState,
    local_library: Option<Cache>,
    library: LibraryState,
    source_list: ui::SourceListCache,
    gallery: gallery::GalleryState,
    reader: ReaderState,
    pub(crate) ai: ai::AiState,
    pub(crate) annotations: annotations::AnnotationState,
    originals: originals::Originals,
    images: Option<image_store::Store>,
    unfurls: unfurl::Unfurls,
    reading: reading::ReadingState,
    search: SearchState,
    quick: quick_search::QuickSearch,
    semantic_index: semantic_search::IndexState,
    find: ui::reader_find::FindState,
    sync: SyncState,
    appearance: AppearanceState,
    capture: capture::CaptureState,
    x_bookmarks: x_bookmarks::Picker,
    x_bookmark_checking: bool,
    x_bookmark_refresh_notice: Option<(String, std::time::Instant)>,
    files: file_imports::FileImports,
    local_links: local_links::LocalLinks,
    import_feedback: import_feedback::Feedback,
    error: Option<String>,
    demo: bool,
    epoch: Arc<AtomicU64>,
    sender: Sender<(u64, Event)>,
    receiver: Receiver<(u64, Event)>,
    waker: Option<Waker>,
}
impl Default for State {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            organization: Default::default(),
            meeting_notes: Default::default(),
            meeting: Default::default(),
            meeting_runtime: Default::default(),
            meeting_processing: Default::default(),
            meeting_overlay: None,
            page: Page::Library,
            shell: layout::ShellState::default(),
            app: None,
            menu_signature: Vec::new(),
            connection: ConnectionState::default(),
            local_library: None,
            library: LibraryState::default(),
            source_list: Default::default(),
            gallery: gallery::GalleryState::default(),
            reader: ReaderState::default(),
            ai: Default::default(),
            annotations: Default::default(),
            originals: Default::default(),
            images: None,
            unfurls: Default::default(),
            document_menu: None,
            info: Default::default(),
            deletion: Default::default(),
            reading: reading::ReadingState::default(),
            search: SearchState::default(),
            quick: Default::default(),
            semantic_index: Default::default(),
            find: Default::default(),
            sync: SyncState::default(),
            appearance: AppearanceState::default(),
            capture: capture::CaptureState::default(),
            x_bookmarks: Default::default(),
            x_bookmark_checking: false,
            x_bookmark_refresh_notice: None,
            files: Default::default(),
            local_links: Default::default(),
            import_feedback: Default::default(),
            error: None,
            demo: false,
            epoch: Arc::new(AtomicU64::new(0)),
            sender,
            receiver,
            waker: None,
        }
    }
}
#[derive(Clone)]
struct Worker {
    epoch: Arc<AtomicU64>,
    generation: u64,
    sender: Sender<(u64, Event)>,
    waker: Option<Waker>,
}
impl Worker {
    fn active(&self) -> bool {
        self.epoch.load(Ordering::SeqCst) == self.generation
    }
    fn send(&self, event: Event) {
        if self.active() {
            let _ = self.sender.send((self.generation, event));
            if let Some(wake) = &self.waker {
                wake();
            }
        }
    }
}
fn on_key(state: &mut State, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
    commands::on_key(state, event, tx)
}

fn main() {
    if std::env::args().any(|argument| argument == "--verify-original-cache") {
        if let Err(error) = originals::verify() {
            eprintln!("Original verification failed: {}", error.message());
            std::process::exit(1);
        }
        return;
    }
    let size = if std::env::args().any(|a| {
        a.starts_with("--scene")
            || a.starts_with("--playground")
            || a == "--snap"
            || a == "--frames"
    }) {
        (1120.0, 760.0)
    } else {
        rune_mac::saved_size("SavitOfflineReader").unwrap_or((1120.0, 760.0))
    };
    let spec = AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((780.0, 560.0)),
        scenes: scenes::SCENES,

        ..AppSpec::new("Savit Offline", size, State::default, ui::view)
    };
    let mut app = rune::App::new(spec)
        .chrome(rune::Chrome {
            // The custom title bar owns its drags and double-clicks.
            drag_regions: true,
            ..rune::Chrome::DEFAULT
        })
        .keep_running()
        .standard_menus()
        .playground(playground::build())
        .compositor(effects::GalleryFx::default())
        .tab_visits_controls(true);
    #[cfg(target_os = "macos")]
    let (youtube_host, office_preview_host) = {
        use std::{cell::RefCell, rc::Rc};
        let youtube = Rc::new(RefCell::new(youtube::macos::Host::default()));
        let office = Rc::new(RefCell::new(office_preview::Host::default()));
        let window_youtube = youtube.clone();
        let window_office = office.clone();
        app = app
            .on_window(move |window| {
                window_youtube.borrow_mut().set_window(window.clone());
                window_office.borrow_mut().set_window(window.clone());
            })
            .on_frame_drawn(|runtime| {
                youtube::macos::sync_player(runtime);
                office_preview::sync_preview(runtime);
            });
        (youtube, office)
    };
    for item in commands::items(&State::default()) {
        app = app.menu_item(item);
    }
    let handle = app.handle();
    let overlay_handle = handle.clone();
    let overlay = meeting_overlay::MeetingOverlay::new(
        &mut app,
        std::sync::Arc::new(move || overlay_handle.wake()),
    );
    app.init(move || State {
        meeting_overlay: Some(overlay),
        app: Some(handle),
        #[cfg(target_os = "macos")]
        reader: ReaderState {
            youtube_host: Some(youtube_host),
            office_preview_host: Some(office_preview_host),
            ..ReaderState::default()
        },
        ..State::default()
    })
    .on_close(|s, _| {
        s.close_youtube();
        #[cfg(target_os = "macos")]
        s.close_office_preview();
        s.checkpoint_reading();
        s.meeting_checkpoint();
    })
    .on_quit(|s, _| {
        s.close_youtube();
        #[cfg(target_os = "macos")]
        s.close_office_preview();
        s.checkpoint_reading();
        s.meeting_shutdown();
    })
    .run();
}
#[cfg(test)]
mod application_tests;
