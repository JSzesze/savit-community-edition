use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn runtime(width: f32) -> Runtime<State> {
    runtime_size(width, 760.0)
}
fn runtime_size(width: f32, height: f32) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt.frame(0.2);
    rt
}
fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    rt.frame(0.2);
}
fn click(rt: &mut Runtime<State>, target: &str) {
    let (x, y) = rt
        .find(target)
        .unwrap_or_else(|| panic!("missing {target}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.frame(0.2);
}
fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| e.focused)
        .and_then(|e| e.key.clone())
}

#[test]
fn search_palette_entrance_is_shared_and_ready_to_type_on_the_first_frame() {
    let command = KeyEvent {
        key: Key::Command('k'),
        mods: Mods { cmd: true, ..Default::default() },
    };
    for reduced in [false, true] {
        for from_header in [false, true] {
            let mut rt = runtime(1120.0);
            rt.set_system_reduced_motion(reduced);
            rt.poll = None;
            rt.state.demo = false;
            let reader = rt.presented("source-article").unwrap();
            if from_header {
                let (x, y) = rt.find("gallery-search").unwrap();
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
            } else {
                rt.key(command.clone());
            }
            rt.frame(0.0);
            let first = rt.presented("quick-search-dialog").unwrap();
            assert!(rt.state.quick.edit.focused);
            assert!(rt.state.quick.initial_titles && rt.state.quick.pending);
            assert!(rt.find("quick-hit-one").is_some());
            assert!(rt.find("quick-loading").is_none());
            let frame = |rt: &mut Runtime<State>| rt.frame(1.0 / 120.0);
            for _ in 0..5 {
                frame(&mut rt);
            }
            let middle = rt.presented("quick-search-dialog").unwrap();
            rt.paste("design");
            frame(&mut rt);
            assert_eq!(rt.state.quick.edit.text, "design");
            assert!(rt.find("quick-hit-one").is_some(), "typing keeps the seeded rows");
            for _ in 0..42 {
                frame(&mut rt);
            }
            let end = rt.presented("quick-search-dialog").unwrap();
            assert_eq!(rt.presented("source-article"), Some(reader));
            assert!((end.1 - 1.0).abs() < 0.005);
            if reduced {
                assert_eq!(first, end);
            } else {
                assert!(first.1 < middle.1 && middle.1 < end.1);
                assert_eq!(first.0, middle.0);
                assert_eq!(middle.0, end.0, "the dialog fades in place");
            }
            key(&mut rt, Key::Escape);
            assert!(!rt.state.quick.open);
        }
    }
}

#[test]
fn palette_previews_without_selecting_and_opens_selected_workspace() {
    let mut rt = runtime(1120.0);
    rt.update(|s, tx| s.open_quick_search(tx));
    rt.frame(0.0);
    rt.frame(0.2);
    assert!(rt.find("quick-search-dialog").is_some());
    assert!(
        rt.find("quick-preview-markdown").is_some(),
        "the first result is previewed as soon as search opens"
    );
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    rt.update(|s, tx| {
        s.quick.edit.text = "paying attention".into();
        s.quick_search_changed(tx);
    });
    rt.frame(0.0);
    rt.frame(0.2);
    assert_eq!(rt.state.quick.results.hits.len(), 1);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    key(&mut rt, Key::Enter);
    assert!(!rt.state.quick.open);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("four"));
    assert_eq!(rt.state.library.workspace.as_deref(), Some("research"));
    click(&mut rt, "back-to-gallery");
    assert!(rt.state.quick.open);
    assert_eq!(rt.state.quick.edit.text, "paying attention");
    assert_eq!(rt.state.quick.hit().unwrap().document.id, "four");
    assert!(rt.state.library.workspace.is_none());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
}

