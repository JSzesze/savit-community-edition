use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn scene(gallery: bool, dark: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = None;
    if gallery {
        state.shell.library_view = crate::layout::LibraryView::Gallery;
    }
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    if gallery {
        rt.update(|_, tx| tx.scroll_into_view_in("gallery-scroll", "gallery-doc-two"));
        rt.frame(0.0);
    }
    rt
}
fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.key)
}
fn secondary(rt: &mut Runtime<State>, target: &str) {
    let (x, y) = rt.find(target).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.0);
}
fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(0.0);
}
fn click(rt: &mut Runtime<State>, target: &str) {
    let (x, y) = rt.find(target).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

fn poll(rt: &mut Runtime<State>) {
    rt.update(|s, tx| {
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
}

#[test]
fn successful_trash_toast_expires_after_eight_seconds_without_affecting_trash() {
    use std::time::Duration;
    let mut rt = scene(false, true);
    rt.update(|s, tx| s.change_trash("two", true, tx));
    poll(&mut rt);
    let due = rt.state.deletion.notices[0].dismiss_at.unwrap();
    rt.update(|s, tx| {
        assert!(!s.poll_trash_notices(due - Duration::from_millis(1), tx));
    });
    assert_eq!(rt.state.deletion.notices.len(), 1);
    rt.update(|s, tx| {
        assert!(s.poll_trash_notices(due, tx));
    });
    assert!(rt.state.deletion.notices.is_empty());
    assert!(
        rt.state
            .library
            .documents
            .iter()
            .find(|d| d.id == "two")
            .unwrap()
            .trashed_at
            .is_some()
    );
}

#[test]
fn hovering_over_undo_pauses_the_toast_and_resumes_after_leaving() {
    use std::time::Duration;
    let mut rt = scene(false, true);
    rt.update(|s, tx| s.change_trash("two", true, tx));
    poll(&mut rt);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let due = rt.state.deletion.notices[0].dismiss_at.unwrap();
    let (x, y) = rt.find("trash-undo-two").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.0);
    assert!(rt.state.deletion.notices[0].hovered);
    rt.update(|s, tx| {
        assert!(!s.poll_trash_notices(due + Duration::from_secs(60), tx));
    });
    assert_eq!(rt.state.deletion.notices.len(), 1);
    rt.pointer_move(20.0, 60.0);
    rt.frame(0.0);
    assert!(!rt.state.deletion.notices[0].hovered);
    let resumed = rt.state.deletion.notices[0].dismiss_at.unwrap();
    assert!(resumed > std::time::Instant::now() + Duration::from_secs(6));
    rt.update(|s, tx| {
        s.poll_trash_notices(resumed, tx);
    });
    assert!(rt.state.deletion.notices.is_empty());
}

#[test]
fn focused_undo_pending_requests_and_errors_do_not_time_out() {
    use std::time::{Duration, Instant};
    let mut rt = scene(false, true);
    rt.update(|s, tx| {
        s.change_trash("two", true, tx);
        assert!(!s.poll_trash_notices(Instant::now() + Duration::from_secs(60), tx));
    });
    poll(&mut rt);
    rt.update(|_, tx| tx.focus("trash-undo-two", true));
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.poll_trash_notices(Instant::now(), tx);
    });
    assert!(rt.state.deletion.notices[0].dismiss_at.is_none());
    rt.update(|s, tx| {
        assert!(!s.poll_trash_notices(Instant::now() + Duration::from_secs(60), tx));
    });
    assert_eq!(rt.state.deletion.notices.len(), 1);
    rt.update(|_, tx| tx.focus("breadcrumb-gallery", true));
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.poll_trash_notices(Instant::now(), tx);
    });
    let due = rt.state.deletion.notices[0].dismiss_at.unwrap();
    rt.update(|s, tx| {
        s.poll_trash_notices(due, tx);
    });
    assert!(rt.state.deletion.notices.is_empty());
    rt.update(|s, tx| {
        s.change_trash("three", true, tx);
        while s.receiver.try_recv().is_ok() {}
        s.trash_failed("three".into(), crate::ApiError::Network, tx);
        assert!(!s.poll_trash_notices(Instant::now() + Duration::from_secs(60), tx));
    });
    assert!(rt.state.deletion.notices[0].error.is_some());
}

