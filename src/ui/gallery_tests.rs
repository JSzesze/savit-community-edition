use super::*;
use crate::layout::LibraryView;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn runtime(large: bool) -> Runtime<State> {
    let mut state = State::default();
    if large {
        crate::performance::scene(&mut state);
    } else {
        crate::library_scene(&mut state);
    }
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.poll = Some(crate::poll);
    runtime.on_key = Some(crate::on_key);
    runtime.frame(0.0);
    runtime.frame(0.2);
    runtime
}

fn click(runtime: &mut Runtime<State>, target: &str) {
    let (x, y) = runtime
        .find(target)
        .unwrap_or_else(|| panic!("missing {target}"));
    runtime.pointer_down(x, y);
    assert!(
        runtime.take_titlebar_action().is_none(),
        "{target} cannot drag the window"
    );
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
    runtime.frame(0.2);
}

fn key(runtime: &mut Runtime<State>, key: Key) {
    runtime.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    runtime.frame(0.2);
}

fn advance_zoom(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 120.0);
    }
}

#[track_caller]
fn zoom_bounds(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    let (ancestor, leaf) = key
        .rsplit_once('/')
        .map_or((None, key), |(a, k)| (Some(a), k));
    let element = rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.key.as_deref() == Some(leaf)
                && ancestor.is_none_or(|a| e.path.split('/').any(|part| part == a))
        });
    let Some(element) = element else { panic!("missing {key}") };
    element.rect
}

#[track_caller]
fn assert_zoom_lands_at(actual: [f32; 4], expected: [f32; 4]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1.0, "{actual:?} vs {expected:?}");
    }
}

fn press_for_zoom(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn image_reader_returns_to_a_distant_virtual_card() {
    let mut rt = runtime(true);
    rt.update(|s, _| {
        for doc in &mut s.library.documents {
            doc.thumbnail_url = Some("https://example.com/gallery-cover.png".into());
        }
    });
    click(&mut rt, "breadcrumb-gallery");
    rt.update(|_, tx| tx.scroll_to_instant("gallery-scroll", 0.0, 3450.0));
    advance_zoom(&mut rt, 60);
    let tile = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.key
                .as_deref()
                .is_some_and(|key| key.starts_with("gallery-doc-"))
                && e.rect[1] > 130.0
                && e.rect[1] + e.rect[3] < 750.0
        })
        .expect("a visible distant tile");
    let key = tile.key.unwrap();
    let face = format!("{key}/gallery-card-face");
    let original = zoom_bounds(&rt, &face);
    let offset = rt.state.gallery.scroll.get();
    press_for_zoom(&mut rt, &key);
    assert_zoom_lands_at(zoom_bounds(&rt, "reader-panel"), original);
    advance_zoom(&mut rt, 18);
    let (flying, opacity) = rt.presented("reader-panel").unwrap();
    assert!(flying[2] > original[2], "the reader should be growing");
    assert_eq!(opacity, 1.0);
    assert_eq!(rt.presented("sources-pane").unwrap().1, opacity);
    let fading = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("library-gallery") && e.exiting)
        .unwrap();
    assert!(fading.opacity > 0.0 && fading.opacity < 1.0);
    advance_zoom(&mut rt, 139);
    let landed = zoom_bounds(&rt, "reader-panel");
    press_for_zoom(&mut rt, "breadcrumb-gallery");
    assert_zoom_lands_at(rt.presented("reader-panel").unwrap().0, landed);
    advance_zoom(&mut rt, 18);
    assert!(rt.presented("gallery-scroll").unwrap().1 > 0.85);
    assert_zoom_lands_at(rt.presented("reader-panel").unwrap().0, zoom_bounds(&rt, &face));
    advance_zoom(&mut rt, 142);
    assert!(rt.presented("reader-panel").is_none());
    assert_zoom_lands_at(zoom_bounds(&rt, &face), original);
    assert_eq!(rt.state.gallery.scroll.get(), offset);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(&key) && e.focused)
    );
}

#[test]
fn actual_collection_round_trip_keeps_the_document_and_folder_origins_independent() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    state.library.documents[0].thumbnail_url = Some("https://example.com/gallery-cover.png".into());
    state.switch_workspace(None, &mut rune::Tx::default());
    state.set_library_view(LibraryView::Gallery, &mut rune::Tx::default());
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.on_key = Some(crate::on_key);
    advance_zoom(&mut rt, 60);
    let folder = "gallery-collection-ideas/gallery-folder-artwork";
    let original = zoom_bounds(&rt, folder);
    let (x, y) = rt.find("gallery-collection-ideas").unwrap();
    rt.pointer_move(x, y);
    advance_zoom(&mut rt, 60);
    press_for_zoom(&mut rt, "gallery-collection-ideas");
    let collection = format!("gallery-scope-false-{}", rt.state.library.scope());
    assert_zoom_lands_at(rt.presented(&collection).unwrap().0, original);
    let first_member = zoom_bounds(&rt, "gallery-doc-one/gallery-card-face");
    advance_zoom(&mut rt, 12);
    let (flying, opacity) = rt.presented(&collection).unwrap();
    let destination = rt.elements().into_iter()
        .find(|e| e.key.as_deref() == Some(&collection))
        .unwrap().target;
    assert!(flying[2] < destination[2], "the collection is still expanding");
    assert!(flying[2] > original[2] && flying[3] > original[3]);
    assert_eq!(opacity, 1.0);
    assert!(zoom_bounds(&rt, "gallery-doc-one/gallery-card-face")[2] > first_member[2]);
    advance_zoom(&mut rt, 160);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    rt.pointer_move(12.0, 10.0);
    advance_zoom(&mut rt, 100);
    let card = "gallery-doc-one/gallery-card-face";
    let member = zoom_bounds(&rt, card);
    press_for_zoom(&mut rt, "gallery-doc-one");
    assert_zoom_lands_at(zoom_bounds(&rt, "reader-panel"), member);
    advance_zoom(&mut rt, 160);
    let document_reader = zoom_bounds(&rt, "reader-panel");
    press_for_zoom(&mut rt, "back-to-gallery");
    assert_zoom_lands_at(rt.presented("reader-panel").unwrap().0, document_reader);
    advance_zoom(&mut rt, 160);
    assert_zoom_lands_at(zoom_bounds(&rt, card), member);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    let landing = rt.presented(&collection).unwrap().0;
    press_for_zoom(&mut rt, "breadcrumb-gallery");
    assert_zoom_lands_at(rt.presented(&collection).unwrap().0, landing);
    assert_eq!(rt.presented(&collection).unwrap().1, 1.0);
    assert!(rt.elements().into_iter().any(|e| {
        e.key.as_deref() == Some("gallery-doc-one")
            && e.exiting
            && e.inert
    }));
    advance_zoom(&mut rt, 6);
    let contracting = rt.presented(&collection).unwrap().0;
    assert!(contracting[2] < landing[2] && contracting[2] > original[2]);
    assert_zoom_lands_at(contracting, zoom_bounds(&rt, folder));
    let folder_opacities = |rt: &Runtime<State>| {
        let elements = rt.elements();
        ["gallery-folder-artwork", "gallery-collection-pocket", "collection-paper-one"].map(|key| {
            elements.iter().find(|e| {
                e.key.as_deref() == Some(key)
                    && e.path.split('/').any(|part| part == "gallery-collection-ideas")
            }).unwrap().opacity
        })
    };
    assert_eq!(folder_opacities(&rt), [0.0; 3]);
    let mut saw_handoff = false;
    let mut last_opacity = 1.0;
    for _ in 0..120 {
        advance_zoom(&mut rt, 1);
        let Some((bounds, opacity)) = rt.presented(&collection) else { break };
        assert!(opacity <= last_opacity);
        if opacity < 1.0 {
            let [artwork, pocket, preview] = folder_opacities(&rt);
            saw_handoff |= artwork > 0.0 && artwork < 1.0;
            assert_eq!(pocket, artwork);
            assert_eq!(preview, artwork);
            assert!(opacity * artwork < 0.1, "old cards must clear before the pocket becomes prominent");
            assert_zoom_lands_at(bounds, zoom_bounds(&rt, folder));
        }
        last_opacity = opacity;
    }
    assert!(saw_handoff, "the folder takes over before the shrinking pane unmounts");
    assert!(rt.presented(&collection).is_none());
    assert_zoom_lands_at(zoom_bounds(&rt, folder), original);
    assert!(rt.state.library.collection.is_none());
    assert!(rt.state.library.workspace.is_none());
}

