//! Native Runtime acceptance for bounded source-list mounting and offscreen work.
use super::*;
use crate::{Document, commands::Command};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use std::time::{SystemTime, UNIX_EPOCH};

fn id(index: usize) -> String {
    format!("virtual-{index:05}")
}

fn library(count: usize) -> State {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader = Default::default();
    state.reading = Default::default();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    state.library.documents = (0..count)
        .map(|index| Document {
            id: id(index),
            title: format!("Saved source {index:05}"),
            source_key: "virtual-v1".into(),
            kind: "web_article".into(),
            source_url: (index % 2 == 0).then(|| "https://example.test/source".into()),
            workspace_id: Some("personal".into()),
            created_at: now - index as i64 * 86_400_000,
            updated_at: now,
            ..Default::default()
        })
        .collect();
    for document in &state.library.documents {
        state.reader.sources.insert(
            document.id.clone(),
            (
                document.source_key.clone(),
                format!("Cached body for {}", document.id),
            ),
        );
    }
    state.select(id(0));
    state.restore_reading(&mut rune::Tx::default());
    state
}

fn runtime(count: usize, reduced: bool) -> Runtime<State> {
    let mut runtime = Runtime::new(library(count), view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.poll = Some(crate::poll);
    runtime.set_system_reduced_motion(reduced);
    runtime.frame(0.0);
    runtime
}

fn rows(runtime: &Runtime<State>) -> Vec<(String, [f32; 4])> {
    runtime
        .elements()
        .into_iter()
        .filter_map(|element| {
            let key = element.key?;
            (!element.exiting && key.starts_with("doc-virtual-")).then_some((key, element.rect))
        })
        .collect()
}

fn viewport(runtime: &Runtime<State>) -> [f32; 4] {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("library-scroll"))
        .unwrap()
        .rect
}

fn visible_rows(runtime: &Runtime<State>) -> Vec<(String, [f32; 4])> {
    let viewport = viewport(runtime);
    let mut rows = rows(runtime)
        .into_iter()
        .filter(|(_, rect)| {
            rect[1] >= viewport[1] && rect[1] + rect[3] <= viewport[1] + viewport[3]
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
    rows
}

fn settle(runtime: &mut Runtime<State>) {
    for _ in 0..60 {
        runtime.frame(1.0 / 60.0);
    }
}

fn key(runtime: &mut Runtime<State>, key: Key) {
    runtime.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    runtime.frame(1.0 / 120.0);
}

#[test]
fn large_list_mounts_viewport_rows_and_keyboard_reveals_distant_selection() {
    for count in [1000, 5000] {
        let mut runtime = runtime(count, true);
        assert!(
            rows(&runtime).len() < 80,
            "initial mounted rows must stay bounded at {count} sources"
        );
        let distant = count - 3;
        runtime.update(|state, tx| {
            state.select(id(distant));
            state.restore_reading(tx);
            Command::FocusSources.run(state, tx);
        });
        settle(&mut runtime);
        let target = format!("doc-{}", id(distant));
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.focused && element.key.as_deref() == Some(&target)),
            "Focus Sources reaches {target}; focused={:?}, offset={:?}, pending={:?}, target_rect={:?}, viewport={:?}, mounted={:?}",
            runtime
                .elements()
                .iter()
                .filter(|element| element.focused)
                .map(|element| element.key.clone())
                .collect::<Vec<_>>(),
            runtime.state.library.scroll.get(),
            runtime.state.library.pending_list_focus,
            rows(&runtime)
                .iter()
                .find(|(key, _)| key == &target)
                .map(|(_, rect)| rect),
            viewport(&runtime),
            rows(&runtime)
                .iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        );
        assert!(
            visible_rows(&runtime).iter().any(|(key, _)| key == &target),
            "focused source is drawn inside the viewport"
        );
        assert!(
            rows(&runtime).len() < 80,
            "distant reveal keeps mounting bounded"
        );
        assert!(runtime.state.library.scroll.get()[1] > 10_000.0);
        assert!(
            runtime.state.library.visible_icons.len() < 80,
            "favicon interest remains bounded after distant navigation"
        );
        key(&mut runtime, Key::Down);
        assert_eq!(runtime.state.reader.selected, Some(id(distant + 1)));
        settle(&mut runtime);
        key(&mut runtime, Key::Up);
        assert_eq!(runtime.state.reader.selected, Some(id(distant)));
        assert!(
            runtime
                .state
                .reader
                .source
                .as_deref()
                .unwrap()
                .contains(&id(distant))
        );
        assert!(rows(&runtime).len() < 80);

        // A previously measured offscreen row can acquire a second metadata
        // line without changing its key/order. It must reveal with fresh data
        // and the new height rather than reusing a stale virtual-row measure.
        let before_height = rows(&runtime)
            .into_iter()
            .find(|(key, _)| key == &target)
            .unwrap()
            .1[3];
        runtime.update(|_, tx| {
            tx.focus("breadcrumb-gallery", false);
            tx.scroll_to_instant("library-scroll", 0.0, 0.0);
        });
        settle(&mut runtime);
        runtime.update(|state, _| {
            let mut documents = state.library.documents.clone();
            let document = documents
                .iter_mut()
                .find(|document| document.id == id(distant))
                .unwrap();
            document.title = "Fresh metadata after scrolling away".into();
            document.source_url = Some("https://late.example.test/source".into());
            document.updated_at += 1;
            state.library_received(documents);
        });
        runtime.frame(0.0);
        runtime.update(|state, tx| Command::FocusSources.run(state, tx));
        settle(&mut runtime);
        let after_height = rows(&runtime)
            .into_iter()
            .find(|(key, _)| key == &target)
            .unwrap()
            .1[3];
        assert!(
            after_height > before_height + 10.0,
            "metadata adds the authored second row line"
        );
        assert!(runtime.elements().iter().any(|element| {
            element.path.contains(&target)
                && element.text.as_deref() == Some("Fresh metadata after scrolling away")
        }));
        assert!(runtime.elements().iter().any(|element| {
            element.path.contains(&target) && element.text.as_deref() == Some("late.example.test")
        }));
        assert!(visible_rows(&runtime).iter().any(|(key, _)| key == &target));
        assert!(visible_rows(&runtime).iter().any(|(key, _)| key == &target));
        assert_eq!(runtime.state.reader.selected, Some(id(distant)));
        assert!(rows(&runtime).len() < 80);
        assert!(runtime.state.library.visible_icons.len() < 80);
    }
}