#[test]
fn trash_is_immediate_without_a_dialog_and_undo_restores_the_source() {
    for gallery in [false, true] {
        let mut rt = scene(gallery, true);
        let before = rt.state.reader.selected.clone();
        let body = rt.state.reader.source.clone();
        let target = if gallery {
            "gallery-doc-two"
        } else {
            "doc-two"
        };
        secondary(&mut rt, target);
        click(&mut rt, "document-actions-item6");
        assert!(rt.find("delete-source-dialog").is_none());
        assert!(
            rt.state
                .library
                .documents
                .iter()
                .find(|d| d.id == "two")
                .unwrap()
                .trashed_at
                .is_some()
        );
        assert!(!rt.state.library.visible_documents().any(|d| d.id == "two"));
        assert_eq!(rt.state.reader.selected, before);
        assert_eq!(rt.state.reader.source, body);
        poll(&mut rt);
        assert!(rt.find("trash-notice-two").is_some());
        rt.update(|s, tx| s.undo_trash("two", tx));
        rt.frame(0.0);
        assert!(rt.state.library.visible_documents().any(|d| d.id == "two"));
        poll(&mut rt);
        assert!(!rt.state.deletion.pending.contains_key("two"));
        assert!(rt.state.deletion.notices.is_empty());
    }
}

#[test]
fn undo_before_acknowledgement_and_consecutive_trash_operations_are_independent() {
    let mut rt = scene(false, true);
    rt.update(|s, tx| {
        s.change_trash("two", true, tx);
        s.change_trash("three", true, tx);
        s.undo_trash("two", tx);
    });
    rt.frame(0.0);
    assert!(rt.state.library.visible_documents().any(|d| d.id == "two"));
    assert!(
        !rt.state
            .library
            .visible_documents()
            .any(|d| d.id == "three")
    );
    poll(&mut rt);
    poll(&mut rt);
    assert!(rt.state.deletion.pending.is_empty());
    assert!(rt.state.library.visible_documents().any(|d| d.id == "two"));
    assert!(
        rt.state
            .library
            .documents
            .iter()
            .find(|d| d.id == "three")
            .unwrap()
            .trashed_at
            .is_some()
    );
}

#[test]
fn trash_failure_rolls_back_and_offers_retry_without_a_modal() {
    let mut rt = scene(false, false);
    rt.update(|s, tx| {
        s.change_trash("two", true, tx);
        while s.receiver.try_recv().is_ok() {}
        s.worker().send(crate::Event::TrashFailed(
            "two".into(),
            crate::ApiError::Network,
        ));
    });
    poll(&mut rt);
    assert!(rt.state.library.visible_documents().any(|d| d.id == "two"));
    assert!(rt.state.deletion.pending.is_empty());
    assert!(rt.state.deletion.notices[0].error.is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Retry"))
    );
    assert!(rt.find("delete-source-dialog").is_none());
}

#[test]
fn trash_fades_and_closes_the_gap_and_stale_sync_cannot_resurrect_it() {
    for reduced in [false, true] {
        let mut rt = scene(false, true);
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.0);
        let rect = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap()
                .rect
        };
        let before = rect(&rt, "doc-three")[1];
        let stale = rt.state.library.documents.clone();
        rt.update(|s, tx| s.change_trash("two", true, tx));
        rt.frame(0.0);
        if !reduced {
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("doc-two") && e.exiting)
            );
            rt.frame(0.05);
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("doc-two")
                        && e.opacity > 0.0
                        && e.opacity < 1.0)
            );
        }
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("doc-two").is_none());
        assert!(rect(&rt, "doc-three")[1] < before - 20.0);
        rt.update(|s, _| {
            s.worker()
                .send(crate::Event::Update(crate::sync::Update::Documents(
                    stale.clone(),
                )))
        });
        poll(&mut rt);
        assert!(!rt.state.library.visible_documents().any(|d| d.id == "two"));
    }
}