#[test]
fn gallery_breadcrumb_goes_home_in_the_current_workspace_and_back_restores_the_origin() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    let mut tx = rune::Tx::default();
    state.switch_workspace(None, &mut tx);
    state.set_library_view(LibraryView::Gallery, &mut tx);
    let mut rt = Runtime::new(state, view, (780.0, 560.0), Env::new(false, 1.0));
    rt.on_key = Some(crate::on_key);
    advance_zoom(&mut rt, 60);

    let search = rt.presented("gallery-search").unwrap().0;
    let header = rt.presented("gallery-navigation-header").unwrap().0;
    assert!((search[0] + search[2] / 2.0 - header[0] - header[2] / 2.0).abs() < 0.5);
    click(&mut rt, "gallery-collection-ideas");
    assert_eq!(rt.presented("gallery-search").unwrap().0, search);
    click(&mut rt, "gallery-doc-one");
    assert_eq!(rt.presented("gallery-search").unwrap().0, search);
    assert!(rt.find("search-nav").is_none());
    let breadcrumbs = rt.elements();
    let title = breadcrumbs
        .iter()
        .find(|element| element.key.as_deref() == Some("breadcrumb-document"))
        .unwrap();
    assert_eq!(
        title.text.as_deref(),
        Some("A place for the things worth keeping")
    );
    assert!(title.rect[2] >= 20.0);
    assert!(title.rect[0] + title.rect[2] <= search[0]);
    assert!(title.rect[1] >= search[1] && title.rect[1] + title.rect[3] <= search[1] + search[3]);
    click(&mut rt, "gallery-search");
    assert!(rt.state.quick.open);
    rt.update(|s, _| s.close_quick_search());
    rt.frame(0.0);

    click(&mut rt, "breadcrumb-collection");
    assert!(rt.state.is_gallery());
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    key(&mut rt, Key::Escape);
    assert!(rt.state.library.workspace.is_none());
    click(&mut rt, "gallery-collection-ideas");
    click(&mut rt, "gallery-doc-one");
    click(&mut rt, "breadcrumb-gallery");
    assert!(rt.state.is_gallery());
    assert!(rt.state.library.collection.is_none());
    assert_eq!(rt.state.library.workspace.as_deref(), Some("personal"));
    assert!(rt.find("gallery-collection-ideas").is_some());
}

#[test]
fn gallery_breadcrumbs_stay_fixed_during_an_image_zoom() {
    for width in [780.0, 1120.0] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.shell.navigation_collapsed = Some(false);
        state.library.documents.push(crate::Document {
            id: "receipt".into(),
            title: "Gas Station Receipt".into(),
            kind: "text_document".into(),
            source_kind: Some("image".into()),
            source_key: "receipt-source".into(),
            thumbnail_url: Some("https://example.com/receipt.png".into()),
            workspace_id: state.library.workspace.clone(),
            ..Default::default()
        });
        let mut rt = Runtime::new(state, view, (width, 760.0), Env::new(true, 1.0));
        advance_zoom(&mut rt, 30);
        click(&mut rt, "breadcrumb-gallery");
        click(&mut rt, "library-filter-images");
        let scope = rt.presented("breadcrumb-collection").unwrap();
        let gallery = rt.find("breadcrumb-gallery");

        press_for_zoom(&mut rt, "gallery-doc-receipt");
        assert_eq!(rt.presented("breadcrumb-document").unwrap().1, 1.0);
        assert!(gallery.is_some());
        assert_eq!(rt.find("breadcrumb-gallery"), gallery);
        assert_eq!(rt.presented("breadcrumb-collection"), Some(scope));

        advance_zoom(&mut rt, 12);
        press_for_zoom(&mut rt, "breadcrumb-collection");
        assert!(rt.state.is_gallery());
        for _ in 0..18 {
            assert!(rt.presented("breadcrumb-document").is_none());
            assert_eq!(rt.find("breadcrumb-gallery"), gallery);
            assert_eq!(rt.presented("breadcrumb-collection"), Some(scope));
            advance_zoom(&mut rt, 1);
        }
    }
}

#[test]
fn gallery_filter_folder_reverses_in_flight_and_respects_reduced_motion() {
    let mut rt = runtime(false);
    click(&mut rt, "breadcrumb-gallery");
    advance_zoom(&mut rt, 60);
    let filter = "gallery-collection-recordings";
    let folder = "gallery-collection-recordings/gallery-folder-artwork";
    let original = zoom_bounds(&rt, folder);
    press_for_zoom(&mut rt, filter);
    let collection = format!("gallery-scope-false-{}", rt.state.library.scope());
    assert_zoom_lands_at(rt.presented(&collection).unwrap().0, original);
    advance_zoom(&mut rt, 12);
    let flying = rt.presented(&collection).unwrap().0;
    press_for_zoom(&mut rt, "breadcrumb-gallery");
    assert_zoom_lands_at(rt.presented(&collection).unwrap().0, flying);
    advance_zoom(&mut rt, 160);
    assert_zoom_lands_at(zoom_bounds(&rt, folder), original);

    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    press_for_zoom(&mut rt, filter);
    let scope = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&collection)).unwrap();
    assert_zoom_lands_at(scope.rect, scope.target);
    assert!(rt.state.library.filter.is_some());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert!(rt.state.library.filter.is_none());
    assert_zoom_lands_at(zoom_bounds(&rt, folder), original);
}