#[test]
fn back_from_a_search_hit_restores_the_selected_result_and_scoped_gallery() {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    for index in 0..36 {
        let mut document = state.library.document("one").unwrap().clone();
        document.id = format!("idea-{index}");
        document.title = format!("Ideas source {index:02}");
        state.library.documents.push(document);
    }
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    click(&mut rt, "gallery-collection-ideas");
    rt.update(|_, tx| tx.scroll_to_instant("gallery-scroll", 0.0, 700.0));
    rt.frame(0.0);
    let gallery_offset = rt.state.gallery.scroll.get();
    assert!(gallery_offset[1] > 0.0);
    click(&mut rt, "gallery-search");
    rt.paste("ideas source");
    rt.frame(0.0);
    rt.update(|s, tx| s.quick_select(28, tx));
    rt.settle_all();
    rt.frame(0.0);
    let selected = rt.state.quick.hit().unwrap().document.id.clone();
    let result_offset = rt.state.quick.scroll.get();
    assert!(result_offset[1] > 0.0);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.reader.selected.as_deref(), Some(selected.as_str()));
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    key(&mut rt, Key::Escape);
    assert!(rt.state.quick.open);
    assert!(rt.state.is_gallery());
    assert_eq!(rt.state.quick.edit.text, "ideas source");
    assert_eq!(rt.state.quick.hit().unwrap().document.id, selected);
    assert_eq!(rt.state.quick.scroll.get(), result_offset);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.quick.open);
    assert_eq!(rt.state.gallery.scroll.get(), gallery_offset);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
}

#[test]
fn search_palette_brief_pointer_passes_leave_the_selected_preview_in_place() {
    let mut rt = runtime(1120.0);
    rt.update(|s, tx| s.open_quick_search(tx));
    rt.settle_all();
    rt.frame(0.0);
    let previous = rt.state.quick.selected;
    let row = rt.state.quick.results.hits[1].document.id.clone();
    let (x, y) = rt.find(&crate::quick_search::result_key(&row)).unwrap();
    rt.pointer_move(x, y);
    for _ in 0..6 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(rt.state.quick.selected, previous);
    for _ in 0..20 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(rt.state.quick.selected, 1);
    assert!(rt.find("quick-preview-markdown").is_some());
}

#[test]
fn palette_keyboard_and_escape_keep_reader_and_inline_filter() {
    let mut rt = runtime(780.0);
    rt.update(|s, tx| {
        s.search.edit.text = "old filter".into();
        s.open_quick_search(tx);
    });
    rt.frame(0.0);
    rt.frame(0.2);
    assert!(
        rt.find("quick-preview-markdown").is_some(),
        "compact windows show the selected source preview"
    );
    let selected = rt.state.reader.selected.clone();
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.quick.selected, 1);
    assert_eq!(rt.state.reader.selected, selected);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.quick.open);
    assert_eq!(rt.state.reader.selected, selected);
    assert_eq!(rt.state.search.edit.text, "old filter");
}

#[test]
fn search_palette_cmd_k_paste_scope_and_focus_restoration_work_through_real_handlers() {
    let mut rt = runtime(1120.0);
    rt.update(|_, tx| tx.focus("doc-one", true));
    rt.frame(0.0);
    let before = focused(&rt);
    rt.key(KeyEvent {
        key: Key::Command('k'),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    });
    rt.frame(0.0);
    rt.frame(0.2);
    assert!(rt.state.quick.open);
    assert!(
        rt.state.quick.edit.focused,
        "query receives typing immediately"
    );
    rt.paste("calmer digital");
    rt.frame(0.0);
    rt.frame(0.2);
    assert_eq!(rt.state.quick.results.hits.len(), 1);
    assert_eq!(rt.state.quick.hit().unwrap().document.id, "two");
    assert!(!crate::commands::Command::AddLink.enabled(&rt.state));
    assert!(!rt.state.can_import_files());
    click(&mut rt, "quick-scope-trigger");
    assert!(rt.state.quick.workspace_open);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.quick.workspace_open && rt.state.quick.open);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.quick.open);
    assert_eq!(focused(&rt), before);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
}

