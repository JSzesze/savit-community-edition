//! The YouTube player is a native child view positioned over the Rune reader.
#![allow(non_snake_case, unexpected_cfgs)] // Objective-C selectors and objc2 0.5's class macro.

use super::{Phase, SLOT};
use crate::{Event, State, Worker, library_filter::LibraryFilter, native_reader_view::{Position, appkit_rect}, state::Page};
use block2::{Block, RcBlock};
use objc2::{
    ClassType, DeclaredClass, declare_class, mutability,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::{NSEvent, NSEventMask, NSView};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSError, NSMutableURLRequest, NSObject, NSObjectProtocol, NSPoint,
    NSPointInRect, NSRect, NSSize, NSString, NSURL,
};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use raw_window_handle::RawWindowHandle;
use rune::{Runtime, WindowHandle};
use std::cell::{Cell, RefCell};
use std::ptr::{self, NonNull};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(crate) fn sync_player(runtime: &Runtime<State>) {
    if let Some(host) = &runtime.state.reader.youtube_host {
        host.borrow_mut().update(runtime);
    }
}

#[derive(Default)]
pub(crate) struct Host {
    window: Option<WindowHandle>,
    player: Option<Player>,
    staged: Option<Player>,
    hover: Option<(String, Instant)>,
    store: Option<Retained<WKWebsiteDataStore>>,
    warmed: Option<Retained<WKWebView>>,
    account_epoch: u64,
}

impl Host {
    pub(crate) fn set_window(&mut self, window: WindowHandle) {
        self.clear();
        self.window = Some(window);
    }

    pub(crate) fn clear(&mut self) {
        self.player = None;
        self.staged = None;
        self.hover = None;
    }

    pub(crate) fn park(&mut self) {
        let Some(player) = self.player.take() else {
            return;
        };
        if self.staged.is_none() && player.phase() == Phase::Ready {
            player.delegate.ivars().revision.set(None);
            player.clip.setHidden(true);
            unsafe { player.web.pauseAllMediaPlaybackWithCompletionHandler(None) };
            self.staged = Some(player);
        }
    }