#[test]
fn imported_image_appears_in_its_folder_gallery_and_reader_after_original_metadata_arrives() {
    use crate::image_store::{Consumer, Key as ImageKey, Store};

    let mut rt = runtime(false);
    let id = "saved-photo";
    let version = "a".repeat(64);
    let preview = ImageKey::original(crate::assets::imported_image_key(id, &version));
    rt.update(|state, _| {
        state.library.documents.push(crate::Document {
            id: id.into(),
            title: "Saved photo".into(),
            kind: "text_document".into(),
            source_kind: Some("image".into()),
            source_key: "saved-photo-source".into(),
            ..Default::default()
        });
        state.reader.sources.insert(
            id.into(),
            ("saved-photo-source".into(), "Searchable text from the image.".into()),
        );
        state.images = Some(Store::for_tests());
    });
    click(&mut rt, "breadcrumb-gallery");
    assert!(rt.find("gallery-collection-images").is_some());
    assert!(!rt.state.images.as_ref().unwrap().requested_keys(Consumer::Gallery).contains(&preview));
    rt.update(|state, _| {
        state.original_snapshots(vec![crate::originals::Snapshot {
            file: crate::client::OriginalFile {
                document_id: id.into(),
                id: "photo-original".into(),
                version,
                file_name: "Photo.png".into(),
                mime_type: "image/png".into(),
                size: None,
                sha256: None,
            },
            revision: String::new(),
            sequence: 1,
            pinned: false,
            local_path: None,
            preview_path: None,
        }]);
        let store = state.images.as_ref().unwrap();
        assert!(store.requested_keys(Consumer::Gallery).contains(&preview));
        let decoder = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let pixels = decoder.rgba(4, 8, [210, 65, 80, 255].repeat(32));
        pixels.wait().unwrap();
        store.insert_ready(preview.clone(), pixels);
    });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|element| {
        !element.exiting && element.key.as_deref() == Some("gallery-cover-image")
            && element.path.contains("gallery-collection-images/")
    }));
    click(&mut rt, "gallery-collection-images");
    assert!(rt.elements().iter().any(|element| {
        !element.exiting && element.key.as_deref() == Some("gallery-cover-image")
            && element.path.contains("gallery-doc-saved-photo/")
    }));
    click(&mut rt, "gallery-doc-saved-photo");
    assert!(rt.find("source-cover").is_some());
    assert!(rt.find("source-markdown").is_some());
    assert!(rt.find("overview-card").is_none());
    assert!(rt.find("document-content-controls").is_none());
    assert!(rt.state.images.as_ref().unwrap().requested_keys(Consumer::Reader).contains(&preview));
    advance_zoom(&mut rt, 160);
    let cover = rt.elements().into_iter().find(|element| {
        !element.exiting && element.key.as_deref() == Some("source-cover-slot")
    }).unwrap();
    assert_eq!(cover.fill, rune::Color::TRANSPARENT);
}

#[test]
fn actual_gallery_back_can_interrupt_the_zoom_and_reduce_motion_skips_it() {
    let mut rt = runtime(false);
    let url = "https://example.com/gallery-cover.png";
    rt.update(|s, _| {
        s.library.documents[0].thumbnail_url = Some(url.into());
        let store = crate::image_store::Store::for_tests();
        let style = crate::thumbnails::Style::default();
        let decoder = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let pixels = decoder.rgba(4, 4, [220, 60, 90, 255].repeat(16));
        pixels.wait().unwrap();
        store.insert_ready(crate::image_store::Key::thumbnail(url, style), pixels);
        s.images = Some(store);
    });
    click(&mut rt, "breadcrumb-gallery");
    advance_zoom(&mut rt, 160);
    let card = "gallery-doc-one";
    let face = "gallery-doc-one/gallery-card-face";
    let original = zoom_bounds(&rt, face);
    press_for_zoom(&mut rt, card);
    assert_zoom_lands_at(zoom_bounds(&rt, "reader-panel"), original);
    let initial_image = zoom_bounds(&rt, "source-cover");
    advance_zoom(&mut rt, 14);
    let midflight = zoom_bounds(&rt, "reader-panel");
    assert!(midflight[2] > original[2]);
    assert!(zoom_bounds(&rt, "source-cover")[2] > initial_image[2]);
    for key in ["source-cover", "source-title", "sources-pane"] {
        assert_eq!(rt.presented(key).unwrap().1, 1.0, "{key}");
    }
    press_for_zoom(&mut rt, "back-to-gallery");
    assert_zoom_lands_at(rt.presented("reader-panel").unwrap().0, midflight);
    advance_zoom(&mut rt, 6);
    assert_eq!(rt.presented("source-cover").unwrap().1, 1.0);
    assert!(rt.presented("source-cover").unwrap().0[2] < zoom_bounds(&rt, face)[2]);
    advance_zoom(&mut rt, 160);
    assert_zoom_lands_at(zoom_bounds(&rt, face), original);

    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    press_for_zoom(&mut rt, card);
    let reader = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("reader-panel"))
        .unwrap();
    assert_zoom_lands_at(reader.rect, reader.target);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(0.0);
    assert_zoom_lands_at(zoom_bounds(&rt, face), original);
}

#[test]
fn text_card_opens_the_live_reader_and_returns_it_to_the_same_tile() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    state.set_library_view(LibraryView::Gallery, &mut rune::Tx::default());
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    advance_zoom(&mut rt, 60);
    click(&mut rt, "gallery-collection-ideas");
    rt.pointer_move(12.0, 10.0);
    advance_zoom(&mut rt, 60);
    let tile = "gallery-doc-one/gallery-card-face";
    let original = zoom_bounds(&rt, tile);
    let pane = |rt: &Runtime<State>| rt.presented("reader-panel").unwrap().0;
    let assert_reader_visible = |rt: &Runtime<State>, phase| {
        for key in ["reader-panel", "source-title", "source-markdown", "sources-pane"] {
            assert_eq!(rt.presented(key).unwrap().1, 1.0, "{key} while {phase}");
        }
    };

    press_for_zoom(&mut rt, "gallery-doc-one");
    assert_zoom_lands_at(pane(&rt), original);
    assert_reader_visible(&rt, "opening");
    assert!(rt
        .elements()
        .into_iter()
        .all(|e| !e.path.contains("gallery-doc-one/") || e.key.as_deref() != Some("gallery-card-title")));
    let initial_heading = zoom_bounds(&rt, "source-title");
    let initial_list = zoom_bounds(&rt, "sources-pane");
    for _ in 0..12 {
        advance_zoom(&mut rt, 1);
        assert_reader_visible(&rt, "expanding");
        let list = zoom_bounds(&rt, "sources-pane");
        assert!((list[0] - pane(&rt)[0]).abs() < 1.0);
        assert!((list[1] - pane(&rt)[1]).abs() < 1.0);
        assert!((list[2] / pane(&rt)[2] - initial_list[2] / original[2]).abs() < 0.01);
    }
    let moving = pane(&rt);
    assert!(moving[2] > original[2]);
    assert!(zoom_bounds(&rt, "source-title")[2] > initial_heading[2]);
    press_for_zoom(&mut rt, "breadcrumb-collection");
    assert_zoom_lands_at(pane(&rt), moving);
    assert!(rt.find("source-title").is_none(), "the leaving pane cannot receive input");
    for _ in 0..12 {
        advance_zoom(&mut rt, 1);
        assert_reader_visible(&rt, "contracting");
        assert_zoom_lands_at(pane(&rt), zoom_bounds(&rt, tile));
        let card = rt.elements().into_iter().find(|e| {
            e.key.as_deref() == Some("gallery-card-face")
                && e.path.split('/').any(|part| part == "gallery-doc-one")
        }).unwrap();
        assert_eq!(card.opacity, 0.0, "the tile appears after the reader lands");
    }
    rt.pointer_move(12.0, 10.0);
    advance_zoom(&mut rt, 120);
    assert!(rt.presented("reader-panel").is_none());
    assert_zoom_lands_at(zoom_bounds(&rt, tile), original);

    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    press_for_zoom(&mut rt, "gallery-doc-one");
    let reader = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("reader-panel")).unwrap();
    assert_zoom_lands_at(reader.rect, reader.target);
    advance_zoom(&mut rt, 60);
    assert_reader_visible(&rt, "open with Reduce Motion");
    press_for_zoom(&mut rt, "breadcrumb-collection");
    assert!(rt.presented("reader-panel").is_none());
    assert_zoom_lands_at(zoom_bounds(&rt, tile), original);
}