#[test]
fn trash_keeps_data_and_supports_later_restore_after_dismissing_undo() {
    let mut rt = scene(false, true);
    rt.update(|s, tx| s.change_trash("one", true, tx));
    rt.frame(0.0);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
    poll(&mut rt);
    rt.update(|s, tx| {
        s.deletion.notices.clear();
        s.show_trash(tx);
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state
            .library
            .visible_documents()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );
    assert_eq!(rt.state.library.documents.len(), 4);
    secondary(&mut rt, "doc-one");
    click(&mut rt, "document-actions-item0");
    poll(&mut rt);
    assert_eq!(rt.state.library.visible_documents().count(), 0);
    click(&mut rt, "breadcrumb-gallery");
    assert!(!rt.state.library.trash);
    assert_eq!(rt.state.library.visible_documents().count(), 4);
}

#[test]
fn list_and_gallery_context_menus_target_without_navigating_and_copy_the_target() {
    for gallery in [false, true] {
        let mut rt = scene(gallery, true);
        rt.frame(0.0);
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let before = rt.state.reader.selected.clone();
        let body = rt.state.reader.source.clone();
        let target = if gallery {
            "gallery-doc-two"
        } else {
            "doc-two"
        };
        let geometry = rt
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some(target))
            .unwrap()
            .rect;
        secondary(&mut rt, target);
        assert_eq!(rt.state.document_menu.as_ref().unwrap().id, "two");
        assert_eq!(rt.state.reader.selected, before);
        assert_eq!(rt.state.reader.source, body);
        assert_eq!(
            rt.elements()
                .iter()
                .find(|e| e.key.as_deref() == Some(target))
                .unwrap()
                .rect,
            geometry
        );
        assert!(rt.find("document-actions-menu").is_some());
        click(&mut rt, "document-actions-item4");
        assert!(rt.state.document_menu.is_none());
        assert_eq!(
            clipboard.text().as_deref().map(|s| s.as_str()),
            Some("Designing a calmer digital life")
        );
        assert_eq!(rt.state.reader.selected, before, "copy must not navigate");
        assert_eq!(
            focused(&rt).as_deref(),
            Some(if gallery { target } else { "doc-one" })
        );
        assert!(
            rt.elements()
                .into_iter()
                .filter(|e| e.focused)
                .all(|e| !e.focus_visible),
            "pointer-opened menus return without a focus ring"
        );
        secondary(&mut rt, target);
        click(&mut rt, "document-actions-item3");
        assert_eq!(
            clipboard.text().as_deref().map(|s| s.as_str()),
            Some("https://example.com/reading")
        );
    }
}

#[test]
fn sync_removing_a_context_target_dismisses_it_without_changing_the_reader() {
    let mut rt = scene(false, true);
    secondary(&mut rt, "doc-two");
    rt.update(|s, tx| {
        s.library.documents.retain(|d| d.id != "two");
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
    assert!(rt.state.document_menu.is_none());
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    assert!(rt.find("document-actions-menu").is_none());
}

#[test]
fn context_menu_keyboard_skips_unavailable_links_and_escape_restores_focus() {
    let mut rt = scene(false, false);
    rt.update(|s, tx| {
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "three")
            .unwrap()
            .source_url = None;
        tx.focus("doc-three", true);
    });
    rt.frame(0.0);
    click(&mut rt, "doc-three");
    let before = rt.state.reader.selected.clone();
    key(&mut rt, Key::ContextMenu);
    assert_eq!(rt.state.document_menu.as_ref().unwrap().id, "three");
    assert_eq!(rt.state.reader.selected, before);
    let unavailable: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k == "document-actions-item1" || k == "document-actions-item3")
        })
        .collect();
    assert_eq!(unavailable.len(), 2);
    assert!(unavailable.iter().all(|e| !e.focusable));
    // The menu focuses its first available action; Down skips both disabled ones.
    key(&mut rt, Key::Down);
    assert_eq!(focused(&rt).as_deref(), Some("document-actions-item4"));
    key(&mut rt, Key::Escape);
    assert!(rt.state.document_menu.is_none());
    assert_eq!(focused(&rt).as_deref(), Some("doc-three"));
    assert_eq!(rt.state.reader.selected, before);
}