    fn update(&mut self, runtime: &Runtime<State>) {
        let state = &runtime.state;
        let playback = &state.reader.youtube;
        let account_epoch = state.epoch.load(Ordering::Relaxed);
        if self.account_epoch != account_epoch {
            self.clear();
            self.warmed = None;
            self.store = None;
            self.account_epoch = account_epoch;
        }
        let Some(main_thread) = MainThreadMarker::new() else {
            return;
        };
        let Some(window) = self.window.clone() else {
            return;
        };
        let in_library = state.connection.session.is_some()
            && state.page == Page::Library
            && !state.library.trash;
        if !in_library {
            self.clear();
            return;
        }
        let current = state
            .reader
            .selected
            .as_deref()
            .filter(|_| playback.active() && !state.is_gallery())
            .and_then(|id| state.library.document(id))
            .and_then(|document| Some((document.id.as_str(), super::video_id(document)?)));
        if self.player.as_ref().is_some_and(|p| {
            p.delegate.ivars().revision.get() != Some(playback.revision)
                || !current
                    .as_ref()
                    .is_some_and(|(id, video)| p.matches(id, video))
        }) {
            self.player = None;
        }
        let preload = self.preload_target(runtime);
        if self.store.is_none()
            && current.is_none()
            && preload.is_none()
            && state
                .library
                .documents
                .iter()
                .any(|doc| LibraryFilter::YOUTUBE.matches(doc))
        {
            let web = new_web_view(main_thread, self.data_store());
            // Prime the local WebKit process without making a YouTube request.
            unsafe { web.loadHTMLString_baseURL(&NSString::from_str(""), None) };
            self.warmed = Some(web);
        }
        if current.is_none() && preload.is_none() {
            return;
        }
        let _ = window.with_raw_handle(|handle| {
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return;
            };
            // AppKit owns this view for the duration of the borrowed window handle.
            let root = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
            if let Some((id, video)) = current
                && self.player.is_none()
            {
                let player = if self.staged.as_ref().is_some_and(|player| {
                    player.matches(id, &video) && player.phase() != Phase::Failed
                }) {
                    self.staged.take()
                } else {
                    self.start_player(main_thread, root, state, id, video)
                };
                if let Some(player) = &player {
                    player.activate(playback.revision);
                } else {
                    state.worker().send(Event::YouTubePlayback(
                        id.to_owned(),
                        playback.revision,
                        Phase::Failed,
                    ));
                }
                self.player = player;
            }
            if let Some(player) = &mut self.player {
                let position = Position::reader(runtime, SLOT, 200.0);
                if let Some(position) = position {
                    player.position(root, position);
                }
                player
                    .clip
                    .setHidden(position.is_none() || player.phase() != Phase::Ready);
            }
            if let Some((id, video)) = preload
                && self.player.as_ref().is_none_or(|p| !p.matches(id, &video))
                && self.staged.as_ref().is_none_or(|p| !p.matches(id, &video))
            {
                self.staged = None;
                self.staged = self.start_player(main_thread, root, state, id, video);
            }
        });
    }

    fn preload_target<'a>(&mut self, runtime: &'a Runtime<State>) -> Option<(&'a str, String)> {
        let state = &runtime.state;
        let hovered = hovered_video(runtime);
        if self.hover.as_ref().map(|(id, _)| id.as_str()) != hovered {
            self.hover = hovered.map(|id| (id.to_owned(), Instant::now()));
        }
        if let Some(id) = hovered.filter(|_| {
            runtime.pressing()
                || self
                    .hover
                    .as_ref()
                    .is_some_and(|(_, since)| since.elapsed() >= Duration::from_millis(100))
        }) && let Some(video) = state.library.document(id).and_then(super::video_id)
        {
            return Some((id, video));
        }
        if self.staged.is_none()
            && state.is_gallery()
            && state.library.filter == Some(LibraryFilter::YOUTUBE)
        {
            return state
                .matching_documents()
                .find_map(|doc| Some((doc.id.as_str(), super::video_id(doc)?)));
        }
        None
    }

    fn start_player(
        &mut self,
        main_thread: MainThreadMarker,
        root: &NSView,
        state: &State,
        document: &str,
        video: String,
    ) -> Option<Player> {
        let web = self
            .warmed
            .take()
            .unwrap_or_else(|| new_web_view(main_thread, self.data_store()));
        let request = Request {
            document: document.to_owned(),
            revision: Cell::new(None),
            phase: Cell::new(Phase::Loading),
            video,
            worker: state.worker(),
            navigation: RefCell::new(None),
        };
        Player::start(main_thread, root, web, request)
    }

    fn data_store(&mut self) -> &WKWebsiteDataStore {
        self.store
            .get_or_insert_with(|| unsafe { WKWebsiteDataStore::nonPersistentDataStore() })
    }
}

fn hovered_video(runtime: &Runtime<State>) -> Option<&str> {
    let state = &runtime.state;
    if state.quick.open || state.capture.open || state.document_menu.is_some() {
        return None;
    }
    let (x, y) = runtime.pointer()?;
    let (container, prefix) = if state.is_gallery() {
        ("gallery-grid", "gallery-doc-")
    } else {
        ("sources-pane", "doc-")
    };
    if !runtime.contains(container, x, y) {
        return None;
    }
    let hit = runtime.element_at_in(container, x, y)?;
    let id = hit
        .path()
        .split('/')
        .find_map(|key| key.strip_prefix(prefix))?;
    state
        .library
        .document(id)
        .map(|document| document.id.as_str())
}

struct Player {
    clip: Retained<NSView>,
    web: Retained<WKWebView>,
    delegate: Retained<Navigation>,
    scroll_monitor: Option<Retained<AnyObject>>,
    last_frame: Option<(NSRect, NSRect)>,
}

fn new_web_view(main_thread: MainThreadMarker, store: &WKWebsiteDataStore) -> Retained<WKWebView> {
    unsafe {
        let config = WKWebViewConfiguration::new();
        config.setWebsiteDataStore(store);
        config.setMediaTypesRequiringUserActionForPlayback(
            WKAudiovisualMediaTypes::WKAudiovisualMediaTypeAll,
        );
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(560.0, 315.0));
        WKWebView::initWithFrame_configuration(main_thread.alloc(), frame, &config)
    }
}

impl Player {
    fn matches(&self, document: &str, video: &str) -> bool {
        let request = self.delegate.ivars();
        request.document == document && request.video == video
    }

    fn phase(&self) -> Phase {
        self.delegate.ivars().phase.get()
    }

    fn activate(&self, revision: u64) {
        self.delegate.ivars().revision.set(Some(revision));
        if self.phase() != Phase::Loading {
            self.delegate.ivars().report(self.phase());
        }
    }

