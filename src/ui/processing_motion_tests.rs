//! Native import receipts replace only their compact library identity slots.
use super::*;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use std::sync::Arc;

const STEP: f64 = 1.0 / 120.0;
fn scene(dark: bool, reduced: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.images = Some(crate::image_store::Store::for_tests());
    let decoder = rune::ImageCache::new(Arc::new(|| {}));
    let pixels = decoder.rgba(20, 20, vec![160; 20 * 20 * 4]);
    pixels.wait().unwrap();
    for dark in [false, true] {
        state.images.as_ref().unwrap().insert_ready(
            crate::image_store::Key::Icon("https://example.com/favicon.ico".into(), dark),
            pixels.clone(),
        );
    }
    for id in ["one", "two"] {
        let document = state
            .library
            .documents
            .iter()
            .find(|doc| doc.id == id)
            .unwrap()
            .clone();
        state.capture.imports.insert(
            id.into(),
            crate::capture::Import {
                document,
                stage: "processing".into(),
                error: None,
            },
        );
    }
    let mut rt = Runtime::new(state, view, (1280.0, 900.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    frames(&mut rt, 40);
    rt
}
fn frames(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(STEP);
    }
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing active {key}"))
}
fn row_child(rt: &Runtime<State>, id: &str, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| {
            e.key.as_deref() == Some(key) && e.path.contains(&format!("doc-{id}/")) && !e.exiting
        })
        .unwrap_or_else(|| panic!("missing {id}/{key}"))
}
fn progress(rt: &mut Runtime<State>, id: &str, stage: &str, error: Option<&str>) {
    let document = rt
        .state
        .library
        .documents
        .iter()
        .find(|doc| doc.id == id)
        .unwrap()
        .clone();
    let status = crate::client::LinkStatus {
        user_id: "preview".into(),
        document,
        stage: stage.into(),
        error: error.map(str::to_owned),
    };
    rt.update(move |s, tx| s.capture_progress(status, tx));
    rt.frame(0.0);
}
fn row_loaders(rt: &Runtime<State>, id: &str) -> usize {
    rt.elements()
        .into_iter()
        .filter(|e| {
            e.key.as_deref() == Some("import-loading-shader")
                && e.path.contains(&format!("doc-{id}/"))
        })
        .count()
}
#[test]
fn completed_receipt_fades_the_real_site_identity_and_host_without_moving_reader_or_rows() {
    for dark in [false, true] {
        for reduced in [false, true] {
            let mut rt = scene(dark, reduced);
            let source = rt.state.reader.sources.clone();
            let mapped = rt.state.reader.source_mapping.as_ref().unwrap().clone();
            let article = element(&rt, "source-article").rect;
            let sources = element(&rt, "sources-pane").rect;
            let row = element(&rt, "doc-one").rect;
            let title = element(&rt, "doc-title-one").rect;
            let slot = element(&rt, "doc-identity-slot-one").rect;
            let detail = element(&rt, "doc-detail-slot-one").rect;
            assert_eq!([slot[2], slot[3]], [20.0, 20.0]);
            assert_eq!(row_loaders(&rt, "one"), 1);
            progress(&mut rt, "one", "completed", None);
            rt.frame(STEP);
            let icon = row_child(&rt, "one", "site-icon");
            let host = element(&rt, "doc-detail-one-completed-false");
            assert!(
                icon.opacity > 0.0 && icon.opacity < 1.0,
                "replacement identity fades natively"
            );
            assert!(
                host.opacity > 0.0 && host.opacity < 1.0,
                "metadata crossfades"
            );
            assert_eq!(host.text.as_deref(), Some("example.com"));
            assert_eq!(
                row_loaders(&rt, "one"),
                0,
                "terminal receipt removes the live shader immediately"
            );
            for _ in 0..60 {
                rt.frame(STEP);
                assert_eq!(element(&rt, "doc-one").rect, row);
                assert_eq!(element(&rt, "doc-title-one").rect, title);
                assert_eq!(element(&rt, "doc-identity-slot-one").rect, slot);
                assert_eq!(element(&rt, "doc-detail-slot-one").rect, detail);
                assert_eq!(element(&rt, "source-article").rect, article);
                assert_eq!(element(&rt, "sources-pane").rect, sources);
            }
            assert_eq!(row_child(&rt, "one", "site-icon").opacity, 1.0);
            assert_eq!(rt.state.reader.sources, source);
            let current = rt.state.reader.source_mapping.as_ref().unwrap();
            assert_eq!(current.text, mapped.text);
            assert_eq!(current.source_range(0..10), mapped.source_range(0..10));
            assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        }
    }
}
#[test]
fn terminal_failures_are_honest_and_nonselected_progress_never_navigates() {
    for (stage, label, error) in [
        (
            "failed",
            "Extraction failed",
            Some("The site blocked extraction."),
        ),
        ("cancelled", "Extraction cancelled", None),
        (
            "unavailable",
            "Updates unavailable",
            Some("Updates were interrupted."),
        ),
        (
            "processing",
            "Extraction failed",
            Some("The provider returned an error."),
        ),
    ] {
        let mut rt = scene(false, false);
        let article = element(&rt, "source-article").rect;
        let cached = rt.state.reader.sources.clone();
        let row = element(&rt, "doc-two").rect;
        progress(&mut rt, "two", stage, error);
        frames(&mut rt, 60);
        assert_eq!(row_loaders(&rt, "two"), 0);
        assert!(rt.elements().iter().any(|e| !e.exiting
            && e.path.contains("doc-two/")
            && e.text.as_deref() == Some(label)));
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.path.contains("doc-two/") && e.text.as_deref() == Some("Ready"))
        );
        assert_eq!(element(&rt, "doc-two").rect, row);
        assert_eq!(element(&rt, "source-article").rect, article);
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        assert_eq!(rt.state.reader.sources, cached);
        rt.update(|_, tx| tx.focus("doc-one", true));
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(
            rt.state.reader.selected.as_deref(),
            Some("two"),
            "terminal rows retain native list keyboard routing"
        );
    }
}
#[test]
fn processing_receipts_preserve_native_selection_and_copy_from_the_published_source() {
    let mut rt = scene(false, false);
    let paragraph = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.contains("source-markdown/")
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("Good ideas"))
        })
        .unwrap();
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.update(|_, tx| tx.select_text(&paragraph.path, 0..10));
    rt.frame(0.0);
    rt.frame(0.0);
    assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
    progress(&mut rt, "two", "completed", None);
    frames(&mut rt, 40);
    assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
    let mods = Mods {
        cmd: true,
        ..Default::default()
    };
    rt.key(KeyEvent {
        key: Key::Command('c'),
        mods,
    });
    rt.frame(STEP);
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("Good ideas")
    );
}
#[test]
fn drop_toast_holds_its_frame_and_stops_dither_on_failure() {
    let mut rt = scene(false, false);
    rt.poll = Some(crate::poll);
    rt.paste("https://example.com/new");
    rt.frame(0.0);
    frames(&mut rt, 40);
    let before = element(&rt, "drop-progress-toast").rect;
    assert!(rt.find("drop-toast-dither").is_some());
    rt.state
        .worker()
        .send(crate::Event::LinkSaveFailed(crate::ApiError::Network));
    rt.frame(0.0);
    frames(&mut rt, 40);
    assert_eq!(element(&rt, "drop-progress-toast").rect, before);
    assert!(rt.find("drop-toast-dither").is_none());
    assert!(rt.find("import-retry").is_some());
    assert!(!rt.state.capture.open);
    let request = rt.state.capture.submission.as_ref().unwrap().2.clone();
    let (_, x, y) = rt
        .elements()
        .into_iter()
        .filter(|element| {
            element.key.as_deref() == Some("import-retry")
                && element.path.contains("drop-progress-toast")
                && !element.exiting
        })
        .map(|element| {
            (
                element.path,
                element.rect[0] + element.rect[2] / 2.0,
                element.rect[1] + element.rect[3] / 2.0,
            )
        })
        .next()
        .unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.state.capture.busy);
    assert_eq!(rt.state.capture.submission.as_ref().unwrap().2, request);
    assert_eq!(rt.state.import_feedback.entries.len(), 1);
}

