//! Manual, local UI-tree/layout diagnostic. This measures CPU elapsed time,
//! without GPU submission, native presentation, network, or Keychain access.
use crate::{Document, State, commands::Command, layout::LibraryView};
use rune::{Env, Runtime, Tx};
use std::time::{Duration, Instant};

fn id(index: usize) -> String {
    format!("scaling-{index:05}")
}

fn fixture(count: usize, view: LibraryView) -> State {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader = Default::default();
    state.reading = Default::default();
    state.library.documents = (0..count)
        .map(|index| Document {
            id: id(index),
            title: format!("Saved source {index:05}: useful observations"),
            kind: "web_article".into(),
            source_key: "scaling-v1".into(),
            workspace_id: Some("personal".into()),
            created_at: 1_794_488_400_000 - index as i64 * 86_400_000,
            updated_at: 1_794_488_400_000,
            ..Default::default()
        })
        .collect();
    for document in &state.library.documents {
        state.reader.sources.insert(
            document.id.clone(),
            (
                document.source_key.clone(),
                format!(
                    "# {}\n\nCached source body for {}.\n\nA short, entirely local reading fixture.",
                    document.title, document.id
                ),
            ),
        );
    }
    state.shell.library_view = view;
    state.select(id(0));
    state.restore_reading(&mut Tx::default());
    state
}

fn assert_selected(runtime: &Runtime<State>, index: usize) {
    let id = id(index);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some(id.as_str()));
    assert!(
        runtime
            .state
            .reader
            .source
            .as_deref()
            .is_some_and(|source| { source.contains(&format!("Cached source body for {id}.")) })
    );
    assert!(runtime.state.demo);
    assert!(runtime.state.images.is_none());
    assert!(runtime.state.reader.source_requests.is_empty());
}

fn cold(count: usize, view: LibraryView) -> (Runtime<State>, Duration) {
    let state = fixture(count, view);
    let started = Instant::now();
    let mut runtime = Runtime::new(state, crate::ui::view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    let elapsed = started.elapsed();
    assert_selected(&runtime, 0);
    assert_eq!(runtime.state.library.documents.len(), count);
    (runtime, elapsed)
}

#[test]
#[ignore = "manual local library UI scaling diagnostic; no network or normal cache"]
fn native_runtime_library_scaling_diagnostic() {
    for count in [197, 1000, 5000] {
        let (mut list, list_cold) = cold(count, LibraryView::List);
        let list_rows = list
            .elements()
            .iter()
            .filter(|element| {
                element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("doc-scaling-"))
            })
            .count();
        assert!(
            list_rows > 0 && list_rows < 80,
            "mounted source rows must stay bounded: {list_rows} at {count} documents"
        );

        let mut navigation = Vec::new();
        // Prime cached selections outside the sample, then exercise the same
        // Next command used by the reader toolbar near the start, middle, end.
        for index in [0, count / 2, count - 2].into_iter().cycle().take(9) {
            list.update(|state, tx| {
                state.select(id(index));
                state.restore_reading(tx);
                tx.instant();
            });
            list.frame(0.0);
            let started = Instant::now();
            list.update(|state, tx| Command::Next.pointer(state, tx));
            list.frame(0.0);
            navigation.push(started.elapsed());
            assert_selected(&list, index + 1);
            assert!(
                list.elements()
                    .iter()
                    .filter(|element| {
                        !element.exiting
                            && element
                                .key
                                .as_deref()
                                .is_some_and(|key| key.starts_with("doc-scaling-"))
                    })
                    .count()
                    < 80,
                "navigation keeps the list window bounded"
            );
        }
        navigation.sort_unstable();
        let navigation_median = navigation[navigation.len() / 2];
        let navigation_max = navigation[navigation.len() - 1];
        drop(list);

        let (gallery, gallery_cold) = cold(count, LibraryView::Gallery);
        let cards = gallery
            .elements()
            .iter()
            .filter(|element| {
                element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("gallery-doc-scaling-"))
            })
            .count();
        assert!(
            cards > 0 && cards < 60,
            "gallery mounts only viewport cards: {cards}"
        );
        let columns = crate::gallery::columns(gallery.state.gallery.width);
        assert!(
            gallery.state.gallery.visible.len() <= 5 * columns,
            "artwork interest stays within five rows at this viewport size"
        );
        assert!(gallery.state.is_gallery());
        eprintln!(
            "{count} documents: cold list {:.3} ms ({list_rows} mounted rows); cold gallery {:.3} ms ({cards} mounted cards); warm cached Next median {:.3} ms, max {:.3} ms (9 samples)",
            list_cold.as_secs_f64() * 1000.0,
            gallery_cold.as_secs_f64() * 1000.0,
            navigation_median.as_secs_f64() * 1000.0,
            navigation_max.as_secs_f64() * 1000.0,
        );
    }
}