    fn start(
        main_thread: MainThreadMarker,
        root: &NSView,
        web: Retained<WKWebView>,
        request: Request,
    ) -> Option<Self> {
        // All objects below are used on AppKit's main thread. The navigation
        // delegate is weakly held by WebKit and owned by Player.
        unsafe {
            let (referer, url) = embed_url(&request.video);
            let Some(url) = NSURL::URLWithString(&NSString::from_str(&url)) else {
                request.report(Phase::Failed);
                return None;
            };
            let mut navigation_request = NSMutableURLRequest::requestWithURL(&url);
            navigation_request.setTimeoutInterval(15.0);
            navigation_request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(&referer)),
                &NSString::from_str("Referer"),
            );
            let clip = NSView::initWithFrame(main_thread.alloc(), NSRect::default());
            clip.setWantsLayer(true);
            if let Some(layer) = clip.layer() {
                layer.setMasksToBounds(true);
            }
            clip.setHidden(true);
            web.stopLoading();
            let delegate: Retained<Navigation> = objc2::msg_send_id![
                super(main_thread.alloc::<Navigation>().set_ivars(request)),
                init
            ];
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            clip.addSubview(&web);
            root.addSubview(&clip);
            let scroll_monitor = forward_reader_scroll(clip.clone());
            let player = Self {
                clip,
                web,
                delegate,
                scroll_monitor,
                last_frame: None,
            };
            if let Some(navigation) = player.web.loadRequest(&navigation_request) {
                player.delegate.ivars().navigation.replace(Some(navigation));
            } else {
                player.delegate.ivars().report(Phase::Failed);
            }
            Some(player)
        }
    }

    fn position(&mut self, root: &NSView, position: Position) {
        let [x, y, w, h] = position.full;
        let [left, top, _, _] = position.visible;
        let frame = appkit_rect(root, position.visible);
        if self.last_frame.is_none_or(|(clip, _)| clip != frame) {
            unsafe { self.clip.setFrame(frame) };
        }
        let web_frame = appkit_rect(&self.clip, [x - left, y - top, w, h]);
        if self.last_frame.is_none_or(|(_, web)| web != web_frame) {
            unsafe { self.web.setFrame(web_frame) };
        }
        self.last_frame = Some((frame, web_frame));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            if let Some(monitor) = self.scroll_monitor.take() {
                NSEvent::removeMonitor(&monitor);
            }
            self.web.setNavigationDelegate(None);
            self.web.pauseAllMediaPlaybackWithCompletionHandler(None);
            self.web.stopLoading();
            self.clip.removeFromSuperview();
        }
    }
}

fn forward_reader_scroll(clip: Retained<NSView>) -> Option<Retained<AnyObject>> {
    // WebKit consumes wheel gestures over its frame. Give the same native event
    // to Rune's content view so its reader scrolls through the video.
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| unsafe {
        if clip.isHidden() {
            return event.as_ptr();
        }
        let wheel = event.as_ref();
        let same_window = MainThreadMarker::new()
            .and_then(|main_thread| wheel.window(main_thread))
            .zip(clip.window())
            .is_some_and(|(event_window, player_window)| ptr::eq(&*event_window, &*player_window));
        if same_window
            && NSPointInRect(
                clip.convertPoint_fromView(wheel.locationInWindow(), None),
                clip.bounds(),
            )
            .as_bool()
            && let Some(root) = clip.superview()
        {
            root.scrollWheel(wheel);
            return ptr::null_mut();
        }
        event.as_ptr()
    });
    unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::ScrollWheel, &handler)
    }
}

fn embed_url(video: &str) -> (String, String) {
    let bundle = unsafe { NSBundle::mainBundle().bundleIdentifier() }
        .map(|id| id.to_string())
        .unwrap_or_else(|| "now.savit.offline".into());
    let referer = format!("https://{bundle}/");
    let mut url = reqwest::Url::parse(&format!("https://www.youtube.com/embed/{video}"))
        .expect("validated YouTube video ID");
    url.query_pairs_mut()
        .append_pair("playsinline", "1")
        .append_pair("origin", referer.trim_end_matches('/'))
        .append_pair("widget_referrer", &referer);
    (referer, url.into())
}

struct Request {
    document: String,
    revision: Cell<Option<u64>>,
    phase: Cell<Phase>,
    video: String,
    worker: Worker,
    navigation: RefCell<Option<Retained<WKNavigation>>>,
}