#[test]
fn distant_saved_offset_survives_late_selected_source_without_revealing_it() {
    let mut state = library(1000);
    state.library.scroll.set([0.0, 12_000.0]);
    state.reading.pending_list = Some([0.0, 12_000.0]);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::poll);
    settle(&mut runtime);
    assert!(runtime.state.reading.pending_list.is_none());
    assert_eq!(runtime.state.library.scroll.get(), [0.0, 12_000.0]);
    assert!(rows(&runtime).len() < 80);
    let before = visible_rows(&runtime);
    assert!(!before.is_empty());
    assert!(!before.iter().any(|(key, _)| key == "doc-virtual-00000"));
    runtime
        .state
        .worker()
        .send(crate::Event::Update(crate::Update::Source {
            id: id(0),
            key: "virtual-v1".into(),
            content: "Late cached source".into(),
        }));
    runtime.frame(1.0 / 120.0);
    assert_eq!(runtime.state.library.scroll.get(), [0.0, 12_000.0]);
    assert_eq!(
        visible_rows(&runtime),
        before,
        "late selected content leaves the drawn rows in place"
    );
    assert_eq!(
        runtime.state.reader.source.as_deref(),
        Some("Late cached source")
    );
}

#[test]
fn trash_and_undo_keep_gap_motion_and_row_identity_inside_a_virtual_window() {
    for reduced in [false, true] {
        let mut runtime = runtime(1000, reduced);
        runtime.update(|_, tx| tx.scroll_to_instant("library-scroll", 0.0, 12_000.0));
        settle(&mut runtime);
        let visible = visible_rows(&runtime);
        assert!(visible.len() >= 4);
        let (target, _) = &visible[1];
        let document = target.strip_prefix("doc-").unwrap().to_owned();
        let (neighbor, before) = &visible[2];
        let offset = runtime.state.library.scroll.get();
        // Hold acknowledgements until Undo so this also exercises Undo-before-reply.
        runtime.poll = None;
        runtime.update(|state, tx| state.change_trash(&document, true, tx));
        runtime.frame(0.0);
        if !reduced {
            assert!(
                runtime
                    .elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some(target) && e.exiting)
            );
            runtime.frame(0.05);
            assert!(
                runtime
                    .elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some(target)
                        && e.opacity > 0.0
                        && e.opacity < 1.0)
            );
        }
        settle(&mut runtime);
        assert!(runtime.find(target).is_none());
        let after = rows(&runtime)
            .into_iter()
            .find(|(key, _)| key == neighbor)
            .unwrap()
            .1;
        assert!(
            after[1] < before[1] - 10.0,
            "the following row closes the removed row's gap"
        );
        assert_eq!(runtime.state.library.scroll.get(), offset);
        runtime.update(|state, tx| state.undo_trash(&document, tx));
        runtime.update(|state, tx| {
            crate::poll(state, 0.0, tx);
        });
        settle(&mut runtime);
        assert_eq!(runtime.state.library.visible_documents().count(), 1000);
        assert!(runtime.state.deletion.pending.is_empty());
        let restored = rows(&runtime)
            .into_iter()
            .find(|(key, _)| key == neighbor)
            .unwrap()
            .1;
        assert!(
            (restored[1] - before[1]).abs() < 1.0,
            "Undo restores the neighbor's original position"
        );
        assert_eq!(runtime.state.library.scroll.get(), offset);
        assert!(rows(&runtime).len() < 80);
    }
}