#[test]
fn browser_url_drop_replaces_the_gallery_placeholder_in_place_and_keeps_the_gallery_open() {
    let mut rt = scene(false, false);
    rt.poll = Some(crate::poll);
    rt.update(|s, tx| {
        s.switch_workspace(Some("research".into()), tx);
        s.set_library_view(crate::layout::LibraryView::Gallery, tx);
    });
    frames(&mut rt, 40);
    rt.drag_urls(Some((900.0, 220.0)));
    frames(&mut rt, 2);
    assert!(rt.find("drop-target").is_some());
    rt.drop_urls(
        vec!["https://example.com/from-browser".into()],
        Some((900.0, 220.0)),
    );
    frames(&mut rt, 40);
    let receipt = &rt.state.import_feedback.entries[0];
    let slot = format!("import-slot-{}", receipt.id);
    let pending = element(&rt, &slot).rect;
    assert_eq!(receipt.workspace, "research");
    assert_eq!(receipt.title, "example.com");
    assert_eq!(rt.state.library.documents.len(), 4);
    assert!(rt.find("import-placeholder").is_some());
    assert!(rt.find("drop-toast-detail-Saving link…").is_some());
    let document = crate::Document {
        id: "browser-import".into(),
        title: "An article from the browser".into(),
        kind: "web_article".into(),
        source_url: Some("https://example.com/from-browser".into()),
        workspace_id: Some("research".into()),
        ..Default::default()
    };
    rt.state
        .worker()
        .send(crate::Event::LinkSaved(document.clone()));
    rt.frame(0.0);
    frames(&mut rt, 40);
    assert!(rt.state.is_gallery());
    assert_eq!(element(&rt, &slot).rect, pending);
    assert!(rt.find("gallery-doc-browser-import").is_some());
    assert!(rt.find("import-placeholder").is_none());
    assert!(rt.find("drop-toast-detail-Getting article…").is_some());
    rt.state
        .worker()
        .send(crate::Event::LinkProgress(crate::client::LinkStatus {
            user_id: "preview".into(),
            document,
            stage: "completed".into(),
            error: None,
        }));
    rt.frame(0.0);
    frames(&mut rt, 35);
    assert_eq!(element(&rt, &slot).rect, pending);
    assert!(rt.find("drop-toast-detail-Ready in Research").is_some());
    assert!(rt.find("drop-toast-dither").is_none());
}

#[test]
fn dismissing_the_import_toast_keeps_an_inert_exit_frame() {
    let mut rt = scene(false, false);
    rt.paste("https://example.com/new");
    rt.frame(0.0);
    frames(&mut rt, 40);
    let before = element(&rt, "drop-progress-toast").rect;
    let (x, y) = rt.find("drop-toast-dismiss").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(STEP);
    assert!(rt.state.import_feedback.notice.is_none());
    frames(&mut rt, 6);
    let exiting = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("drop-progress-toast") && element.exiting)
        .unwrap();
    assert!(exiting.rect[1] > before[1]);
    assert!(exiting.opacity > 0.0 && exiting.opacity < 1.0);
    frames(&mut rt, 42);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("drop-progress-toast"))
    );
    assert!(rt.state.capture.busy, "dismissal leaves the import running");
}