#[test]
fn reader_surface_keeps_its_frame_through_resize_and_reversal() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    state.set_library_view(LibraryView::Gallery, &mut rune::Tx::default());
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    advance_zoom(&mut rt, 60);
    click(&mut rt, "gallery-collection-ideas");
    advance_zoom(&mut rt, 60);

    press_for_zoom(&mut rt, "gallery-doc-one");
    let progress = rt.state.gallery.document_zoom.as_ref().unwrap().progress.clone();
    let reader = |rt: &Runtime<State>| rt.presented("reader-panel").unwrap().0;
    assert_eq!(progress.get(), 0.0);
    advance_zoom(&mut rt, 14);
    let before_resize = progress.get();
    let frame = reader(&rt);
    assert!(before_resize > 0.25 && before_resize < 0.9);
    rt.set_viewport((880.0, 720.0), 1.0);
    rt.frame(0.0);
    assert!((progress.get() - before_resize).abs() < 0.01);
    assert_zoom_lands_at(reader(&rt), frame);

    advance_zoom(&mut rt, 4);
    let reversing_from = progress.get();
    let frame = reader(&rt);
    press_for_zoom(&mut rt, "breadcrumb-collection");
    assert!((progress.get() - reversing_from).abs() < 0.01);
    assert_zoom_lands_at(reader(&rt), frame);
    advance_zoom(&mut rt, 8);
    assert!(progress.get() < reversing_from);
    assert!(reader(&rt)[2] < frame[2]);

    let reopening_from = progress.get();
    let frame = reader(&rt);
    rt.update(|s, tx| s.open_gallery_document("one".into(), tx));
    rt.frame(0.0);
    assert!((progress.get() - reopening_from).abs() < 0.01);
    assert_zoom_lands_at(reader(&rt), frame);
    assert!(rt.find("source-title").is_some());
    advance_zoom(&mut rt, 120);
    assert_eq!(progress.get(), 1.0);
    assert_eq!(rt.presented("sources-pane").unwrap().1, 1.0);

    press_for_zoom(&mut rt, "breadcrumb-collection");
    advance_zoom(&mut rt, 120);
    assert_eq!(progress.get(), 0.0);
    assert!(rt.presented("sources-pane").is_none());
}

#[test]
fn gallery_zoom_preserves_the_passage_when_the_hero_is_offscreen() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.documents[0].thumbnail_url = Some("https://example.com/gallery-cover.png".into());
    state.insert_source("one".into(), "preview".into(), "A long paragraph.\n\n".repeat(150));
    state.update_source();
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    advance_zoom(&mut rt, 60);
    let tile = "gallery-doc-one/gallery-card-face";
    let original = zoom_bounds(&rt, tile);
    click(&mut rt, "gallery-doc-one");
    advance_zoom(&mut rt, 100);

    rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, 880.0));
    rt.frame(0.0);
    let offset = rt.state.reader.scroll.get();
    assert_eq!(offset[1], 880.0);
    let reader = zoom_bounds(&rt, "reader-panel");
    let hero = zoom_bounds(&rt, "source-cover-slot");
    assert!(hero[1] + hero[3] < reader[1]);

    press_for_zoom(&mut rt, "breadcrumb-gallery");
    assert_zoom_lands_at(rt.presented("reader-panel").unwrap().0, reader);
    advance_zoom(&mut rt, 100);
    assert_zoom_lands_at(zoom_bounds(&rt, tile), original);
    press_for_zoom(&mut rt, "gallery-doc-one");
    assert_zoom_lands_at(zoom_bounds(&rt, "reader-panel"), original);
    assert_eq!(rt.state.reader.scroll.get(), offset);
}

fn cards(runtime: &Runtime<State>) -> Vec<String> {
    runtime
        .elements()
        .iter()
        .filter_map(|element| {
            element
                .key
                .as_ref()
                .filter(|key| key.starts_with("gallery-doc-"))
                .cloned()
        })
        .collect()
}

#[test]
fn gallery_destination_mounts_only_a_window_of_a_large_library() {
    let mut runtime = runtime(true);
    click(&mut runtime, "breadcrumb-gallery");
    assert!(runtime.state.is_gallery());
    assert_eq!(runtime.state.shell.library_view, LibraryView::Gallery);
    assert!(runtime.find("source-reader").is_none());
    assert!(runtime.find("library-sidebar").is_none());
    assert!(!cards(&runtime).is_empty());
    assert!(
        cards(&runtime).len() < 60,
        "197 cards must not all be built: {}",
        cards(&runtime).len()
    );
    let columns = crate::gallery::columns(runtime.state.gallery.width);
    assert!(
        runtime.state.gallery.visible.len() <= 5 * columns,
        "artwork work stays within five rows at this viewport size"
    );
    runtime.update(|state, tx| state.open_gallery_document("performance-000".into(), tx));
    runtime.frame(0.0);
    assert!(!runtime.state.is_gallery());
    assert!(runtime.find("source-reader").is_some());
    assert!(runtime.find("library-sidebar").is_some());
}

#[test]
fn opening_a_card_and_returning_preserves_gallery_position() {
    let mut runtime = runtime(true);
    click(&mut runtime, "breadcrumb-gallery");
    runtime.update(|_, tx| tx.scroll_to_instant("gallery-scroll", 0.0, 900.0));
    runtime.frame(0.0);
    runtime.frame(0.2);
    let before = runtime.state.gallery.scroll.get();
    assert!(before[1] > 0.0);
    // Pick a card actually inside the scroll viewport, rather than an overscan row.
    let card = runtime
        .elements()
        .into_iter()
        .find(|element| {
            element
                .key
                .as_ref()
                .is_some_and(|key| key.starts_with("gallery-doc-"))
                && element.rect[1] >= 160.0
                && element.rect[1] + element.rect[3] <= 750.0
        })
        .expect("a fully visible card");
    let target = card.key.unwrap();
    let id = target.strip_prefix("gallery-doc-").unwrap().to_owned();
    click(&mut runtime, &target);
    assert!(runtime.state.gallery.reading);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some(id.as_str()));
    assert!(runtime.find("source-reader").is_some());
    assert!(runtime.find("library-gallery").is_none());
    click(&mut runtime, "back-to-gallery");
    assert!(runtime.state.is_gallery());
    assert_eq!(runtime.state.gallery.scroll.get(), before);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(target.as_str()) && element.focused)
    );
}

#[test]
fn gallery_search_and_workspace_changes_filter_cards_without_opening_them() {
    let mut runtime = runtime(false);
    click(&mut runtime, "breadcrumb-gallery");
    runtime.update(|s, tx| s.switch_workspace(Some("research".into()), tx));
    runtime.frame(0.0);
    runtime.frame(0.2);
    assert!(runtime.state.is_gallery());
    assert_eq!(cards(&runtime), vec!["gallery-doc-two", "gallery-doc-four"]);
    runtime.update(|s, _| s.search.edit.text = "not a real title".into());
    runtime.frame(0.0);
    assert!(cards(&runtime).is_empty());
    assert!(runtime.find("gallery-empty").is_some());
    click(&mut runtime, "gallery-empty-action");
    assert!(runtime.state.search.edit.text.is_empty());
    assert_eq!(cards(&runtime), vec!["gallery-doc-two", "gallery-doc-four"]);
    assert!(runtime.state.is_gallery());
}

