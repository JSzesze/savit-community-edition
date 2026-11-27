//! Local library startup, recovery and background workers.
use crate::{ApiError, Cache, Event, State, Update, Worker, reading, sync};
use rune::Waker;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

impl State {
    pub(crate) fn is_local_library(&self) -> bool {
        self.local_library.is_some()
    }

    pub(crate) fn library_available(&self) -> bool {
        self.is_local_library() || self.connection.session.is_some()
    }

    pub(crate) fn library_cache(&self) -> Option<Cache> {
        self.local_library.clone().or_else(|| {
            self.connection.session.as_ref().and_then(|session| Cache::for_session(session).ok())
        })
    }

    pub(crate) fn open_local_library(&mut self, cache: Cache) {
        debug_assert!(self.connection.session.is_none());
        self.local_library = Some(cache.clone());
        self.load_cache_from(cache);
    }

    pub(crate) fn advance_account_epoch(&mut self) {
        self.close_youtube();
        #[cfg(target_os = "macos")]
        self.close_office_preview();
        self.meeting_shutdown();
        self.meeting_processing.fluid = Default::default();
        self.meeting_processing.live.clear();
        // Store workers belong to this account generation, including when an
        // attempted disconnect fails and the signed-in session remains usable.
        self.close_menus();
        self.images = None;
        self.source_list = Default::default();
        self.info = Default::default();
        self.annotations.cancel_requests();
        self.annotations = Default::default();
        self.originals = Default::default();
        self.deletion = Default::default();
        self.unfurls = Default::default();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.ai = Default::default();
        self.quick = Default::default();
        self.semantic_index = Default::default();
        self.reader.search_passage = None;
        self.find = Default::default();
        self.x_bookmarks.reset();
        self.x_bookmark_checking = false;
        self.x_bookmark_refresh_notice = None;
        self.reader.x_previews.invalidate();
    }
    pub(crate) fn worker(&self) -> Worker {
        Worker {
            epoch: self.epoch.clone(),
            generation: self.epoch.load(Ordering::SeqCst),
            sender: self.sender.clone(),
            waker: self.waker.clone(),
        }
    }
    fn load_cache_from(&mut self, cache: Cache) {
        // No local import may race the library snapshot sent by this worker.
        let local = self.is_local_library();
        self.connection.busy = local;
        self.reading.writer = Some(reading::Writer::start(
            cache.clone(),
            self.epoch.clone(),
            self.epoch.load(Ordering::SeqCst),
        ));
        self.sync.sync_status = "Opening saved library…".into();
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), ApiError> {
                if let Some((workspaces, selected, positions, collections, collection)) = cache
                    .access(&|| worker.active(), |s| {
                        Ok((
                            s.load_workspaces()?,
                            s.selected_workspace()?,
                            s.load_reading_positions()?,
                            s.load_collections()?,
                            s.selected_collection()?,
                        ))
                    })?
                {
                    worker.send(Event::Update(Update::Workspaces(workspaces)));
                    worker.send(Event::Update(Update::Collections(collections)));
                    worker.send(Event::ReadingRestored(positions));
                    worker.send(Event::WorkspaceRestored(selected));
                    worker.send(Event::CollectionRestored(collection));
                }
                let (documents, x_sources) = cache
                    .access(&|| worker.active(), |s| Ok((s.load_documents()?, s.load_x_sources().unwrap_or_default())))?
                    .unwrap_or_default();
                let warm = if local {
                    Vec::new()
                } else {
                    documents.iter().take(256).rev().filter(|d| !d.is_transcript()).cloned().collect()
                };
                worker.send(Event::CachedLibrary(documents, x_sources));
                if let Some(originals) =
                    cache.access(&|| worker.active(), |s| s.load_originals())?
                {
                    worker.send(Event::OriginalSnapshots(originals));
                }
                // The cloud cache warms its bounded synced bodies. A local
                // library opens from metadata and reads sources on demand.
                for chunk in warm.chunks(32) {
                    let sources = cache
                        .access(&|| worker.active(), |s| {
                            chunk
                                .iter()
                                .map(|d| {
                                    s.read_source_at(&d.id, &d.source_key).map(|text| {
                                        text.map(|t| (d.id.clone(), d.source_key.clone(), t))
                                    })
                                })
                                .collect::<Result<Vec<_>, _>>()
                        })?
                        .unwrap_or_default();
                    for (id, key, content) in sources.into_iter().flatten() {
                        worker.send(Event::Update(Update::Source { id, key, content }));
                    }
                }
                worker.send(Event::CacheReady);
                Ok(())
            })();
            if let Err(error) = result {
                worker.send(Event::SyncFailed(error));
            }
        });
    }
    pub(crate) fn refresh(&mut self) {
        if self.demo || self.sync.syncing || self.connection.busy {
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        self.sync.syncing = true;
        if !self.organization.busy {
            self.organization.catalog_dirty = false;
        }
        self.sync.sync_status = "Checking for new documents…".into();
        self.error = None;
        self.sync.next_sync = Instant::now() + Duration::from_secs(60);
        let preferred = self.reader.selected.clone();
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = Cache::for_session(&session).and_then(|cache| {
                sync::run(
                    &sync::HttpRemote(session),
                    &cache,
                    preferred.as_deref(),
                    &|| worker.active(),
                    &|update| worker.send(Event::Update(update)),
                )
            });
            match result {
                Ok(summary) => worker.send(Event::SyncDone(summary)),
                Err(error) => worker.send(Event::SyncFailed(error)),
            }
        });
    }
    pub(crate) fn clear_session(&mut self) {
        self.organization = Default::default();
        self.library.collections.clear();
        self.library.collection = None;
        self.library.filter = None;
        self.files = Default::default();
        self.import_feedback = Default::default();
        self.capture = Default::default();
        self.local_links = Default::default();
        self.gallery = Default::default();
        self.library.scroll.set([0.0; 2]);
        self.library.pending_list_focus = None;
        self.reader.scroll.set([0.0; 2]);
        self.advance_account_epoch();
        self.connection.session = None;
        self.local_library = None;
        self.reading = reading::ReadingState::default();
        self.library.trash = false;
        self.library.clear_documents();
        self.library.visible_icons.clear();
        self.library.workspaces.clear();
        self.library.workspace = None;
        self.library.workspace_open = false;
        self.library.workspace_changed = false;
        self.library.workspace_epoch.fetch_add(1, Ordering::SeqCst);
        self.reader.sources.clear();
        self.reader.source_order.clear();
        self.reader.source_requests.clear();
        self.reader.source_pending.clear();
        self.reader.x_previews = Default::default();
        self.reader.source = None;
        self.reader.selected = None;
        self.connection.busy = false;
        self.sync.syncing = false;
        self.reader.loading_reading = false;
        self.reader.fetching_source = false;
        self.reader.error = None;
        self.reader.reflow_fraction = None;
        self.search.edit = rune::TextEdit::default();
        self.search.hits = None;
        self.search.query.clear();
        self.search.due = None;
        self.sync.sync_status.clear();
        self.sync.offline = false;
    }
    pub(crate) fn fail(&mut self, error: ApiError) {
        if self.is_local_library() {
            self.connection.busy = false;
            self.error = Some(error.message());
            return;
        }
        self.connection.busy = false;
        self.sync.syncing = false;
        self.reader.loading_reading = false;
        self.sync.offline = matches!(error, ApiError::Network);
        self.sync.sync_status = if self.sync.offline {
            "Offline · saved library".into()
        } else {
            "Sync paused · retry available".into()
        };
        if !self.sync.offline || self.library.documents.is_empty() {
            self.error = Some(error.message());
        }
    }
}

pub(crate) fn setup(state: &mut State, wake: Waker) {
    state.waker = Some(wake.clone());
    if state.demo || rune::tooling::is_headless() {
        return;
    }
    state.appearance.start(wake);
    state.open_local_library(Cache::local());
}

impl State {
    pub(crate) fn sync_finished(&mut self, summary: sync::Summary) {
        self.sync.syncing = false;
        self.sync.offline = false;
        if self.organization.catalog_dirty {
            self.sync.next_sync = Instant::now();
        }
        self.sync.sync_status = if summary.pending > 0 {
            format!("Saved locally · {} sources unavailable", summary.pending)
        } else if summary.downloaded > 0 {
            format!("Saved locally · {} downloaded", summary.downloaded)
        } else {
            "Saved locally · up to date".into()
        };
    }
}