#[test]
fn context_menu_open_action_and_outside_dismissal_preserve_view_contracts() {
    for gallery in [false, true] {
        let mut rt = scene(gallery, true);
        let target = if gallery {
            "gallery-doc-two"
        } else {
            "doc-two"
        };
        secondary(&mut rt, target);
        click(&mut rt, "document-actions-item0");
        assert!(rt.state.document_menu.is_none());
        assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
        assert!(!rt.state.is_gallery());
        assert_eq!(focused(&rt).as_deref(), Some("source-scroll-two"));
        if gallery {
            assert!(rt.state.gallery.reading);
        }
    }
    let mut rt = scene(false, true);
    secondary(&mut rt, "doc-two");
    rt.pointer_down(1100.0, 740.0);
    rt.pointer_up(1100.0, 740.0);
    rt.frame(0.0);
    assert!(rt.state.document_menu.is_none());
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
}

#[test]
fn menus_fit_window_edges_in_both_themes_and_close_on_workspace_change() {
    for dark in [false, true] {
        let mut rt = scene(false, dark);
        rt.update(|s, tx| {
            s.open_document_menu(
                "two".into(),
                "doc-two".into(),
                rune::PointerPress {
                    x: 1118.0,
                    y: 758.0,
                },
                tx,
            )
        });
        rt.frame(0.0);
        let menu = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("document-actions-menu"))
            .unwrap();
        let [x, y, w, h] = menu.rect;
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= 1120.5 && y + h <= 760.5,
            "{:?}",
            menu.rect
        );
        rt.update(|s, tx| s.switch_workspace(Some("personal".into()), tx));
        rt.frame(0.0);
        assert!(rt.state.document_menu.is_none());
        assert!(rt.find("document-actions-menu").is_none());
    }
}

#[test]
fn open_menus_retain_the_owners_real_hover_and_release_it_without_click_through() {
    for gallery in [false, true] {
        let mut rt = scene(gallery, true);
        let target = if gallery {
            "gallery-doc-two"
        } else {
            "doc-two"
        };
        let (x, y) = rt.find(target).unwrap();
        rt.pointer_move(x, y);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let presentation_y = gallery.then(|| {
            rt.elements()
                .into_iter()
                .find(|e| {
                    e.key.as_deref() == Some("gallery-card-presentation") && e.path.contains(target)
                })
                .unwrap()
                .rect[1]
        });
        secondary(&mut rt, target);
        let (x, y) = rt.find("document-actions-item4").unwrap();
        rt.pointer_move(x, y);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let owner = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(target))
            .unwrap();
        assert!(
            owner.hover > 0.99,
            "owner retains its existing hover track: {}",
            owner.hover
        );
        assert!(
            owner.inert,
            "the visual hold must not bypass modal input isolation"
        );
        if let Some(before) = presentation_y {
            let after = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.key.as_deref() == Some("gallery-card-presentation") && e.path.contains(target)
                })
                .unwrap()
                .rect[1];
            assert!(
                (after - before).abs() < 0.1,
                "gallery lift stays held: {before} -> {after}"
            );
        }
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        // An outside press dismisses only; it cannot activate the row beneath it.
        let (x, y) = (owner.rect[0] + 2.0, owner.rect[1] + 2.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.pointer_move(20.0, 740.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.document_menu.is_none());
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        let owner = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(target))
            .unwrap();
        assert!(
            owner.hover < 0.001,
            "closing releases the hold: {}",
            owner.hover
        );
    }
}

#[test]
fn info_trigger_stays_hovered_while_appearance_is_open() {
    let mut rt = scene(false, true);
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-section-seg-1");
    let (x, y) = rt.find("reader-text-size-seg-1").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let hover = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("info-toggle"))
            .unwrap()
            .hover
    };
    assert!(hover(&rt) > 0.99);
    key(&mut rt, Key::Escape);
    rt.pointer_move(20.0, 740.0);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(hover(&rt) < 0.001);
}