#[test]
fn gallery_search_refreshes_artwork_when_only_later_columns_change() {
    let mut runtime = runtime(false);
    click(&mut runtime, "breadcrumb-gallery");
    runtime.update(|s, _| {
        s.library.documents[0].title = "Alpha Beta shared".into();
        s.library.documents[1].title = "Alpha only".into();
        s.library.documents[2].title = "Beta only".into();
        s.search.edit.text = "Alpha".into();
    });
    runtime.frame(0.0);
    runtime.frame(0.2);
    assert_eq!(runtime.state.gallery.visible, vec!["one", "two"]);
    runtime.update(|s, _| s.search.edit.text = "Beta".into());
    runtime.frame(0.0);
    runtime.frame(0.2);
    assert_eq!(
        cards(&runtime),
        vec!["gallery-doc-one", "gallery-doc-three"]
    );
    assert_eq!(runtime.state.gallery.visible, vec!["one", "three"]);
}

#[test]
fn narrow_gallery_cards_fit_the_available_width_from_first_paint() {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    state.set_library_view(LibraryView::Gallery, &mut rune::Tx::default());
    let mut runtime = Runtime::new(state, view, (780.0, 560.0), Env::new(true, 1.0));
    runtime.poll = Some(crate::poll);
    for _ in 0..4 {
        runtime.frame(0.1);
        let gallery = runtime.presented("library-gallery").unwrap().0;
        for card in runtime.elements().into_iter().filter(|e| {
            e.key
                .as_ref()
                .is_some_and(|k| k.starts_with("gallery-doc-"))
        }) {
            assert!(card.rect[0] >= gallery[0]);
            assert!(
                card.rect[0] + card.rect[2] <= gallery[0] + gallery[2] + 0.5,
                "card exceeds gallery: {:?} in {gallery:?}",
                card.rect
            );
        }
    }
    assert_eq!(crate::gallery::columns(runtime.state.gallery.width), 2);
}

#[test]
fn gallery_sidebar_toggle_preserves_card_sizes_and_reflows_only_when_a_column_fits() {
    for (window_width, adds_column) in [(1000.0, false), (1120.0, true)] {
        let mut state = State::default();
        crate::performance::scene(&mut state);
        state.shell.navigation_collapsed = Some(false);
        state.set_library_view(LibraryView::Gallery, &mut rune::Tx::default());
        let mut rt = Runtime::new(state, view, (window_width, 900.0), Env::new(true, 1.0));
        rt.settle_all();
        rt.frame(0.0);
        let tiles = ["gallery-doc-performance-000", "gallery-collection-notes"];
        let sizes = |rt: &Runtime<State>| {
            tiles.map(|tile| {
                let [_, _, width, height] = rt.presented(tile).unwrap().0;
                [width, height]
            })
        };
        let expanded_sizes = sizes(&rt);
        let fourth = "gallery-doc-performance-003";
        let expanded_row = zoom_bounds(&rt, fourth)[1];
        for collapsed in [true, false] {
            press_for_zoom(&mut rt, "navigation-toggle");
            for _ in 0..36 {
                assert_eq!(sizes(&rt), expanded_sizes);
                rt.frame(1.0 / 120.0);
            }
            rt.settle_all();
            rt.frame(0.0);
            assert_eq!(sizes(&rt), expanded_sizes);
            assert_eq!(rt.state.navigation_collapsed(), collapsed);
            let first_row = zoom_bounds(&rt, tiles[0])[1];
            let fourth_row = zoom_bounds(&rt, fourth)[1];
            assert_eq!(first_row == fourth_row, collapsed && adds_column);
            if !adds_column || !collapsed {
                assert_eq!(fourth_row, expanded_row);
            }
        }
    }
}

#[test]
fn gallery_keyboard_navigation_moves_by_columns_and_enter_opens_the_focused_card() {
    let mut runtime = runtime(true);
    click(&mut runtime, "breadcrumb-gallery");
    runtime.update(|_, tx| tx.focus("gallery-doc-performance-000", true));
    runtime.frame(0.0);
    key(&mut runtime, Key::Down);
    let target = format!(
        "gallery-doc-performance-{:03}",
        crate::gallery::columns(runtime.state.gallery.width)
    );
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(target.as_str()) && element.focused)
    );
    assert!(
        runtime.state.is_gallery(),
        "focus navigation does not open articles"
    );
    key(&mut runtime, Key::End);
    assert!(runtime.state.gallery.scroll.get()[1] > 2000.0);
    assert!(
        runtime
            .elements()
            .iter()
            .any(
                |element| element.key.as_deref() == Some("gallery-doc-performance-196")
                    && element.focused
            )
    );
    key(&mut runtime, Key::Home);
    assert!(
        runtime
            .elements()
            .iter()
            .any(
                |element| element.key.as_deref() == Some("gallery-doc-performance-000")
                    && element.focused
            )
    );
    key(&mut runtime, Key::Down);
    key(&mut runtime, Key::Enter);
    assert!(runtime.state.gallery.reading);
    assert_eq!(
        runtime.state.reader.selected.as_deref(),
        target.strip_prefix("gallery-doc-")
    );
    key(&mut runtime, Key::Escape);
    assert!(runtime.state.is_gallery());
}

#[test]
fn card_hover_eases_and_lifts_without_moving_its_hitbox_or_neighbors() {
    for reduced in [false, true] {
        let mut runtime = runtime(true);
        runtime.set_system_reduced_motion(reduced);
        click(&mut runtime, "breadcrumb-gallery");
        let target = "gallery-doc-performance-000";
        let outer = runtime
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(target))
            .unwrap();
        let path = outer.path.clone();
        let presentation = |runtime: &Runtime<State>| {
            runtime
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.starts_with(&path)
                        && e.key.as_deref() == Some("gallery-card-presentation")
                })
                .unwrap()
                .rect
        };
        let glow = |runtime: &Runtime<State>| {
            runtime
                .elements()
                .into_iter()
                .find(|e| e.path.starts_with(&path) && e.key.as_deref() == Some("card-glow"))
                .unwrap()
                .opacity
        };
        let before = presentation(&runtime);
        let boxes: Vec<_> = runtime
            .elements()
            .into_iter()
            .filter(|e| {
                e.key
                    .as_ref()
                    .is_some_and(|k| k.starts_with("gallery-doc-"))
            })
            .map(|e| (e.path, e.rect))
            .collect();
        let (x, y) = runtime.find(target).unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.06);
        let during = presentation(&runtime);
        eprintln!(
            "hover reduced={reduced}: before={before:?} during={during:?} glow={}",
            glow(&runtime)
        );
        if !reduced {
            assert!(
                during[1] < before[1] && during[1] > before[1] - 2.0,
                "lift must have an intermediate frame"
            );
            assert!(
                glow(&runtime) > 0.0 && glow(&runtime) < 1.0,
                "glow must ease in"
            );
        }
        runtime.frame(0.7);
        assert!((presentation(&runtime)[1] - (before[1] - 2.0)).abs() < 0.05);
        assert_eq!(
            boxes,
            runtime
                .elements()
                .into_iter()
                .filter(|e| e
                    .key
                    .as_ref()
                    .is_some_and(|k| k.starts_with("gallery-doc-")))
                .map(|e| (e.path, e.rect))
                .collect::<Vec<_>>(),
            "hover cannot move hitboxes or neighboring cards"
        );
        runtime.pointer_move(20.0, 400.0);
        runtime.frame(0.0);
        runtime.frame(0.06);
        if !reduced {
            assert!(
                glow(&runtime) > 0.0 && glow(&runtime) < 1.0,
                "glow must ease out"
            );
        }
        runtime.frame(0.7);
        assert!((presentation(&runtime)[1] - before[1]).abs() < 0.05);
        assert!(glow(&runtime) < 0.001);
        assert!(
            !runtime.frame(0.1),
            "settled card motion should let the window sleep"
        );
    }
}