#[test]
fn search_palette_fits_minimum_window_and_modal_blocks_background_actions() {
    let mut rt = runtime_size(780.0, 560.0);
    rt.update(|s, tx| s.open_quick_search(tx));
    rt.frame(0.0);
    rt.frame(0.2);
    let panel = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("quick-search-dialog"))
        .unwrap()
        .rect;
    for key in [
        "quick-query",
        "quick-close",
        "quick-scope-trigger",
        "quick-coverage",
    ] {
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect;
        assert!(rect[0] >= panel[0] && rect[1] >= panel[1]);
        assert!(
            rect[0] + rect[2] <= panel[0] + panel[2] + 0.5
                && rect[1] + rect[3] <= panel[1] + panel[3] + 0.5,
            "{key}: {rect:?} outside {panel:?}"
        );
    }
    let selected = rt.state.reader.selected.clone();
    click(&mut rt, "gallery-add");
    assert!(!rt.state.capture.open);
    assert_eq!(rt.state.reader.selected, selected);
}

#[test]
fn search_palette_first_frame_fits_without_a_previous_window_measurement() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.open_quick_search(&mut rune::Tx::default());
    let mut rt = Runtime::new(state, view, (780.0, 560.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let panel = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("quick-search-dialog"))
        .unwrap()
        .rect;
    assert!(panel[0] >= 0.0 && panel[1] >= 0.0);
    assert!(panel[0] + panel[2] <= 780.0 && panel[1] + panel[3] <= 560.0);
    let (results, _) = rt.presented("quick-results-scroll").unwrap();
    let (preview, _) = rt.presented("quick-preview").unwrap();
    assert!(results[0] + results[2] <= preview[0] + 0.5);
    assert!(preview[2] > 350.0);
    assert!(panel[3] >= 475.0, "the taller palette should fill the compact window");
}

#[test]
fn search_palette_fx_tracks_only_matched_glyphs_including_unicode() {
    let mut rt = runtime(1120.0);
    rt.update(|s, tx| {
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .title = "Straße field guide".into();
        s.reader.sources.get_mut("one").unwrap().1 = "A quiet afternoon in the garden.".into();
        s.quick.edit.text = "strasse".into();
        s.open_quick_search(tx);
    });
    rt.frame(0.0);
    rt.frame(0.2);
    assert_eq!(rt.state.quick.results.hits.len(), 1);
    let elements = rt.elements();
    let row = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("quick-hit-one"))
        .unwrap();
    let effects: Vec<_> = elements
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("search-match-fx-"))
                && !e.exiting
        })
        .collect();
    assert_eq!(effects.len(), 1, "the single matching word owns the FX");
    let rect = effects[0].rect;
    assert!(
        rect[2] > 15.0 && rect[2] < row.rect[2] / 2.0,
        "FX is word-sized, not a row treatment: {rect:?}"
    );
    assert!(rect[3] > 0.0 && rect[3] < row.rect[3]);
    assert!(rt.find("search-result-fx").is_none());
    rt.update(|s, tx| {
        s.quick.edit.text = "unmatched".into();
        s.quick_search_changed(tx);
    });
    rt.frame(0.0);
    rt.frame(0.2);
    assert!(
        !rt.elements().iter().any(|e| e
            .key
            .as_deref()
            .is_some_and(|k| k.starts_with("search-match-fx-"))),
        "old match effects disappear with the query"
    );
}

