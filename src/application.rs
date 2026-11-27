//! Application scheduling and feature event dispatch.
use crate::{Event, State, Update, commands, date_groups};
use rune::Tx;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub(crate) fn poll(state: &mut State, now: f64, tx: &mut Tx) -> bool {
    // Device preferences have a separate lifetime from authenticated workers.
    let previous_layout = state.appearance.layout;
    let mut changed = state.appearance.poll();
    changed |= state.poll_meeting(tx);
    changed |= state.poll_meeting_notes(tx);
    changed |= state.poll_unfurl();
    let today = date_groups::Groups::now().today();
    if state.library.calendar_day != today {
        changed |= state.library.calendar_day != 0 && state.library_available();
        state.library.calendar_day = today;
    }
    if state.appearance.layout != previous_layout {
        state.shell.restore(state.appearance.layout);
    }
    if !state.demo && !rune::tooling::is_headless() && !state.shell.frame_registered {
        state.shell.frame_registered = rune_mac::remember_frame("SavitOfflineReader");
        if !state.shell.frame_registered {
            tx.wake_after(Duration::from_millis(50));
        }
    }
    while let Ok((generation, event)) = state.receiver.try_recv() {
        if generation != state.epoch.load(Ordering::SeqCst) {
            continue;
        }
        changed = true;
        dispatch(state, event, tx);
    }

    let level = if state.meeting.phase.capturing() {
        [&state.meeting.microphone, &state.meeting.system_audio]
            .into_iter()
            .filter(|source| source.available)
            .map(|source| source.level)
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max)
    } else if state.meeting.playing {
        state.meeting.playback_level
    } else {
        0.0
    };
    state.meeting.recorder_motion.playback(
        now,
        state.meeting.playback_position,
        state.meeting.duration,
        state.meeting.playing,
    );
    if state.meeting.recorder_motion.advance(
        now,
        level,
        state.page == crate::state::Page::Library
            && !state.is_gallery()
            && (state.meeting.phase == crate::meeting_view::MeetingPhase::Recording
                || state.meeting.playing),
    ) {
        // Only Live paint values change; do not rebuild the document at 60 Hz.
        tx.wake_after(Duration::from_millis(16));
    }
    changed |= state.validate_document_menu();
    changed |= state.poll_quick_search(tx);
    state.poll_semantic_index(tx);
    changed |= state.poll_reader_find(tx);
    changed |= state.poll_search_passage(tx);
    changed |= state.poll_x_previews(tx);
    changed |= state.poll_x_bookmarks(tx);
    changed |= state.poll_x_bookmark_refresh_notice(tx);
    state.poll_search(tx);
    if state.connection.session.is_some() && !state.demo {
        if !state.sync.syncing && !state.connection.busy && Instant::now() >= state.sync.next_sync {
            state.refresh();
            changed = true;
        }
        let wait = state
            .sync
            .next_sync
            .saturating_duration_since(Instant::now())
            .max(Duration::from_secs(1));
        tx.wake_after(wait);
    }
    changed |= state.start_queued_link(tx);
    changed |= state.poll_file_imports(tx);
    changed |= state.poll_local_links(tx);
    changed |= state.poll_processing_key(crate::processing_keys::ProcessingKey::Supadata);
    changed |= state.poll_processing_key(crate::processing_keys::ProcessingKey::Mistral);
    changed |= state.poll_processing_key(crate::processing_keys::ProcessingKey::Soniox);
    changed |= state.poll_processing_key(crate::processing_keys::ProcessingKey::MistralInsights);
    changed |= state.gallery.grouping.poll(now, tx);
    changed |= state.import_feedback.poll(tx);
    if changed {
        state.request_list_icons();
    }
    changed |= state.poll_ai(tx);
    changed |= state.poll_annotations(tx);
    changed |= state.poll_originals(tx);
    changed |= state.poll_reading(tx);
    changed |= state.poll_list_focus(tx);
    changed |= state.poll_trash_notices(Instant::now(), tx);
    if changed || state.menu_signature.is_empty() {
        let signature = commands::signature(state);
        if signature != state.menu_signature {
            if let Some(app) = &state.app {
                let _ = app.set_menu(
                    commands::items(state)
                        .into_iter()
                        .chain(crate::playground::menu_item()),
                );
            }
            state.menu_signature = signature;
        }
    }
    changed
}