#[test]
fn sidebar_footer_spans_navigation_and_settings_receives_clicks() {
    for dark in [false, true] {
        let mut runtime = runtime(false);
        runtime.update(|s, _| {
            s.set_appearance(if dark {
                crate::theme::Appearance::Dark
            } else {
                crate::theme::Appearance::Light
            });
        });
        runtime.frame(0.0);
        runtime.frame(0.3);
        let elements = runtime.elements();
        let rail = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("navigation-rail"))
            .unwrap()
            .rect;
        let footer = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("sidebar-footer-dither"))
            .unwrap();
        assert_eq!(footer.rect[0], rail[0]);
        assert_eq!(footer.rect[2], rail[2]);
        assert!(footer.rect[1] >= rail[1]);
        assert_eq!(footer.rect[1] + footer.rect[3], rail[1] + rail[3]);
        let settings = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("settings-toggle"))
            .unwrap()
            .rect;
        let workspace = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("workspace-trigger"))
            .unwrap()
            .rect;
        let trash = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("trash-nav"))
            .unwrap()
            .rect;
        let collections = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("collections-sidebar"))
            .unwrap()
            .rect;
        let trash_gap = trash[1] - (collections[1] + collections[3]);
        let footer_gap = workspace[1] - (settings[1] + settings[3]);
        assert!((trash_gap - footer_gap).abs() <= 0.5);
        assert!(trash[1] + trash[3] <= footer.rect[1]);
        assert!(settings[1] > trash[1] + trash[3]);
        assert_eq!(
            settings[0] + settings[2] / 2.0,
            workspace[0] + workspace[2] / 2.0
        );
        assert!(
            workspace[1] >= footer.rect[1],
            "the texture should sit behind the footer controls"
        );
        assert!(!footer.focused);
        let footer_opacity = |runtime: &Runtime<State>| {
            runtime
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("sidebar-footer-dither"))
                .unwrap()
                .opacity
        };
        let rest = footer.opacity;
        let (x, y) = runtime.find("workspace-trigger").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.8);
        assert!(footer_opacity(&runtime) > rest);
        let (x, y) = runtime.find("trash-nav").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.8);
        assert!((footer_opacity(&runtime) - rest).abs() < 0.001);
        click(&mut runtime, "settings-toggle");
        assert_eq!(runtime.state.page, crate::state::Page::Settings);
        assert!(runtime.find("appearance-controls").is_some());
        runtime.pointer_move(20.0, 400.0);
        runtime.frame(0.8);
        assert!(
            !runtime.frame(0.1),
            "static sidebar texture must not keep animating"
        );
    }
}

#[test]
fn list_hover_eases_without_moving_rows_and_keeps_pointer_and_keyboard_selection() {
    for reduced in [false, true] {
        let mut runtime = runtime(false);
        runtime.set_system_reduced_motion(reduced);
        let hover = |runtime: &Runtime<State>| {
            runtime
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("doc-two"))
                .unwrap()
                .hover
        };
        let geometry = |runtime: &Runtime<State>| {
            runtime
                .elements()
                .into_iter()
                .filter(|e| e.path.contains("library-sidebar"))
                .map(|e| (e.path, e.rect, e.scrolled, e.revealing))
                .collect::<Vec<_>>()
        };
        let before = geometry(&runtime);
        let (x, y) = runtime.find("doc-two").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.0);
        runtime.frame(0.04);
        // Rune keeps opacity feedback under Reduce Motion; neither mode
        // changes geometry, scales rows, or animates a shader.
        assert!(hover(&runtime) > 0.0 && hover(&runtime) < 1.0);
        runtime.frame(0.6);
        assert_eq!(
            geometry(&runtime),
            before,
            "hover cannot reflow or remount the source list"
        );
        click(&mut runtime, "doc-two");
        assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
        runtime.update(|_, tx| tx.focus("doc-two", true));
        runtime.frame(0.0);
        key(&mut runtime, Key::Down);
        assert_eq!(runtime.state.reader.selected.as_deref(), Some("three"));
        runtime.pointer_move(20.0, 400.0);
        runtime.update(|_, tx| tx.focus("sources-toggle", false));
        runtime.frame(0.8);
        assert!(hover(&runtime) < 0.001);
        assert!(
            !runtime.frame(0.1),
            "settled list feedback must let the window sleep"
        );
    }
}

#[test]
fn gallery_item_uses_the_same_sources_shell_and_sidebar_toggle_stays_in_the_rail() {
    let mut rt = runtime(false);
    rt.set_titlebar_inset(68.0);
    rt.settle_all();
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    let position = |rt: &Runtime<State>| rt.find("navigation-toggle").unwrap();
    let list_position = position(&rt);
    let breadcrumb = rt.find("breadcrumb-gallery").unwrap();
    assert!(list_position.0 < 68.0 && list_position.0 < breadcrumb.0);
    assert!(list_position.1 > 44.0);
    click(&mut rt, "gallery-doc-one");
    assert!(rt.state.gallery.reading);
    assert!(
        rt.find("library-sidebar").is_some(),
        "opening a gallery item retains the sources shell"
    );
    assert_eq!(position(&rt), list_position);
    click(&mut rt, "sources-toggle");
    assert!(rt.find("library-sidebar").is_none());
    assert!(rt.state.gallery.reading);
    click(&mut rt, "sources-toggle");
    assert!(rt.find("library-sidebar").is_some());
    assert_eq!(position(&rt), list_position);
}

#[test]
fn collection_header_opens_sources_and_all_sources_goes_to_the_gallery() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    state.shell.navigation_collapsed = Some(true);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    click(&mut rt, "gallery-collection-ideas");
    click(&mut rt, "gallery-show-sources");
    assert!(rt.find("library-sidebar").is_some());
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    click(&mut rt, "back-to-gallery");
    click(&mut rt, "gallery-doc-one");
    let selected = rt.state.reader.selected.clone();
    click(&mut rt, "sources-toggle");
    assert!(rt.find("library-sidebar").is_none());
    assert_eq!(rt.state.reader.selected, selected);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert!(!rt.state.shell.settings().sources_visible);
    click(&mut rt, "sources-toggle");
    assert!(rt.elements().iter().any(|element| {
        element.key.as_deref() == Some("source-list-scope")
            && element.text.as_deref() == Some("Ideas to revisit")
    }));
    assert_eq!(rt.state.reader.selected, selected);
    assert!(rt.state.navigation_collapsed());
    assert!(rt.find("collection-ideas").is_some());
    click(&mut rt, "back-to-gallery");
    assert!(rt.state.is_gallery());
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    click(&mut rt, "gallery-show-sources");
    assert!(rt.find("library-sidebar").is_some());
    assert_eq!(rt.state.reader.selected, selected);
    click(&mut rt, "collection-all");
    assert!(rt.state.is_gallery());
    assert!(rt.state.library.collection.is_none());
    assert_eq!(rt.state.library.workspace.as_deref(), Some("personal"));
}