#[test]
fn semantic_results_show_the_passage_without_highlighting_shared_words() {
    let mut rt = runtime(1120.0);
    rt.update(|s, tx| {
        s.quick.edit.text = "source".into();
        s.open_quick_search(tx);
    });
    rt.settle_all();
    rt.frame(0.0);
    let has_marks = |rt: &Runtime<State>| {
        rt.elements().iter().any(|e| {
            !e.exiting && e.key.as_deref().is_some_and(|key| {
                key.starts_with("search-match-fx-quick-title-one-")
                    || key.starts_with("search-match-fx-quick-snippet-one-")
            })
        })
    };
    assert!(has_marks(&rt), "keyword matches still paint word highlights");

    let passage = "This earlier sentence supplies the context for the source and why it matters.";
    rt.update(|s, _| {
        let hit = s.quick.results.hits.iter_mut().find(|h| h.document.id == "one").unwrap();
        hit.snippet = passage.into();
        hit.passage = Some(crate::semantic_search::PassageAnchor {
            range: 0..passage.len(),
            timestamp: None,
            heading: Some("Introduction".into()),
        });
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(!has_marks(&rt), "semantic rows cannot paint incidental word matches");
    let nodes = rt.elements();
    let snippet = nodes.iter().find(|e| {
        !e.exiting && e.key.as_deref() == Some("quick-snippet-one-text")
    }).unwrap();
    assert_eq!(snippet.text.as_deref(), Some(passage));
    for key in ["quick-location-one", "quick-preview-location"] {
        assert!(nodes.iter().any(|node| {
            node.key.as_deref() == Some(key) && node.text.as_deref() == Some("Introduction")
        }));
    }
    rt.update(|s, _| {
        let hit = s.quick.results.hits.iter_mut().find(|hit| hit.document.id == "one").unwrap();
        hit.passage.as_mut().unwrap().timestamp = Some(1776);
    });
    rt.settle_all();
    rt.frame(0.0);
    for key in ["quick-location-one", "quick-preview-location"] {
        assert!(rt.elements().iter().any(|node| {
            !node.exiting && node.key.as_deref() == Some(key) && node.text.as_deref() == Some("29:36")
        }));
    }
}

#[test]
fn search_palette_typing_retains_rows_text_and_highlights_until_results_arrive() {
    for reduced in [false, true] {
        let mut rt = runtime(1120.0);
        rt.set_system_reduced_motion(reduced);
        rt.update(|s, tx| {
            s.quick.edit.text = "source".into();
            s.open_quick_search(tx);
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let before = rt.elements();
        let row = before
            .iter()
            .find(|e| e.key.as_deref() == Some("quick-hit-one"))
            .unwrap();
        let label = before
            .iter()
            .find(|e| e.key.as_deref() == Some("quick-title-one-text"))
            .unwrap();
        let snippet = before
            .iter()
            .find(|e| e.key.as_deref() == Some("quick-snippet-one-text"))
            .unwrap();
        let coverage = before
            .iter()
            .find(|e| e.key.as_deref() == Some("quick-coverage"))
            .unwrap();
        rt.poll = None;
        rt.update(|s, tx| {
            s.demo = false; // Exercise the actual asynchronous debounce, not the scene's synchronous search.
            s.quick.edit.text = "sourc".into();
            s.quick_search_changed(tx);
        });
        rt.frame(0.0);
        assert!(rt.state.quick.pending);
        assert!(rt.find("quick-loading").is_none());
        let pending = rt.elements();
        for previous in [row, label, snippet, coverage] {
            let current = pending
                .iter()
                .find(|e| e.key == previous.key && !e.exiting)
                .unwrap();
            assert_eq!(
                current.path, previous.path,
                "typing must retain mounted identity"
            );
            assert_eq!(current.rect, previous.rect, "typing must retain geometry");
            assert_eq!(current.text, previous.text);
            assert_eq!(current.opacity, 1.0);
        }
        let fx_before: Vec<_> = before
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("search-match-fx-"))
            })
            .map(|e| e.rect)
            .collect();
        let fx_pending: Vec<_> = pending
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("search-match-fx-"))
            })
            .map(|e| e.rect)
            .collect();
        assert_eq!(
            fx_pending, fx_before,
            "pending queries must not move the previous snapshot's highlights"
        );
        rt.update(|s, tx| {
            s.demo = true;
            s.quick_search_changed(tx);
        });
        rt.frame(0.0);
        let after = rt.elements();
        for previous in [row, label, snippet] {
            let current = after
                .iter()
                .find(|e| e.key == previous.key && !e.exiting)
                .unwrap();
            assert_eq!(
                current.path, previous.path,
                "matching results update in place"
            );
            assert_eq!(current.rect, previous.rect);
            assert_eq!(current.opacity, 1.0);
        }
        // Refining to a title-only match keeps its row's context line reserved.
        rt.update(|s, tx| {
            s.quick.edit.text = "place".into();
            s.quick_search_changed(tx);
        });
        rt.frame(0.0);
        let title_only = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("quick-hit-one") && !e.exiting)
            .unwrap();
        assert_eq!(title_only.path, row.path);
        assert_eq!(title_only.rect[3], row.rect[3]);
    }
}
