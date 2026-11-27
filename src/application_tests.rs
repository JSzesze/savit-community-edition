use super::*;
use rune::{Env, Runtime};
#[test]
fn changing_appearance_preserves_the_selected_source_and_active_workers() {
    let mut state = State::default();
    library_scene(&mut state);
    let selected = state.reader.selected.clone();
    let source = state.reader.source.clone();
    let worker = state.worker();
    state.set_appearance(theme::Appearance::Dark);
    state.set_theme_variant(theme::ThemeVariant::Paper);
    assert_eq!(state.reader.selected, selected);
    assert_eq!(state.reader.source, source);
    assert!(worker.active());
}

#[test]
fn disconnect_keeps_device_appearance_preferences() {
    let mut state = State::default();
    library_scene(&mut state);
    state.set_appearance(theme::Appearance::Light);
    state.set_theme_variant(theme::ThemeVariant::Slate);
    state.clear_session();
    assert_eq!(
        state.appearance.settings.appearance,
        theme::Appearance::Light
    );
    assert_eq!(
        state.appearance.settings.variant,
        theme::ThemeVariant::Slate
    );
    assert!(state.connection.session.is_none());
    assert!(state.library.documents.is_empty());
}

#[test]
fn an_account_epoch_change_releases_images_and_failed_disconnect_can_restart_them() {
    let mut state = State::default();
    library_scene(&mut state);
    state.images = Some(image_store::Store::for_tests());
    let old_worker = state.worker();
    state.advance_account_epoch();
    state.connection.busy = true;
    assert!(state.images.is_none());
    assert!(!old_worker.active());
    state.fail(ApiError::Network);
    state.demo = false;
    state.connection.session.as_mut().unwrap().api_base_url = "https://test.convex.site".into();
    state.ensure_image_store();
    assert!(state.images.is_some());
    assert!(state.worker().active());
    // Creating an idle store starts no disk, network or decoder requests.
}

#[test]
fn performance_scene_has_deterministic_appearance() {
    let mut state = State::default();
    state.set_appearance(theme::Appearance::Dark);
    state.set_theme_variant(theme::ThemeVariant::Paper);
    performance::scene(&mut state);
    assert_eq!(state.appearance.settings, theme::ThemeSettings::default());
    assert!(state.demo);
}

#[test]
fn changing_the_selected_source_generation_clears_the_old_body() {
    let mut state = State::default();
    library_scene(&mut state);
    assert!(state.reader.source.is_some());
    let mut documents = state.library.documents.clone();
    documents[0].source_key = "replacement".into();
    state
        .worker()
        .send(Event::Update(Update::Documents(documents)));
    poll(&mut state, 0.0, &mut Tx::default());
    assert!(state.reader.source.is_none());
    assert!(!state.reader.sources.contains_key("one"));
}
#[test]
fn body_cache_stays_bounded_and_keeps_the_selected_source() {
    let mut state = State::default();
    state.reader.selected = Some("pinned".into());
    state.insert_source("pinned".into(), "v1".into(), "x".repeat(1024 * 1024));
    for index in 0..40 {
        state.insert_source(format!("doc{index}"), "v1".into(), "x".repeat(1024 * 1024));
    }
    assert!(state.reader.sources.contains_key("pinned"));
    assert!(
        state
            .reader
            .sources
            .values()
            .map(|(_, body)| body.len())
            .sum::<usize>()
            <= 32 * 1024 * 1024
    );
}
#[test]
fn cached_document_switches_open_the_recording_document_with_its_transcript_on_demand() {
    let mut state = State::default();
    library_scene(&mut state);
    state.meeting = meeting_view::MeetingView::preview_scene(meeting_view::MeetingPhase::Ready);
    state.meeting.document_id = Some("three".into());
    let mut rt = Runtime::new(state, ui::view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("tab-0").is_none());
    assert!(rt.find("source-reader").is_some());
    let (x, y) = rt.find("doc-three").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("three"));
    assert!(rt.state.reader.source.is_none());
    assert!(rt.find("source-reader").is_some());
    assert!(rt.find("meeting-reader").is_none());
    assert!(rt.find("recording-hero").is_some());
    assert!(rt.find("source-article").is_some());
    assert!(rt.find("transcript-entry").is_none());
    assert!(rt.find("meeting-transcript").is_none());
    assert!(!rt.state.reader.loading_reading);
    let (x, y) = rt.find("document-content-switch/segment1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.state.meeting.show_transcript);
    assert!(rt.find("meeting-transcript").is_some());
    assert!(rt.find("source-markdown").is_none());
}
#[test]
fn cancelled_worker_results_cannot_repopulate_the_library() {
    let mut state = State::default();
    let worker = state.worker();
    worker.send(Event::Update(Update::Documents(vec![Document {
        id: "old".into(),
        ..Default::default()
    }])));
    state.clear_session();
    assert!(!poll(&mut state, 0.0, &mut Tx::default()));
    assert!(state.library.documents.is_empty());
}
#[test]
fn a_stale_source_cannot_replace_the_selected_generation() {
    let mut state = State::default();
    library_scene(&mut state);
    state.reader.source = None;
    state.worker().send(Event::Update(Update::Source {
        id: "one".into(),
        key: "stale".into(),
        content: "wrong".into(),
    }));
    poll(&mut state, 0.0, &mut Tx::default());
    assert!(state.reader.source.is_none());
}

#[test]
fn a_link_saved_from_gallery_opens_its_reader_with_a_gallery_return_path() {
    let mut state = State::default();
    library_scene(&mut state);
    state.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
    state.worker().send(Event::LinkSaved(Document {
        id: "new-capture".into(),
        title: "Saved from gallery".into(),
        workspace_id: Some("personal".into()),
        source_key: "queued".into(),
        ..Default::default()
    }));
    poll(&mut state, 0.0, &mut Tx::default());
    assert!(state.gallery.reading);
    assert_eq!(state.reader.selected.as_deref(), Some("new-capture"));
    assert_eq!(state.shell.library_view, layout::LibraryView::Gallery);
    let mut runtime = Runtime::new(state, ui::view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    assert!(runtime.find("back-to-gallery").is_some());
    assert!(runtime.find("source-reader").is_some());
}