#[test]
fn settings_closes_to_the_same_gallery_document_and_keeps_its_back_destination() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    state.insert_source("one".into(), "preview".into(), "A long paragraph.\n\n".repeat(150));
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    click(&mut rt, "gallery-collection-ideas");
    click(&mut rt, "gallery-doc-one");
    rt.settle_all();
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, 480.0));
    rt.frame(0.0);
    let reading_offset = rt.state.reader.scroll.get();
    assert!(reading_offset[1] > 0.0);
    let controls = ["gallery-search", "gallery-add", "meeting-record", "navigation-toggle"];
    let before = controls.map(|key| rt.presented(key).unwrap().0);
    click(&mut rt, "settings-toggle");
    assert!(rt.find("settings-title").is_some());
    assert_eq!(controls.map(|key| rt.presented(key).unwrap().0), before);
    assert!(rt.find("collection-all").is_some());
    click(&mut rt, "settings-back");
    assert!(rt.state.gallery.reading);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    assert_eq!(rt.state.reader.scroll.get(), reading_offset);
    click(&mut rt, "settings-toggle");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.reader.scroll.get(), reading_offset);
    click(&mut rt, "back-to-gallery");
    assert!(rt.state.is_gallery());
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
}

#[test]
fn gallery_reader_transitions_keep_pane_and_header_geometry_in_sync() {
    for width in [780.0, 1120.0, 1728.0] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.shell.sources.set_width(420.0);
        let mut rt = Runtime::new(state, view, (width, 760.0), Env::new(false, 1.0));
        rt.poll = Some(crate::poll);
        rt.on_key = Some(crate::on_key);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let rect = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let assert_header_controls = |rt: &Runtime<State>| {
            let picker = rect(rt, "workspace-trigger");
            let rail = rect(rt, "navigation-rail");
            if rt.state.is_gallery() {
                assert!(rt.find("sources-toggle").is_none());
            } else {
                let toolbar = rt.elements().into_iter()
                    .find(|e| e.key.as_deref() == Some("reader-toolbar") && !e.exiting)
                    .unwrap();
                let toggle = rect(rt, "sources-toggle");
                assert!((toggle[0] - toolbar.rect[0] - 12.0 * toolbar.scale).abs() < 1.0);
            }
            assert!(picker[0] >= rail[0] && picker[0] + picker[2] <= rail[0] + rail[2]);
            let record = rect(rt, "meeting-record");
            let header = rect(rt, "gallery-navigation-header");
            let sidebar = rect(rt, "navigation-toggle");
            let gallery = rect(rt, "breadcrumb-gallery");
            if rt.state.can_go_back() {
                let back = rect(rt, "back-to-gallery");
                assert!(back[0] >= header[0]);
                assert_eq!(back[0] + back[2], gallery[0]);
                assert_eq!(back[1], gallery[1]);
            } else {
                assert!(rt.find("back-to-gallery").is_none());
            }
            let search = rect(rt, "gallery-search");
            let add = rect(rt, "gallery-add");
            assert!(search[0] + search[2] <= add[0]);
            assert!(add[0] + add[2] <= record[0]);
            assert!(record[0] + record[2] <= header[0] + header[2]);
            assert_eq!(record[1] + record[3] / 2.0, search[1] + search[3] / 2.0);
            assert!(sidebar[0] + sidebar[2] <= gallery[0]);
            assert!(sidebar[1] >= header[1] + header[3]);
            assert!(rt.find("refresh").is_none());
        };
        let toggle_sources = |rt: &mut Runtime<State>| {
            let (x, y) = rt.find("sources-toggle").unwrap();
            rt.pointer_down(x, y);
            assert!(rt.take_titlebar_action().is_none());
            rt.pointer_up(x, y);
            rt.frame(0.0);
            assert_header_controls(rt);
            for _ in 0..24 {
                rt.frame(1.0 / 120.0);
                assert_header_controls(rt);
            }
        };
        assert_header_controls(&rt);
        click(&mut rt, "breadcrumb-gallery");
        for entry in 0..3 {
            assert_header_controls(&rt);
            assert!(rt.find("library-sidebar").is_none());
            rt.update(|_, tx| tx.scroll_into_view_in("gallery-scroll", "gallery-doc-one"));
            rt.frame(0.0);
            let (x, y) = rt.find("gallery-doc-one").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            for _ in 0..36 {
                rt.frame(1.0 / 120.0);
                let pane = rect(&rt, "sources-pane");
                let slot = rect(&rt, "sources-slot");
                let reader = rect(&rt, "source-reader");
                let reader_toolbar = rect(&rt, "reader-toolbar");
                assert!((reader[0] - slot[0] - slot[2]).abs() < 1.0);
                assert!((pane[0] - slot[0]).abs() < 1.0);
                assert!(pane[2] <= slot[2] + 1.0 && pane[3] <= slot[3] + 1.0);
                if entry == 0 {
                    assert_zoom_lands_at(pane, slot);
                    assert_eq!(rt.presented("sources-pane").unwrap().1, 1.0);
                }
                assert!((reader_toolbar[0] - reader[0]).abs() < 1.0);
                let panel = rect(&rt, "library-sidebar");
                let grip = rect(&rt, "sources-grip");
                assert_zoom_lands_at(panel, pane);
                assert!((grip[0] + grip[2] - (pane[0] + pane[2])).abs() < 1.0);
                assert!(rt.find("main-header-divider").is_none());
                assert_header_controls(&rt);
            }
            toggle_sources(&mut rt);
            assert!(!rt.state.shell.sources.is_open());
            assert!(rt.find("library-sidebar").is_none());
            rt.settle_all();
            rt.frame(0.0);
            assert_header_controls(&rt);
            click(&mut rt, "back-to-gallery");
            assert_header_controls(&rt);
            click(&mut rt, "gallery-doc-one");
            assert_header_controls(&rt);
            toggle_sources(&mut rt);
            assert!(rt.state.shell.sources.is_open());
            click(&mut rt, "back-to-gallery");
            assert_header_controls(&rt);
        }
    }
}

#[test]
fn pointer_navigation_does_not_force_keyboard_rings_and_controls_keep_keyboard_feedback() {
    let mut rt = runtime(false);
    click(&mut rt, "sources-toggle");
    assert!(!rt.elements().iter().any(|e| e.focus_visible));
    click(&mut rt, "breadcrumb-gallery");
    assert!(!rt.elements().iter().any(|e| e.focus_visible));
    click(&mut rt, "gallery-doc-one");
    assert!(!rt.elements().iter().any(|e| e.focus_visible));
    click(&mut rt, "sources-toggle");
    assert!(rt.state.shell.sources.is_open());
    rt.update(|_, tx| tx.focus("sources-toggle", true));
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("sources-toggle") && e.focused && e.focus_visible)
    );
    key(&mut rt, Key::Text(" ".into()));
    assert!(!rt.state.shell.sources.is_open());
    assert!(rt.state.gallery.reading);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("sources-toggle") && e.focused)
    );
}

#[test]
fn show_sources_reopens_a_hidden_pane_and_reveals_the_gallery_selection() {
    let mut rt = runtime(true);
    rt.update(|s, tx| {
        s.shell.sources.set_open(false);
        s.set_library_view(LibraryView::Gallery, tx);
    });
    rt.frame(0.0);
    rt.update(|s, tx| s.open_gallery_document("performance-080".into(), tx));
    advance_zoom(&mut rt, 120);
    click(&mut rt, "sources-toggle");
    assert!(rt.state.shell.sources.is_open());
    let elements = rt.elements();
    let selected = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("doc-performance-080"))
        .unwrap();
    let viewport = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("library-scroll"))
        .unwrap();
    assert!(selected.rect[1] >= viewport.rect[1]);
    assert!(
        selected.rect[1] + selected.rect[3] <= viewport.rect[1] + viewport.rect[3] + 0.5,
        "selected={:?}, viewport={:?}, offset={:?}, pending={:?}",
        selected.rect,
        viewport.rect,
        rt.state.library.scroll.get(),
        rt.state.reading.pending_list
    );
}