fn dispatch(state: &mut State, event: Event, tx: &mut Tx) {
    match event {
        #[cfg(target_os = "macos")]
        Event::YouTubePlayback(document, revision, phase) => {
            let playback = &mut state.reader.youtube;
            if state.reader.selected.as_ref() == Some(&document)
                && playback.revision == revision
                && playback.active()
            {
                playback.phase = phase;
            }
        }
        Event::FileImport(result) => state.file_import_finished(result, tx),
        Event::LocalLink(result) => state.local_link_finished(result, tx),
        Event::LocalLinkArtwork(preview) => state.local_link_artwork_received(preview),
        Event::ProcessingKey(provider, result) => state.processing_key_finished(provider, result, tx),
        Event::FilePrepared(id, document) => state.import_feedback.prepared(&id, document),
        Event::FileUploadStarted(id) => {
            state.import_feedback.set(&id, crate::import_feedback::Phase::Uploading, None, false);
        }
        Event::Meeting(event) => state.meeting_event(event),
        Event::MeetingProcessing(result) => state.meeting_processing_finished(result, tx),
        Event::LiveMeeting(update) => state.local_live_received(update, tx),
        Event::FluidSpeechProgress(bytes) => state.meeting_processing.fluid.downloaded = bytes,
        Event::FluidSpeechChanged(result) => state.fluid_speech_changed(result),
        Event::MeetingNotes(document, result) => state.meeting_notes_received(document, result),
        Event::OriginalSnapshots(values) => state.original_snapshots(values),
        Event::OriginalProgress(request, bytes, total) => {
            state.original_progress(request, bytes, total)
        }
        Event::OriginalFinished(request, result) => state.original_finished(request, result, tx),
        Event::AiLocalDone(r, error) => state.ai_local_done(r, error, tx),
        Event::AnnotationsLocalDone(r, error) => state.annotations_local_done(r, error, tx),
        Event::DocumentNotesCached(r, notes) => state.document_notes_cached(r, notes),
        Event::AnnotationsCached(r, v) => state.annotations_cached(r, v, tx),
        Event::AnnotationsRead(r, v) => state.annotations_received(r, v, tx),
        Event::AnnotationWritten(r, w, v) => state.annotation_written(r, w, v, tx),
        Event::AiCached(request, value) => state.ai_cached(request, value, tx),
        Event::AiRead(request, value) => state.ai_received(request, value, tx),
        Event::AiMutation(request, operation, value) => {
            state.ai_mutated(request, operation, value, tx)
        }
        Event::TrashSaved(document, warning) => {
            state.trash_saved(document, warning, tx);
            state.invalidate_source_search();
        }
        Event::TrashFailed(id, error) => {
            state.trash_failed(id, error, tx);
            state.invalidate_source_search();
        }
        Event::InfoSaved(document, warning) => {
            state.info_saved(document, warning, tx);
            state.invalidate_source_search();
        }
        Event::InfoTags(request, workspace, result) => {
            state.info_tags_received(request, workspace, result)
        }
        Event::InfoFailed(id, error) => state.info_failed(&id, error),
        Event::LinkSaved(document) => {
            state.capture_saved(document, tx);
            state.invalidate_source_search();
        }
        Event::LinkProgress(status) => {
            let id = status.document.id.clone();
            let before = state.source_search_document_signature(&id);
            state.capture_progress(status, tx);
            if before != state.source_search_document_signature(&id) {
                state.invalidate_source_search();
            }
        }
        Event::LinkSaveFailed(error) => state.capture_failed(error, tx),
        Event::LinkWatchFailed(id, message) => state.capture_watch_failed(&id, message),
        Event::XBookmarks(generation, result) => state.x_bookmarks_received(generation, result, tx),
        Event::XBookmarkCheckFinished { manual, result } => {
            state.x_bookmark_check_finished(manual, result, tx)
        }
        Event::XPreviews(started, ids, result) => state.x_previews_received(started, ids, result),
        Event::CachedLibrary(documents, sources) => {
            state.reader.x_previews.restore(sources);
            state.library_received(documents);
            state.request_reader_images();
        }
        Event::CacheReady => {
            // Warming can repair missing/corrupt cached bodies and remove FTS rows.
            state.invalidate_source_search();
            if state.is_local_library() {
                state.connection.busy = false;
                state.sync.sync_status = "Stored on this Mac".into();
            } else {
                state.poll_x_previews(tx);
                state.refresh();
                state.start_x_bookmark_check(false);
            }
        }
        Event::ReadingRestored(positions) => {
            for (key, position) in positions {
                state.reading.positions.entry(key).or_insert(position);
            }
            if !state.reading.user_changed {
                state.reconcile_workspace();
            }
        }
        Event::OrganizationWritten(operation, result) => {
            state.organization_written(operation, result, tx)
        }
        Event::CollectionRestored(collection) => {
            if !state.library.workspace_changed {
                state.library.collection = collection.filter(|id| {
                    state.library.collections.iter().any(|c| {
                        &c.id == id && Some(&c.workspace_id) == state.library.workspace.as_ref()
                    })
                });
                state.reconcile_workspace();
            }
        }
        Event::WorkspaceRestored(workspace) => {
            if !state.library.workspace_changed {
                state.library.workspace =
                    workspace.filter(|id| state.library.workspaces.iter().any(|w| &w.id == id));
                state.reconcile_workspace();
            }
        }
        Event::Update(Update::Workspaces(workspaces)) => {
            if state.organization.busy || state.organization.catalog_dirty {
                return;
            }
            state.library.workspaces = workspaces;
            if state
                .library
                .workspace
                .as_ref()
                .is_some_and(|id| !state.library.workspaces.iter().any(|w| &w.id == id))
            {
                state.library.workspace = None;
                state.reconcile_workspace();
            }
        }
        Event::Update(Update::Collections(collections)) => {
            if state.organization.busy || state.organization.catalog_dirty {
                return;
            }
            state.library.collections = collections;
            if state
                .library
                .collection
                .as_ref()
                .is_some_and(|id| !state.library.collections.iter().any(|c| &c.id == id))
            {
                state.library.collection = None;
            }
            state.reconcile_workspace();
        }
        Event::Update(Update::Documents(documents)) => state.library_received(documents),
        Event::Update(Update::Sidecar(value)) => state.sidecar_received(value, tx),
        Event::BookOutlineLoaded(id, key, book) => {
            if !state.book_outline_is_current(&id, &key) {
                state.book_outline_received(id, key, book, tx);
            }
        }
        Event::Update(Update::Originals(values)) => state.original_snapshots(values),
        Event::Update(Update::Source { id, key, content }) => {
            state.source_received(id, key, content, tx)
        }
        Event::SourceDownloading(id, key) => state.source_downloading(id, key),
        Event::Update(Update::Unavailable {
            id,
            key,
            preview_only,
        }) => state.source_unavailable(id, key, preview_only),
        Event::SourceFailed(id, key, error) => state.source_failed(id, key, error),
        Event::Unfurled(url, value) => state.received_unfurl(url, value),
        Event::ImagesChanged => {
            // Resource readiness is data, not a layout transition. Morphing
            // Markdown's small alt row into a full image causes visible jumps.
            tx.instant();
            state.update_source();
        }
        Event::SyncDone(summary) => state.sync_finished(summary),
        Event::SearchResults(request, ids) => state.search_results(request, ids),
        Event::QuickResults(request, results) => state.quick_results(request, results, tx),
        Event::QuickSemanticResults(request, hits) => state.quick_semantic_results(request, hits, tx),
        Event::SemanticIndexed { wrote, retry } => state.semantic_index_finished(wrote, retry),
        Event::SemanticModelDownloaded(ready) => state.semantic_model_downloaded(ready),
        Event::ReaderFindResults(request, matches, truncated) => {
            state.reader_find_results(request, matches, truncated, tx)
        }
        Event::QuickPreview(request, result) => state.quick_preview_received(request, result),
        Event::Failed(error) | Event::SyncFailed(error) => {
            state.invalidate_source_search();
            state.fail(error);
        }
    }
}