impl Request {
    fn is_current_navigation(&self, navigation: Option<&WKNavigation>) -> bool {
        navigation.is_some_and(|navigation| {
            self.navigation
                .borrow()
                .as_deref()
                .is_some_and(|current| ptr::eq(current, navigation))
        })
    }

    fn matches_url(&self, url: &NSURL) -> bool {
        let Some(url) = (unsafe { url.absoluteString() })
            .and_then(|url| reqwest::Url::parse(&url.to_string()).ok())
        else {
            return false;
        };
        url.scheme() == "https"
            && url.host_str() == Some("www.youtube.com")
            && url.port().is_none()
            && url.path().strip_prefix("/embed/") == Some(self.video.as_str())
    }

    fn report(&self, phase: Phase) {
        self.phase.set(phase);
        if let Some(revision) = self.revision.get() {
            self.worker.send(Event::YouTubePlayback(
                self.document.clone(),
                revision,
                phase,
            ));
        }
    }
}

declare_class!(
    struct Navigation;

    unsafe impl ClassType for Navigation {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "SavitYouTubeNavigation";
    }

    impl DeclaredClass for Navigation {
        type Ivars = Request;
    }

    unsafe impl NSObjectProtocol for Navigation {}

    unsafe impl WKNavigationDelegate for Navigation {
        #[method(webView:decidePolicyForNavigationAction:decisionHandler:)]
        unsafe fn webView_decidePolicyForNavigationAction_decisionHandler(
            &self,
            _web: &WKWebView,
            action: &WKNavigationAction,
            decide: &Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let allowed = unsafe {
                action.targetFrame().is_some_and(|frame| {
                    if !frame.isMainFrame() {
                        return true;
                    }
                    action.request().URL().is_some_and(|url| self.ivars().matches_url(&url))
                })
            };
            decide.call((if allowed { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }

        #[method(webView:didFinishNavigation:)]
        unsafe fn webView_didFinishNavigation(&self, _web: &WKWebView, nav: Option<&WKNavigation>) {
            if self.ivars().is_current_navigation(nav) {
                self.ivars().report(Phase::Ready);
            }
        }

        #[method(webView:didFailProvisionalNavigation:withError:)]
        unsafe fn webView_didFailProvisionalNavigation_withError(
            &self, _web: &WKWebView, nav: Option<&WKNavigation>, error: &NSError,
        ) {
            if error.code() != -999 && self.ivars().is_current_navigation(nav) {
                self.ivars().report(Phase::Failed);
            }
        }

        #[method(webView:didFailNavigation:withError:)]
        unsafe fn webView_didFailNavigation_withError(
            &self, _web: &WKWebView, nav: Option<&WKNavigation>, error: &NSError,
        ) {
            if error.code() != -999 && self.ivars().is_current_navigation(nav) {
                self.ivars().report(Phase::Failed);
            }
        }

        #[method(webViewWebContentProcessDidTerminate:)]
        unsafe fn webViewWebContentProcessDidTerminate(&self, _web: &WKWebView) {
            self.ivars().report(Phase::Failed);
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Tx};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_gallery_video_can_be_prepared_before_it_is_selected() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.library.documents[1].source_url =
            Some("https://www.youtube.com/watch?v=M7lc1UVf-VE".into());
        state.shell.library_view = crate::layout::LibraryView::Gallery;
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("gallery-doc-two").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        let mut host = Host::default();
        assert!(host.preload_target(&runtime).is_none());
        host.hover.as_mut().unwrap().1 -= Duration::from_millis(100);
        assert_eq!(
            host.preload_target(&runtime),
            Some(("two", "M7lc1UVf-VE".into()))
        );
        assert_ne!(runtime.state.reader.selected.as_deref(), Some("two"));
    }

    #[test]
    fn reader_panel_border_does_not_hide_the_player_but_search_does() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.library.documents[1].source_url =
            Some("https://www.youtube.com/watch?v=M7lc1UVf-VE".into());
        state.shell.sources.set_open(false);
        state.select("two".into());
        state.reader.youtube_host = Some(Rc::new(RefCell::new(Host::default())));
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(Position::reader(&runtime, SLOT, 200.0).is_some());
        assert!(runtime.find("youtube-player-loading").is_some());
        assert!(runtime.find("youtube-player-retry").is_none());
        runtime.state.open_quick_search(&mut Tx::default());
        runtime.invalidate();
        runtime.frame(0.4);
        assert!(Position::reader(&runtime, SLOT, 200.0).is_none());
    }
}