#[test]
fn text_cards_render_saved_markdown_keep_bounds_and_open_from_the_preview() {
    for dark in [false, true] {
        let mut rt = runtime(false);
        rt.update(|s, tx| {
            s.set_appearance(if dark { crate::theme::Appearance::Dark } else { crate::theme::Appearance::Light });
            s.insert_source("one".into(), "preview".into(), "# A useful idea\n\n## The basics\n\n- **Read** the source\n- [ ] Keep a note\n\n> Keep the context.\n\n[Read more](https://example.com)".into());
            s.set_library_view(LibraryView::Gallery, tx);
        });
        rt.frame(0.0);
        rt.frame(0.2);
        let elements = rt.elements();
        let card = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("gallery-doc-one"))
            .unwrap();
        assert_eq!(card.rect[3], crate::gallery::CARD_HEIGHT);
        let prefix = card.path.clone();
        assert!(
            !elements
                .iter()
                .any(|e| e.path.starts_with(&prefix) && e.key.as_deref() == Some("gallery-cover"))
        );
        let preview = elements
            .iter()
            .find(|e| {
                e.path.starts_with(&prefix) && e.key.as_deref() == Some("gallery-document-preview")
            })
            .unwrap();
        assert!(preview.rect[3] > 100.0 && preview.rect[1] > card.rect[1]);
        assert!(preview.rect[1] + preview.rect[3] < card.rect[1] + card.rect[3] - 20.0);
        let heading = elements
            .iter()
            .find(|e| {
                e.path.starts_with(&prefix)
                    && e.role == "heading"
                    && e.text.as_deref() == Some("The basics")
            })
            .expect("real Markdown heading");
        let (x, y) = (heading.rect[0] + 10.0, heading.rect[1] + 5.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(
            rt.state.gallery.reading,
            "preview content clicks open the card"
        );
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    }
}

#[test]
fn visible_previews_refresh_on_source_arrival_and_reject_stale_source_versions() {
    let mut rt = runtime(false);
    rt.update(|s, tx| {
        s.reader.sources.remove("one");
        s.set_library_view(LibraryView::Gallery, tx);
    });
    rt.frame(0.0);
    let card_text = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter(|e| e.path.contains("gallery-doc-one/"))
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(card_text(&rt).contains("No source text saved yet"));
    rt.update(|s, _| {
        s.insert_source(
            "one".into(),
            "preview".into(),
            "Fresh content has arrived.".into(),
        )
    });
    rt.frame(0.0);
    assert!(card_text(&rt).contains("Fresh content has arrived."));
    rt.update(|s, _| {
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .source_key = "replacement".into()
    });
    rt.frame(0.0);
    assert!(!card_text(&rt).contains("Fresh content has arrived."));
    assert!(card_text(&rt).contains("No source text saved yet"));
}

fn group_drag(rt: &mut Runtime<State>, source: &str, destination: &str) -> (f32, f32) {
    let (sx, sy) = rt.find(source).unwrap();
    let (x, y) = rt.find(destination).unwrap();
    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.pointer_move(x, y);
    advance_zoom(rt, 6);
    assert!(rt.find("gallery-grouping-target").is_some());
    (x, y)
}

#[test]
fn production_gallery_drag_creates_an_assignment_rule_and_compacts_the_root() {
    let mut rt = runtime(false);
    rt.update(|s, tx| {
        s.set_library_view(LibraryView::Gallery, tx);
        s.switch_workspace(Some("personal".into()), tx);
    });
    advance_zoom(&mut rt, 36);
    let (x, y) = group_drag(&mut rt, "gallery-doc-one", "gallery-doc-three");
    rt.pointer_up(x, y);
    advance_zoom(&mut rt, 48);
    let collection = rt.state.library.collections.iter().find(|c| c.name == "New Collection").unwrap();
    assert_eq!(collection.query.assigned_only, Some(true));
    assert_eq!(collection.query.assigned_document_ids.as_deref().unwrap(), ["three", "one"]);
    assert!(rt.find("gallery-doc-one").is_none());
    assert!(rt.find("gallery-doc-three").is_none());
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("No unassigned sources.")));
    let key = format!("gallery-collection-{}", collection.id);
    click(&mut rt, &key);
    advance_zoom(&mut rt, 48);
    assert!(rt.find("gallery-doc-one").is_some());
    assert!(rt.find("gallery-doc-three").is_some());
    assert_eq!(rt.state.library.documents.len(), 4);
}

#[test]
fn production_gallery_cancel_returns_the_preview_without_saving() {
    let mut rt = runtime(false);
    rt.update(|s, tx| {
        s.set_library_view(LibraryView::Gallery, tx);
        s.switch_workspace(Some("personal".into()), tx);
    });
    advance_zoom(&mut rt, 36);
    let (x, y) = group_drag(&mut rt, "gallery-doc-one", "gallery-doc-three");
    let lifted = zoom_bounds(&rt, "gallery-drag-preview-one");
    let home = zoom_bounds(&rt, "gallery-doc-one");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 120.0);
    rt.pointer_up(x, y);
    advance_zoom(&mut rt, 13);
    let middle = zoom_bounds(&rt, "gallery-drag-preview-one");
    let distance = |r: [f32; 4]| (r[0] - home[0]).hypot(r[1] - home[1]);
    assert!(distance(middle) < distance(lifted));
    advance_zoom(&mut rt, 50);
    assert!(rt.find("gallery-drag-preview-one").is_none());
    assert!(rt.find("gallery-doc-one").is_some());
    assert!(rt.state.library.collections.is_empty());
}

#[test]
fn production_gallery_assigns_multiple_selected_cards_to_an_existing_collection() {
    let mut rt = runtime(false);
    rt.update(|s, tx| {
        s.library.collections.push(crate::collections::Collection {
            id: "personal-reading".into(),
            workspace_id: "personal".into(),
            name: "Reading".into(),
            query: crate::collections::Query {
                types: vec!["web_article".into()],
                tag_match: "all".into(),
                ..Default::default()
            },
            updated_at: 1,
        });
        s.set_library_view(LibraryView::Gallery, tx);
        s.switch_workspace(Some("personal".into()), tx);
    });
    advance_zoom(&mut rt, 40);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods { alt: true, ..Default::default() }));
    click(&mut rt, "gallery-doc-one");
    click(&mut rt, "gallery-doc-three");
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    rt.frame(0.0);
    assert!(rt.find("gallery-selection-done").is_some());
    let (x, y) = group_drag(&mut rt, "gallery-doc-three", "gallery-collection-personal-reading");
    rt.pointer_up(x, y);
    advance_zoom(&mut rt, 48);
    assert_eq!(rt.state.library.collections.len(), 1);
    let collection = &rt.state.library.collections[0];
    assert_eq!(collection.query.types, ["web_article"]);
    assert_eq!(collection.query.assigned_document_ids.as_deref().unwrap(), ["three", "one"]);
    assert!(collection.includes(rt.state.library.document("three").unwrap()));
    assert!(rt.state.library.document("three").unwrap().tags.is_empty());
    assert!(rt.find("gallery-selection-done").is_none());
}
