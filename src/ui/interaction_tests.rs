use super::*;
use crate::state::Page;
use crate::theme::{Appearance, ThemeVariant};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn key(runtime: &mut Runtime<State>, key: Key) {
    runtime.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    runtime.frame(1.0 / 120.0);
}

fn click(runtime: &mut Runtime<State>, target: &str) {
    let (x, y) = runtime
        .find(target)
        .unwrap_or_else(|| panic!("missing {target}"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 120.0);
}

#[test]
fn library_tab_and_arrow_keys_select_sources_by_stable_id() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    for _ in 0..32 {
        key(&mut runtime, Key::Tab);
        if runtime
            .elements()
            .iter()
            .any(|element| element.focused && element.key.as_deref() == Some("doc-one"))
        {
            break;
        }
    }
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.focused && element.key.as_deref() == Some("doc-one")),
        "Tab reaches the selected library row"
    );
    key(&mut runtime, Key::Down);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    key(&mut runtime, Key::Down);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("three"));
    key(&mut runtime, Key::Up);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    assert!(runtime.find("transcript-entry").is_some());
    click(&mut runtime, "transcript-open");
    assert!(
        runtime
            .state
            .reader
            .source
            .as_deref()
            .unwrap()
            .contains("Good ideas")
    );
}

#[test]
fn appearance_controls_work_without_an_account_and_show_nonfatal_save_errors() {
    let state = State {
        demo: true,
        ..State::default()
    };
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    click(&mut runtime, "settings-toggle");
    assert!(runtime.state.page == Page::Settings);
    click(&mut runtime, "appearance-mode-seg-2");
    assert_eq!(
        runtime.state.appearance.settings.appearance,
        Appearance::Dark
    );
    click(&mut runtime, "appearance-palette/segment1");
    assert_eq!(
        runtime.state.appearance.settings.variant,
        ThemeVariant::Paper
    );
    runtime.update(|state, _| {
        state.appearance.error =
            Some("Appearance could not be saved. Your preview is still active.".into())
    });
    runtime.frame(0.0);
    assert!(runtime.find("appearance-error").is_some());
    click(&mut runtime, "settings-toggle");
    assert_eq!(runtime.state.page, Page::Library);
    assert!(runtime.find("sign-in").is_none());
}

#[test]
fn changing_theme_preserves_the_selected_source_and_reader_scroll() {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.wheel(800.0, 400.0, -1000.0);
    runtime.frame(1.0 / 120.0);
    let scroll = |runtime: &Runtime<State>| {
        runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("source-title"))
            .unwrap()
            .scrolled[1]
    };
    let before = scroll(&runtime);
    assert!(
        before.abs() > 100.0,
        "the reader was scrolled before changing appearance"
    );
    let source = runtime.state.reader.source.clone();
    let selected = runtime.state.reader.selected.clone();
    runtime.update(|state, _| {
        state.set_appearance(Appearance::Dark);
        state.set_theme_variant(ThemeVariant::Paper);
    });
    runtime.frame(1.0 / 120.0);
    assert_eq!(runtime.state.reader.selected, selected);
    assert_eq!(runtime.state.reader.source, source);
    assert!(
        (scroll(&runtime) - before).abs() < 1.0,
        "appearance preserves reader offset"
    );
    assert_eq!(runtime.state.library.documents.len(), 197);
}

#[test]
fn standalone_settings_offer_provider_keys_without_account_or_sync_controls() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.connection.session = None;
    state.local_library = Some(crate::Cache::local());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    assert!(runtime.find("library-sidebar").is_some());
    assert!(runtime.find("sign-in").is_none());

    click(&mut runtime, "settings-toggle");
    assert!(runtime.find("settings-page").is_some());
    assert!(runtime.find("library-sidebar").is_none());
    for key in ["processing-section", "pdf-import-section", "meeting-processing-section"] {
        assert!(runtime.find(key).is_some(), "{key}");
    }
    for key in ["sign-in", "settings-sign-in", "account-section", "workspace-sync-section", "library-sync"] {
        assert!(runtime.find(key).is_none(), "{key}");
    }
}

#[test]
fn settings_round_trip_preserves_the_source_and_reading_position() {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.wheel(800.0, 400.0, -1000.0);
    runtime.frame(1.0 / 120.0);
    let offset = |runtime: &Runtime<State>| {
        runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("source-title"))
            .unwrap()
            .scrolled[1]
    };
    let before = offset(&runtime);
    assert!(before.abs() > 100.0);
    let source = runtime.state.reader.source.clone();
    let selected = runtime.state.reader.selected.clone();
    click(&mut runtime, "settings-toggle");
    click(&mut runtime, "appearance-palette/segment1");
    click(&mut runtime, "settings-back");
    assert_eq!(runtime.state.reader.source, source);
    assert_eq!(runtime.state.reader.selected, selected);
    assert!(
        (offset(&runtime) - before).abs() < 1.0,
        "returning from Settings restores reading position"
    );
}

#[test]
fn command_comma_opens_settings_and_escape_returns_to_the_library() {
    let mut state = State::default();
    let mut tx = rune::Tx::default();
    assert!(crate::on_key(
        &mut state,
        &KeyEvent {
            key: Key::Command(','),
            mods: Mods {
                cmd: true,
                ..Default::default()
            }
        },
        &mut tx
    ));
    assert_eq!(state.page, Page::Settings);
    assert!(crate::on_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: Mods::default()
        },
        &mut tx
    ));
    assert_eq!(state.page, Page::Library);
}

#[test]
fn workspace_picker_scopes_list_reader_search_and_relative_navigation_offline() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.sync.offline = true;
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    click(&mut runtime, "workspace-trigger");
    click(&mut runtime, "workspace-picker-item2");
    assert_eq!(runtime.state.library.workspace.as_deref(), Some("research"));
    assert!(runtime.find("doc-one").is_none());
    assert!(runtime.find("doc-two").is_some());
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    click(&mut runtime, "transcript-open");
    assert!(
        runtime
            .state
            .reader
            .source
            .as_deref()
            .unwrap()
            .contains("Good ideas")
    );
    click(&mut runtime, "next-source");
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("four"));
    runtime.update(|s, _| {
        // Even a delayed full-library search response cannot leak other workspaces into the list.
        s.search.edit = rune::TextEdit::new("ideas");
        s.search.hits = Some(["one".into(), "four".into()].into_iter().collect());
    });
    runtime.frame(0.0);
    assert!(runtime.find("doc-one").is_none());
    assert!(runtime.find("doc-four").is_some());
    runtime.update(|s, tx| s.switch_workspace(Some("personal".into()), tx));
    runtime.frame(0.0);
    assert!(runtime.state.search.edit.text.is_empty());
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("one"));
    assert!(runtime.find("doc-four").is_none());
}

#[test]
fn empty_or_removed_workspaces_never_keep_an_out_of_scope_reader() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspaces.push(crate::client::Workspace {
        id: "empty".into(),
        name: "Empty".into(),
        is_default: false,
        ..Default::default()
    });
    let mut tx = rune::Tx::default();
    state.switch_workspace(Some("empty".into()), &mut tx);
    assert!(state.reader.selected.is_none());
    assert!(state.reader.source.is_none());
    state.select("one".into());
    assert!(
        state.reader.selected.is_none(),
        "selection cannot bypass the workspace scope"
    );
    state
        .worker()
        .send(crate::Event::Update(crate::Update::Workspaces(Vec::new())));
    crate::poll(&mut state, 0.0, &mut tx);
    assert!(state.library.workspace.is_none());
    assert_eq!(state.reader.selected.as_deref(), Some("one"));
}

#[test]
fn a_late_workspace_restore_cannot_override_an_explicit_switch() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut tx = rune::Tx::default();
    state.switch_workspace(Some("research".into()), &mut tx);
    state
        .worker()
        .send(crate::Event::WorkspaceRestored(Some("personal".into())));
    crate::poll(&mut state, 0.0, &mut tx);
    assert_eq!(state.library.workspace.as_deref(), Some("research"));
}

#[test]
fn shell_places_library_actions_in_the_shared_header() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (780.0, 560.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    let rect = |key: &str, runtime: &Runtime<State>| {
        runtime
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    for (window, sources_width) in [((780.0, 560.0), 220.0), ((1728.0, 1000.0), 286.0)] {
        runtime.update(|s, _| s.shell.sources.set_width(sources_width));
        runtime.set_viewport(window, 1.0);
        runtime.frame(0.0);
        runtime.frame(0.0);
        let rail = rect("navigation-rail", &runtime);
        assert_eq!(rail[2], 56.0);
        assert!(runtime.find("navigation-toggle").is_some());
        assert!(runtime.find("navigation-grip").is_none());
        assert!(runtime.find("collection-trigger").is_none());
        assert!(runtime.find("workspace-trigger").is_some());
        assert!(runtime.find("source-markdown").is_some());
        assert!(runtime.find("search").is_none());
        assert!(runtime.find("library-search").is_none());
        let [x, y, w, h] = rect("main-pane", &runtime);
        assert_eq!(window.0 - (x + w), 8.0);
        assert_eq!(window.1 - (y + h), 8.0);
        let sources = rect("sources-pane", &runtime);
        let frame = rect("reader-panel", &runtime);
        let header = rect("gallery-navigation-header", &runtime);
        let add = rect("gallery-add", &runtime);
        let record = rect("meeting-record", &runtime);
        assert_eq!(x, sources[0] + sources[2]);
        assert_eq!(frame, [sources[0], y, sources[2] + w, h]);
        assert_eq!(y, header[1] + header[3] + 8.0);
        assert!(add[0] + add[2] <= record[0]);
        assert_eq!(add[1], record[1]);
        assert!(record[0] >= rail[2] && record[0] + record[2] <= header[0] + header[2]);
        let toolbar = rect("reader-toolbar", &runtime);
        let toggle = rect("sources-toggle", &runtime);
        assert_eq!(toolbar[1], y);
        assert_eq!(toolbar[1] + toolbar[3], y + 36.0);
        assert_eq!(toggle[0] - toolbar[0], 12.0);
        if runtime.find("previous-source").is_some() {
            let previous = rect("previous-source", &runtime);
            assert_eq!(previous[0] - (toggle[0] + toggle[2]), 8.0);
            assert_eq!(previous[1], toggle[1]);
        }
        let list = rect("library-sidebar", &runtime);
        assert_eq!([list[1], list[3]], [y, h]);
        let scope = rect("source-list-scope", &runtime);
        assert_eq!(scope[1] - list[1], 12.0);
        assert!(rect("library-scroll", &runtime)[1] >= scope[1] + scope[3]);
    }
    click(&mut runtime, "gallery-search");
    assert!(runtime.state.quick.open);
    runtime.update(|s, _| s.close_quick_search());
    runtime.frame(0.0);
    click(&mut runtime, "breadcrumb-gallery");
    assert!(runtime.find("library-search").is_none());
    assert!(runtime.find("search-nav").is_none());
    click(&mut runtime, "gallery-search");
    assert!(runtime.state.quick.open);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.path.contains("quick-query") && e.focused)
    );
}

#[test]
fn the_rail_centers_its_buttons_and_keeps_panels_clear_of_native_window_controls() {
    let bounds = |runtime: &Runtime<State>, key: &str| runtime.presented(key).unwrap().0;
    for (controls_right, list_x, reader_x) in [
        (rune::Chrome::DEFAULT.titlebar_inset(), 75.0, 75.0),
        (84.5, 93.0, 93.0),
        (0.0, 64.0, 64.0),
    ] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut runtime = Runtime::new(state, view, (780.0, 560.0), Env::new(true, 2.0));
        runtime.set_titlebar_inset(controls_right);
        runtime.settle_all();
        runtime.frame(0.0);
        let assert_rail = |runtime: &Runtime<State>| {
            let [x, _, width, _] = bounds(runtime, "navigation-rail");
            let expected_width = if controls_right > 0.0 { list_x } else { 56.0 };
            assert_eq!([x, width], [0.0, expected_width]);
            for key in ["collection-all", "trash-nav", "settings-toggle", "workspace-trigger"] {
                let [button_x, _, button_width, _] = bounds(runtime, key);
                assert_eq!(button_width, 40.0, "{key}");
                assert_eq!(button_x + button_width / 2.0, width / 2.0, "{key}");
            }
            assert_eq!(bounds(runtime, "sidebar-footer-dither")[0], 0.0);
        };
        assert_rail(&runtime);
        let list = bounds(&runtime, "library-sidebar");
        assert_eq!([list[0], list[1]], [list_x, 52.0]);
        for open in [false, true] {
            click(&mut runtime, "sources-toggle");
            for _ in 0..24 {
                runtime.frame(1.0 / 120.0);
                if controls_right > 0.0 {
                    for key in ["library-sidebar", "main-pane", "sources-toggle"] {
                        if let Some((rect, opacity)) = runtime.presented(key)
                            && opacity > 0.0
                        {
                            assert!(rect[0] >= controls_right + 8.0, "{key}: {rect:?}");
                        }
                    }
                }
            }
            runtime.settle_all();
            runtime.frame(0.0);
            assert_eq!(runtime.state.shell.sources.is_open(), open);
            assert_rail(&runtime);
            if !open {
                let reader = bounds(&runtime, "main-pane");
                assert_eq!([reader[0], reader[1]], [reader_x, 52.0]);
            }
        }
        click(&mut runtime, "breadcrumb-gallery");
        assert!(runtime.state.is_gallery());
        assert_rail(&runtime);
        let [x, y, w, h] = bounds(&runtime, "gallery-search");
        assert!(x >= controls_right + 8.0 && x + w <= 780.0);
        assert!(y >= 0.0 && y + h <= 44.0);
        runtime.update(|state, tx| state.open_gallery_document("one".into(), tx));
        for _ in 0..120 {
            runtime.frame(1.0 / 120.0);
        }
        let list = bounds(&runtime, "library-sidebar");
        assert_eq!([list[0], list[1]], [list_x, 52.0]);
    }
}

#[test]
fn source_pane_scales_in_both_directions_and_reverses_without_remounting() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    let pane = |runtime: &Runtime<State>| runtime.presented("sources-pane").unwrap();
    let assert_clip = |runtime: &Runtime<State>| {
        let reader_left = runtime.presented("main-pane").unwrap().0[0];
        let [x, _, width, _] = runtime
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("library-sidebar"))
            .unwrap()
            .visible;
        assert!(
            width > 0.0 && x + width <= reader_left + 0.5,
            "list edge {} overlaps reader edge {reader_left}",
            x + width,
        );
    };
    let (rest, _) = pane(&runtime);
    let frame = runtime.presented("reader-panel").unwrap().0;
    click(&mut runtime, "sources-toggle");
    runtime.frame(1.0 / 120.0);
    let (closing, opacity) = pane(&runtime);
    assert!(closing[3] < rest[3] && closing[3] > rest[3] * 0.92);
    assert!(opacity > 0.0 && opacity < 1.0);
    assert_eq!(closing[0], rest[0]);
    assert_eq!(runtime.presented("reader-panel").unwrap().0, frame);
    assert!(!runtime.state.shell.sources.is_open());
    assert!(runtime.find("sources-grip").is_none());
    assert_clip(&runtime);

    click(&mut runtime, "sources-toggle");
    let (reversing, _) = pane(&runtime);
    assert!((reversing[3] - closing[3]).abs() < rest[3] * 0.025);
    assert_eq!(
        runtime
            .elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("sources-pane"))
            .count(),
        1
    );
    runtime.frame(0.5);
    assert_eq!(pane(&runtime), (rest, 1.0));

    click(&mut runtime, "sources-toggle");
    runtime.frame(0.5);
    assert!(runtime.presented("sources-pane").is_none());
    assert_eq!(runtime.presented("main-pane").unwrap().0, frame);
    click(&mut runtime, "sources-toggle");
    runtime.frame(1.0 / 120.0);
    let (opening, opacity) = pane(&runtime);
    assert!(opening[3] < rest[3] && opening[3] > rest[3] * 0.92);
    assert!(opacity > 0.0 && opacity < 1.0);
    assert_eq!(opening[0], rest[0]);
    assert_clip(&runtime);

    runtime.set_system_reduced_motion(true);
    runtime.settle_all();
    runtime.frame(0.0);
    click(&mut runtime, "sources-toggle");
    assert!(runtime.presented("sources-pane").is_none());
    click(&mut runtime, "sources-toggle");
    assert_eq!(pane(&runtime), (rest, 1.0));
}

#[test]
fn reader_column_follows_the_source_pane_through_toolbar_and_rail_actions() {
    let step = 1.0 / 120.0;
    for width in [1120.0, 1250.0, 1750.0] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut rt = Runtime::new(state, view, (width, 760.0), Env::new(true, 1.0));
        rt.set_titlebar_inset(68.0);
        rt.frame(0.0);
        let geometry = |rt: &Runtime<State>| {
            let slot = rt.presented("sources-slot").unwrap().0;
            let article = rt.presented("source-article").unwrap().0;
            let title = rt.presented("source-title").unwrap().0;
            [slot[2], article[0], article[2], title[0]]
        };
        let open = geometry(&rt);
        click(&mut rt, "sources-toggle");
        rt.settle_all();
        rt.frame(0.0);
        let closed = geometry(&rt);
        assert_eq!(closed[0], 0.0);

        for (key, to, from) in [
            ("sources-toggle", open, closed),
            ("sources-toggle", closed, open),
        ] {
            click(&mut rt, key);
            let first = geometry(&rt);
            assert!(first[0] > 0.0 && first[0] < open[0], "{width}pt {key}: {first:?}");
            for _ in 0..45 {
                let drawn = geometry(&rt);
                let t = (drawn[0] - from[0]) / (to[0] - from[0]);
                for i in 1..drawn.len() {
                    let expected = from[i] + (to[i] - from[i]) * t;
                    assert!(
                        (drawn[i] - expected).abs() <= 2.0,
                        "{width}pt {key}: slot progress {t:.3}, geometry {drawn:?}, expected {expected:.2} for index {i}"
                    );
                }
                rt.frame(step);
            }
            rt.settle_all();
            rt.frame(0.0);
            assert_eq!(geometry(&rt), to);
        }
    }
}

#[test]
fn pane_resize_uses_direct_manipulation_cancel_and_saved_layout() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    let (x, y) = runtime.find("sources-grip").unwrap();
    runtime.pointer_down(x, y);
    runtime.pointer_move(x + 64.0, y);
    runtime.frame(1.0 / 120.0);
    assert_eq!(runtime.state.shell.sources.width(), 350.0);
    // Escape cancels a held resize through Rune's drag routing.
    key(&mut runtime, Key::Escape);
    assert_eq!(runtime.state.shell.sources.width(), 286.0);
    let (x, y) = runtime.find("sources-grip").unwrap();
    runtime.pointer_down(x, y);
    runtime.pointer_move(x + 40.0, y);
    runtime.pointer_up(x + 40.0, y);
    runtime.frame(1.0 / 120.0);
    assert_eq!(runtime.state.appearance.layout.sources_width, 326.0);
    assert!(runtime.state.shell.dragging.is_none());
}

#[test]
fn shared_commands_route_menu_shortcuts_toolbar_and_pane_focus_consistently() {
    use crate::commands::Command;
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.frame(0.0);
    // The menu's actual action function and the toolbar share the same command.
    runtime.update(|s, tx| Command::Next.metadata().3(s, tx));
    runtime.frame(0.0);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    click(&mut runtime, "previous-source");
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("one"));
    runtime.key(KeyEvent {
        key: Key::Down,
        mods: Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    runtime.update(|s, tx| Command::FocusSources.run(s, tx));
    runtime.frame(0.0);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("doc-two") && e.focused)
    );
    key(&mut runtime, Key::Function(6));
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("source-scroll-two") && e.focused),
        "focused: {:?}",
        runtime
            .elements()
            .iter()
            .filter(|e| e.focused)
            .map(|e| e.key.clone())
            .collect::<Vec<_>>()
    );
    key(&mut runtime, Key::Function(6));
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("navigation-toggle") && e.focused)
    );
    runtime.update(|s, tx| Command::ToggleSources.run(s, tx));
    runtime.frame(0.0);
    assert!(runtime.find("library-sidebar").is_none());
    runtime.update(|s, tx| Command::QuickSearch.run(s, tx));
    runtime.frame(0.0);
    assert!(runtime.state.quick.open);
    assert!(runtime.find("library-sidebar").is_none());
    key(&mut runtime, Key::Escape);
    runtime.update(|s, tx| Command::FocusSources.run(s, tx));
    runtime.frame(0.0);
    assert!(runtime.find("library-sidebar").is_some());
}

#[test]
fn workspace_reading_receipts_restore_the_last_source_and_position_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let cache = crate::sync::Cache {
        api: "https://test.convex.site".into(),
        user: "owner".into(),
        root: Some(root.path().into()),
    };
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reading.writer = Some(crate::reading::Writer::start(
        cache.clone(),
        state.epoch.clone(),
        0,
    ));
    let mut tx = rune::Tx::default();
    state.switch_workspace(Some("personal".into()), &mut tx);
    state.select("three".into());
    state.open_transcript(&mut tx);
    state.restore_reading(&mut tx);
    // This state-only receipt test stands in for the list's first layout.
    state.reading.pending_list = None;
    state.reader.scroll.set([0.0, 330.0]);
    state.library.scroll.set([0.0, 70.0]);
    state.switch_workspace(Some("research".into()), &mut tx);
    assert_eq!(state.reader.selected.as_deref(), Some("two"));
    state.open_transcript(&mut tx);
    state.reader.scroll.set([0.0, 710.0]);
    state.switch_workspace(Some("personal".into()), &mut tx);
    assert_eq!(state.reader.selected.as_deref(), Some("three"));
    state.open_transcript(&mut tx);
    assert_eq!(state.reader.scroll.get(), [0.0, 330.0]);
    assert_eq!(state.library.scroll.get(), [0.0, 70.0]);
    state.checkpoint_reading();
    drop(state.reading.writer.take());
    let positions = cache
        .access(&|| true, |s| s.load_reading_positions())
        .unwrap()
        .unwrap();
    assert_eq!(positions["research"].reader[1], 710.0);
    // Reopen from metadata and receipts before source content arrives.
    let mut restored = State::default();
    crate::library_scene(&mut restored);
    let documents = std::mem::take(&mut restored.library.documents);
    restored.reader.selected = None;
    restored.reader.source = None;
    restored.reading.pending = None;
    let worker = restored.worker();
    worker.send(crate::Event::ReadingRestored(positions));
    worker.send(crate::Event::WorkspaceRestored(Some("personal".into())));
    worker.send(crate::Event::Update(crate::Update::Documents(documents)));
    crate::poll(&mut restored, 0.0, &mut tx);
    assert_eq!(restored.reader.selected.as_deref(), Some("three"));
    assert!(!restored.reader.transcript_open);
    restored.open_transcript(&mut tx);
    assert_eq!(restored.reader.scroll.get(), [0.0, 330.0]);
    // A changed source association must not inherit the old source's position.
    restored.reader.source = None;
    restored
        .library
        .documents
        .iter_mut()
        .find(|d| d.id == "three")
        .unwrap()
        .source_key = "replacement".into();
    restored.select("three".into());
    assert_eq!(
        restored.reading.pending.as_ref().unwrap().reader,
        [0.0, 0.0]
    );
}

#[test]
fn a_pending_source_remembers_the_selection_without_repeatedly_resetting_list_scroll() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader.sources.remove("two");
    state.select("two".into());
    assert!(state.reader.source.is_none());
    assert_eq!(
        state.reading.positions["*"].document.as_deref(),
        Some("two")
    );
    let mut tx = rune::Tx::default();
    state.restore_reading(&mut tx);
    state.library.scroll.set([0.0, 120.0]);
    state.restore_reading(&mut tx);
    assert_eq!(state.library.scroll.get(), [0.0, 120.0]);
}

#[test]
fn info_appearance_changes_type_preserves_progress_and_returns_keyboard_focus() {
    use crate::reader_settings::TextSize;
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.frame(0.0);
    runtime.wheel(800.0, 400.0, -1000.0);
    runtime.frame(1.0 / 120.0);
    let before = runtime.state.reader.scroll.get()[1] / runtime.state.reader.max_scroll.get()[1];
    assert!(before > 0.0);
    let selected = runtime.state.reader.selected.clone();
    click(&mut runtime, "info-toggle");
    click(&mut runtime, "info-section-seg-1");
    assert!(runtime.find("reading-controls").is_some());
    for _ in 0..12 {
        key(&mut runtime, Key::Tab);
        assert!(
            runtime
                .elements()
                .iter()
                .filter(|e| e.focused)
                .all(|e| e.path.contains("info-surface")),
            "Tab stays inside Document Info"
        );
    }
    click(&mut runtime, "reader-text-size-seg-3");
    runtime.frame(1.0 / 120.0);
    assert_eq!(
        runtime.state.appearance.reader.text_size,
        TextSize::ExtraLarge
    );
    let after = runtime.state.reader.scroll.get()[1] / runtime.state.reader.max_scroll.get()[1];
    assert!(
        (before - after).abs() < 0.002,
        "progress {before} -> {after}"
    );
    assert_eq!(runtime.state.reader.selected, selected);
    assert!(runtime.state.reader.reflow_fraction.is_none());
    key(&mut runtime, Key::Escape);
    assert!(!runtime.state.info.open);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("info-toggle") && e.focused)
    );
}

#[test]
fn source_statuses_distinguish_loading_empty_unavailable_and_retryable_errors() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader.source = None;
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    let title = |r: &Runtime<State>| {
        r.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("source-status-title"))
            .unwrap()
            .text
            .clone()
            .unwrap()
    };
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "Opening saved source…");
    runtime.update(|s, _| s.reader.fetching_source = true);
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "Downloading source…");
    runtime.update(|s, _| {
        s.reader.source = Some(String::new());
        s.reader.source_pending.insert("one:preview".into(), false);
    });
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "Source unavailable");
    assert!(runtime.find("source-retry").is_some());
    // A retry evicts only the unavailable marker and returns to the cached source.
    for _ in 0..60 {
        runtime.frame(1.0 / 60.0);
    }
    click(&mut runtime, "source-retry");
    assert!(
        !runtime
            .state
            .reader
            .source_pending
            .contains_key("one:preview")
    );
    assert!(runtime.find("source-markdown").is_some());
    runtime.update(|s, _| {
        s.reader.source = Some(String::new());
    });
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "This source is empty");
    assert!(runtime.find("source-retry").is_none());
    runtime.update(|s, _| {
        s.reader.source = None;
        s.reader.error = Some("Try again shortly.".into());
    });
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "Couldn’t open this source");
    runtime.update(|s, _| s.sync.offline = true);
    runtime.frame(0.0);
    assert_eq!(title(&runtime), "This source isn’t saved on this Mac");
}

#[test]
fn preview_availability_is_scoped_to_current_sources_and_clears_when_content_arrives() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader.sources.remove("one");
    state.reader.source = None;
    let worker = state.worker();
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.poll = Some(crate::poll);
    worker.send(crate::Event::Update(crate::Update::Unavailable {
        id: "one".into(),
        key: "obsolete".into(),
        preview_only: true,
    }));
    runtime.frame(0.0);
    assert!(runtime.state.reader.source_pending.is_empty());
    worker.send(crate::Event::Update(crate::Update::Unavailable {
        id: "one".into(),
        key: "preview".into(),
        preview_only: true,
    }));
    runtime.frame(0.0);
    assert_eq!(
        runtime
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("source-status-title"))
            .unwrap()
            .text
            .as_deref(),
        Some("Full article unavailable")
    );
    assert!(runtime.find("source-markdown").is_none());
    assert!(runtime.find("source-open-original").is_some());
    assert!(runtime.find("source-retry").is_none());
    worker.send(crate::Event::Update(crate::Update::Source {
        id: "one".into(),
        key: "preview".into(),
        content: "# Recovered article\n\nFull source text.".into(),
    }));
    runtime.frame(0.0);
    assert!(runtime.state.reader.source_pending.is_empty());
    assert!(runtime.find("source-markdown").is_some());
    // A late pending response cannot hide an already delivered complete source.
    worker.send(crate::Event::Update(crate::Update::Unavailable {
        id: "one".into(),
        key: "preview".into(),
        preview_only: true,
    }));
    runtime.frame(0.0);
    assert!(runtime.state.reader.source_pending.is_empty());
    assert!(runtime.find("source-markdown").is_some());
}

#[test]
fn clearing_an_empty_workspace_search_keeps_the_workspace_and_reader_selection() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.switch_workspace(Some("research".into()), &mut rune::Tx::default());
    state.search.edit = rune::TextEdit::new("no match anywhere");
    let selected = state.reader.selected.clone();
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    assert!(runtime.find("doc-two").is_none());
    click(&mut runtime, "clear-search");
    assert_eq!(runtime.state.library.workspace.as_deref(), Some("research"));
    assert_eq!(runtime.state.reader.selected, selected);
    assert!(runtime.find("doc-two").is_some());
}

#[test]
fn reading_width_spacing_and_reset_are_shared_with_settings() {
    use crate::reader_settings::{LineSpacing, ReaderSettings, ReadingWidth};
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1600.0, 900.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    click(&mut runtime, "info-toggle");
    click(&mut runtime, "info-section-seg-1");
    click(&mut runtime, "reader-width-seg-0");
    runtime.frame(0.0);
    let width = |r: &Runtime<State>| {
        r.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("source-article"))
            .unwrap()
            .rect[2]
    };
    assert!((width(&runtime) - 520.0).abs() < 1.0);
    click(&mut runtime, "reader-width-seg-2");
    runtime.frame(0.0);
    assert!((width(&runtime) - 760.0).abs() < 1.0);
    click(&mut runtime, "reader-line-spacing-seg-2");
    assert_eq!(runtime.state.appearance.reader.width, ReadingWidth::Wide);
    assert_eq!(
        runtime.state.appearance.reader.line_spacing,
        LineSpacing::Roomy
    );
    // Settings uses exactly the same preferences and control group.
    runtime.update(|s, tx| s.open_settings(tx));
    runtime.frame(0.0);
    assert!(runtime.find("reading-section").is_some());
    runtime.update(|s, tx| {
        s.show_library(tx);
        s.toggle_info(tx);
        s.info.appearance_open = true;
    });
    runtime.frame(0.0);
    click(&mut runtime, "reader-reset");
    assert_eq!(runtime.state.appearance.reader, ReaderSettings::default());
}

#[test]
fn cold_launch_restores_source_list_after_the_library_first_mounts() {
    for initially_hidden in [false, true] {
        let mut fixture = State::default();
        crate::performance::scene(&mut fixture);
        let mut documents = fixture.library.documents.clone();
        for document in &mut documents {
            document.workspace_id = Some("personal".into());
        }
        let source = fixture.reader.sources["performance-000"].1.clone();
        let session = fixture.connection.session.clone();
        let mut state = State {
            demo: true,
            ..Default::default()
        };
        state.connection.session = session;
        state.shell.library_view = crate::layout::LibraryView::List;
        state.shell.sources.set_open(!initially_hidden);
        let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
        runtime.poll = Some(crate::poll);
        runtime.frame(0.0); // Session is restored before the library worker returns.
        assert_eq!(runtime.find("library-scroll").is_none(), initially_hidden);
        assert!(runtime.state.library.documents.is_empty());
        {
            let w = runtime.state.worker();
            w.send(crate::Event::Update(crate::Update::Workspaces(
                fixture.library.workspaces,
            )));
            w.send(crate::Event::ReadingRestored(
                std::collections::BTreeMap::from([(
                    "personal".into(),
                    crate::reading::Position {
                        document: Some("performance-000".into()),
                        source_key: "performance-v1".into(),
                        reader: [0.0, 1200.0],
                        list: [0.0, 668.0],
                    },
                )]),
            ));
            w.send(crate::Event::WorkspaceRestored(Some("personal".into())));
            w.send(crate::Event::Update(crate::Update::Documents(documents)));
        }
        runtime.frame(1.0 / 120.0);
        runtime.frame(1.0 / 120.0);
        if initially_hidden {
            assert!(runtime.state.reading.pending_list.is_some());
            runtime.update(|s, tx| {
                s.shell.sources.set_open(true);
                tx.instant();
            });
            runtime.frame(1.0 / 120.0);
            runtime.frame(1.0 / 120.0);
        }
        assert!(runtime.state.reading.pending_list.is_none());
        assert!(
            (runtime.state.library.scroll.get()[1] - 668.0).abs() < 1.0,
            "the mounted list receives its saved offset, got {:?}",
            runtime.state.library.scroll.get()
        );
        // The selected first source can be offscreen and unmounted. Inspect a
        // drawn row so restoration is checked against the real virtual viewport.
        let elements = runtime.elements();
        let viewport = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("library-scroll"))
            .unwrap()
            .rect;
        let drawn_offset = elements
            .iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|key| key.starts_with("doc-performance-"))
                    && e.rect[1] + e.rect[3] > viewport[1]
                    && e.rect[1] < viewport[1] + viewport[3]
            })
            .unwrap()
            .scrolled[1];
        assert!(
            (drawn_offset.abs() - 668.0).abs() < 1.0,
            "actual row scroll offset is {drawn_offset}"
        );
        // Content arrives on a later worker event; this must not reset the list.
        runtime.update(|s, tx| {
            s.worker().send(crate::Event::Update(crate::Update::Source {
                id: "performance-000".into(),
                key: "performance-v1".into(),
                content: source,
            }));
            crate::poll(s, 0.0, tx);
        });
        runtime.frame(1.0 / 120.0);
        assert!((runtime.state.reader.scroll.get()[1] - 1200.0).abs() < 1.0);
        assert!((runtime.state.library.scroll.get()[1] - 668.0).abs() < 1.0);
    }
}

#[test]
fn add_link_dialog_pastes_a_url_keeps_an_explicit_destination_and_retries_idempotently() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = Some("research".into());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    click(&mut runtime, "gallery-add");
    click(&mut runtime, "gallery-add-item0");
    assert!(runtime.find("capture-dialog").is_some());
    assert_eq!(runtime.state.capture.workspace.as_deref(), Some("research"));
    assert!(
        runtime.state.capture.url.focused,
        "URL field receives focus on open"
    );
    runtime.paste("https://x.com/jack/status/20");
    runtime.frame(0.0);
    assert_eq!(
        runtime.state.capture.url.text,
        "https://x.com/jack/status/20"
    );
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Import content · X post or article"))
    );
    click(&mut runtime, "capture-import");
    assert!(runtime.state.capture.busy);
    let first_request = runtime.state.capture.submission.clone().unwrap();
    assert_eq!(first_request.1, "research");
    assert_eq!(first_request.3, crate::capture::LinkAction::Import);
    runtime
        .state
        .worker()
        .send(crate::Event::LinkSaveFailed(crate::ApiError::Network));
    runtime.frame(0.0);
    assert!(!runtime.state.capture.busy);
    assert!(runtime.find("capture-error").is_some());
    click(&mut runtime, "capture-import");
    assert_eq!(
        runtime.state.capture.submission.as_ref().unwrap().2,
        first_request.2
    );
}

#[test]
fn capture_workspace_picker_and_escape_preserve_reader_state() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = None;
    let selected = state.reader.selected.clone();
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.frame(0.0);
    click(&mut runtime, "gallery-add");
    click(&mut runtime, "gallery-add-item0");
    assert_eq!(runtime.state.capture.workspace.as_deref(), Some("personal"));
    click(&mut runtime, "capture-workspace-trigger");
    assert!(runtime.state.capture.workspace_open);
    // Select the second owned workspace through Rune Kit's real dropdown.
    let target = runtime
        .elements()
        .into_iter()
        .find(|e| e.role == "option" && e.label.as_deref() == Some("Research"))
        .unwrap();
    let target = target.key.clone().unwrap();
    click(&mut runtime, &target);
    assert_eq!(runtime.state.capture.workspace.as_deref(), Some("research"));
    key(&mut runtime, Key::Escape);
    assert!(!runtime.state.capture.open);
    assert_eq!(runtime.state.reader.selected, selected);
}

#[test]
fn accepted_link_is_selected_and_failed_extraction_is_not_shown_as_a_download() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    let document = crate::Document {
        id: "new-link".into(),
        title: "Loading...".into(),
        source_url: Some("https://example.com/test".into()),
        source_key: "transcription:new".into(),
        workspace_id: Some("research".into()),
        ..Default::default()
    };
    runtime
        .state
        .worker()
        .send(crate::Event::LinkSaved(document.clone()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.library.workspace.as_deref(), Some("research"));
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("new-link"));
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Waiting to extract…"))
    );
    // A stale manifest can't remove a newly accepted, still processing import.
    runtime
        .state
        .worker()
        .send(crate::Event::Update(crate::Update::Documents(vec![])));
    runtime.frame(0.0);
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("new-link"));
    runtime
        .state
        .worker()
        .send(crate::Event::LinkProgress(crate::client::LinkStatus {
            user_id: "preview".into(),
            document,
            stage: "failed".into(),
            error: Some("The website blocked extraction.".into()),
        }));
    runtime.frame(0.0);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Couldn’t extract this link"))
    );
    assert!(runtime.find("source-open-original").is_some());
    assert!(runtime.find("source-markdown").is_none());
}

#[test]
fn library_paste_saves_directly_but_text_fields_keep_normal_paste() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = Some("research".into());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.on_key = Some(crate::on_key);
    runtime.frame(0.0);
    runtime.paste("ordinary clipboard text");
    runtime.frame(0.0);
    assert!(!runtime.state.capture.open);
    runtime.paste(" https://youtu.be/dQw4w9WgXcQ\n");
    runtime.frame(0.0);
    assert!(!runtime.state.capture.open);
    assert!(runtime.state.capture.busy);
    assert!(runtime.find("drop-progress-toast").is_some());
    assert!(runtime.find("import-placeholder").is_some());
    assert_eq!(runtime.state.capture.workspace.as_deref(), Some("research"));
    assert_eq!(
        runtime.state.capture.url.text,
        "https://youtu.be/dQw4w9WgXcQ"
    );
    assert!(!runtime.state.capture.url.focused);
    assert!(runtime.state.capture.direct);
    assert_eq!(
        runtime.state.capture.submission.as_ref().unwrap().3,
        crate::capture::LinkAction::Import
    );
    key(&mut runtime, Key::Escape);
    runtime.update(|s, tx| crate::commands::Command::QuickSearch.run(s, tx));
    runtime.frame(0.0);
    runtime.paste("https://example.com/search-term");
    runtime.frame(0.0);
    assert!(!runtime.state.capture.open);
    assert_eq!(
        runtime.state.quick.edit.text,
        "https://example.com/search-term"
    );
    key(&mut runtime, Key::Escape);
    runtime.update(|s, tx| crate::commands::Command::Settings.run(s, tx));
    runtime.frame(0.0);
    runtime.paste("https://example.com/not-a-library-paste");
    runtime.frame(0.0);
    assert!(!runtime.state.capture.open);
}

#[test]
fn paste_as_saved_link_uses_the_clipboard_and_keeps_the_original_action_on_retry() {
    use crate::capture::LinkAction;
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.poll = Some(crate::poll);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    let paste_as_link = |rt: &mut Runtime<State>| {
        rt.key(KeyEvent {
            key: Key::Command('v'),
            mods: Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            },
        });
        for _ in 0..3 {
            rt.frame(0.0);
        }
    };

    clipboard.set_text("https://example.com/one\nhttps://example.com/two");
    paste_as_link(&mut rt);
    assert!(rt.state.capture.submission.is_none());
    assert_eq!(
        rt.state.import_feedback.rejection.as_ref().unwrap().0,
        "No link to save"
    );

    let url = "https://example.com/article?view=full#section";
    clipboard.set_text(url);
    rt.update(|s, tx| s.open_reader_find(tx));
    rt.frame(0.0);
    rt.frame(0.2);
    assert!(rt.state.find.edit.focused);
    paste_as_link(&mut rt);
    assert!(rt.state.capture.submission.is_none());
    key(&mut rt, Key::Escape);
    assert!(!rt.state.find.open);

    paste_as_link(&mut rt);
    let request = rt.state.capture.submission.clone().unwrap();
    assert_eq!(request.0, url);
    assert_eq!(request.1, "personal");
    assert_eq!(request.3, LinkAction::Save);
    assert!(!rt.state.capture.open);
    let receipt = rt.state.import_feedback.entries[0].id.clone();

    rt.state
        .worker()
        .send(crate::Event::LinkSaveFailed(crate::ApiError::Network));
    rt.frame(0.0);
    rt.update(|s, tx| s.retry_link_import(&receipt, tx));
    rt.frame(0.0);
    assert_eq!(rt.state.capture.submission, Some(request));

    let document = crate::Document {
        id: "saved-link".into(),
        title: "example.com/article".into(),
        kind: "web_article".into(),
        workspace_id: Some("personal".into()),
        source_url: Some(url.into()),
        source_key: "document:saved-link:saved-link".into(),
        ..Default::default()
    };
    rt.state
        .worker()
        .send(crate::Event::LinkSaved(document.clone()));
    rt.frame(0.0);
    assert!(rt.state.capture.imports.is_empty());
    assert_eq!(
        rt.state.import_feedback.get(&receipt).unwrap().phase,
        crate::import_feedback::Phase::Ready
    );
    assert!(rt.state.site_icon_key(&document, true).is_none());
    assert!(rt.find("source-open-original").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Saved link"))
    );
}

#[test]
fn disabled_header_control_never_requests_window_drag_or_zoom() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.select("four".into());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    let (x, y) = runtime.find("next-source").unwrap();
    for _ in 0..2 {
        runtime.pointer_down(x, y);
        assert!(runtime.take_titlebar_action().is_none());
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
    }
    // Empty titlebar space stays draggable on both sides of the split.
    for (x, y) in [(40.0, 40.0), (700.0, 22.0)] {
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        assert_eq!(
            runtime.take_titlebar_action(),
            Some(rune::TitlebarAction::Drag)
        );
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
        runtime.pointer_down(x, y);
        assert_eq!(
            runtime.take_titlebar_action(),
            Some(rune::TitlebarAction::DoubleClick)
        );
        runtime.pointer_up(x, y);
    }
}

#[test]
fn repeated_next_button_clicks_stay_in_the_toolbar_when_the_button_becomes_disabled() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.select("three".into());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    let (x, y) = runtime.find("next-source").unwrap();
    for _ in 0..3 {
        runtime.pointer_down(x, y);
        assert!(runtime.take_titlebar_action().is_none());
        runtime.pointer_up(x, y);
        runtime.frame(0.1);
    }
    assert_eq!(runtime.state.reader.selected.as_deref(), Some("four"));
}

#[test]
fn reader_arrow_navigation_keeps_the_visible_list_stable() {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    runtime.frame(0.2);
    // Select rows that are already visible partway down a real-sized library.
    runtime.update(|s, tx| {
        s.select("performance-015".into());
        s.restore_reading(tx);
        tx.scroll_to_instant("library-scroll", 0.0, 800.0);
    });
    runtime.frame(0.0);
    runtime.frame(0.2);
    let before_offset = runtime.state.library.scroll.get();
    let visible_geometry = |rt: &Runtime<State>| {
        let elements = rt.elements();
        let [_, top, _, height] = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("library-scroll"))
            .unwrap()
            .rect;
        elements
            .into_iter()
            .filter(|e| {
                e.path.contains("library-sidebar")
                    && e.rect[1] < top + height
                    && e.rect[1] + e.rect[3] > top
            })
            .map(|e| (e.path, e.rect, e.scrolled, e.revealing))
            .collect::<Vec<_>>()
    };
    let before = visible_geometry(&runtime);
    let (x, y) = runtime.find("next-source").unwrap();
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    assert!(
        runtime.state.reading.pending_list.is_none(),
        "normal reader navigation must not re-arm list restoration"
    );
    runtime.frame(0.0);
    let after = visible_geometry(&runtime);
    assert_eq!(
        runtime.state.reader.selected.as_deref(),
        Some("performance-016")
    );
    assert_eq!(
        before_offset,
        runtime.state.library.scroll.get(),
        "an already visible next row must not move the list"
    );
    assert_eq!(
        before, after,
        "selection must preserve the visible rows and their geometry"
    );
}

#[test]
fn source_selection_keeps_live_list_scroll_while_the_previous_body_is_pending() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader.sources.remove("one");
    state.reader.source = None;
    state.select("one".into());
    // The user can scroll the list while source text is still unavailable.
    state.library.scroll.set([0.0, 600.0]);
    state.select("two".into());
    assert_eq!(state.library.scroll.get(), [0.0, 600.0]);
    assert!(state.reading.pending_list.is_none());
    assert_eq!(state.reading.positions["*"].list, [0.0, 600.0]);
}

#[test]
fn list_navigation_advances_once_per_key_past_both_viewport_edges() {
    let mut state = State::default();
    crate::performance::scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    click(&mut rt, "doc-performance-000");
    // Keep the pointer in the list while new rows move under it.
    rt.pointer_move(300.0, 710.0);
    for index in 1..35 {
        key(&mut rt, Key::Down);
        assert_eq!(
            rt.state.reader.selected,
            Some(format!("performance-{index:03}")),
            "Down must select exactly one source"
        );
        for _ in 0..15 {
            rt.frame(1.0 / 120.0);
        }
    }
    assert!(rt.state.library.scroll.get()[1] > 500.0);
    rt.pointer_move(300.0, 180.0);
    for index in (0..34).rev() {
        key(&mut rt, Key::Up);
        assert_eq!(
            rt.state.reader.selected,
            Some(format!("performance-{index:03}")),
            "Up must select exactly one source"
        );
        for _ in 0..15 {
            rt.frame(1.0 / 120.0);
        }
    }
}

#[test]
fn hovering_a_list_row_does_not_steal_keyboard_selection() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.frame(0.0);
    click(&mut rt, "doc-one");
    rt.update(|_, tx| tx.focus("doc-one", true));
    rt.frame(0.0);
    let (x, y) = rt.find("doc-three").unwrap();
    rt.pointer_move(x, y);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
}

#[test]
fn accessibility_row_activation_transfers_focus_before_arrow_navigation() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("settings-toggle", false));
    rt.frame(0.0);
    assert!(rt.accessibility_action("doc-one", rune::accesskit::Action::Click, None));
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("doc-one") && e.focused)
    );
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
}

#[test]
fn pasted_links_queue_with_the_workspace_captured_at_paste_time() {
    let mut s = State::default();
    crate::library_scene(&mut s);
    s.library.workspace = Some("research".into());
    s.paste_link("https://example.com/one", &mut rune::Tx::default());
    let first_request = s.capture.submission.clone();
    s.library.workspace = Some("personal".into());
    s.paste_link("https://example.com/two", &mut rune::Tx::default());
    s.paste_link("https://example.com/two", &mut rune::Tx::default());
    assert_eq!(s.capture.submission, first_request);
    assert_eq!(
        s.capture.queued.len(),
        1,
        "repeated paste is deduplicated in the queue"
    );
    s.capture.busy = false;
    assert!(s.start_queued_link(&mut rune::Tx::default()));
    assert_eq!(s.capture.workspace.as_deref(), Some("personal"));
    assert_eq!(s.capture.url.text, "https://example.com/two");
    assert!(s.capture.busy && !s.capture.open);
}

#[test]
fn list_groups_dates_and_omits_redundant_types_without_changing_arrow_order() {
    let mut s = State::default();
    crate::library_scene(&mut s);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for (i, doc) in s.library.documents.iter_mut().enumerate() {
        doc.created_at = now - i as i64 * 86400000;
        doc.source_url = None;
        doc.kind = "audio_recording".into();
    }
    let mut rt = Runtime::new(s, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let rows: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains("library-list/"))
        .collect();
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("Today")));
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("Yesterday")));
    assert!(!rows.iter().any(|e| e.text.as_deref() == Some("Recording")));
    click(&mut rt, "doc-one");
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("three"));
}

#[test]
fn paste_scrolls_to_the_top_immediately_and_keeps_the_new_row_there_after_acknowledgement() {
    let mut s = State::default();
    crate::performance::scene(&mut s);
    let mut rt = Runtime::new(s, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_to_instant("library-scroll", 0.0, 1800.0));
    rt.frame(0.0);
    assert!(rt.state.library.scroll.get()[1] > 1000.0);
    rt.paste("https://example.com/new-paste");
    rt.frame(0.0);
    assert_eq!(rt.state.library.scroll.get(), [0.0, 0.0]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    rt.state
        .worker()
        .send(crate::Event::LinkSaved(crate::Document {
            id: "pasted-at-top".into(),
            title: "Loading...".into(),
            created_at: now,
            source_key: "transcription:new".into(),
            source_url: Some("https://example.com/new-paste".into()),
            ..Default::default()
        }));
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.library.scroll.get(), [0.0, 0.0]);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("pasted-at-top"));
    let e = rt.elements();
    let row = e
        .iter()
        .find(|e| e.key.as_deref() == Some("doc-pasted-at-top"))
        .unwrap();
    let viewport = e
        .iter()
        .find(|e| e.key.as_deref() == Some("library-scroll"))
        .unwrap();
    assert!(
        row.rect[1] >= viewport.rect[1] && row.rect[1] < viewport.rect[1] + 65.0,
        "new row appears under Today at the top"
    );
}

#[test]
fn paste_reopens_a_hidden_source_list_and_resets_its_saved_scroll() {
    let mut s = State::default();
    crate::library_scene(&mut s);
    s.shell.sources.set_open(false);
    s.library.scroll.set([0.0, 1400.0]);
    s.reading.pending_list = Some([0.0, 1400.0]);
    s.paste_link("https://example.com/link", &mut rune::Tx::default());
    assert!(s.shell.sources.is_open());
    assert_eq!(s.library.scroll.get(), [0.0, 0.0]);
    assert_eq!(s.reading.pending_list, Some([0.0, 0.0]));
}

#[test]
fn navigation_hover_preserves_source_keyboard_focus_and_selection() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.appearance.settings.accent = crate::theme::Accent::Teal;
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("doc-one", true));
    rt.frame(0.0);
    for target in ["sources-toggle", "gallery-add", "settings-toggle"] {
        let (x, y) = rt.find(target).unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.2);
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("doc-one") && e.focused)
        );
    }
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
}

fn related_runtime() -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.insert_source("one".into(), "preview".into(), "Here is the [guide](https://example.test/guide) to keep, with surrounding prose. And [another](https://example.test/other). [Repeated guide](https://example.test/guide#part).".into());
    state.update_source();
    let mut rt = Runtime::new(state, view, (1120.0, 900.0), Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt.frame(0.3);
    rt
}

#[test]
fn related_hover_and_keyboard_show_context_without_moving_the_article() {
    let mut rt = related_runtime();
    assert_eq!(rt.state.reader.related.len(), 2);
    let geometry = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("source-markdown"))
        .unwrap()
        .rect;
    let (x, y) = rt
        .find("related-link-one-https://example.test/guide")
        .unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.frame(0.1);
    assert!(
        rt.find("related-context-preview").is_none(),
        "passing over links does not flash a preview"
    );
    rt.frame(0.3);
    rt.frame(0.0);
    assert!(rt.find("related-context-preview").is_some());
    let excerpt = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("related-context-text"))
        .unwrap();
    assert!(
        excerpt.rect[3] > 35.0,
        "preview prose wraps across multiple lines"
    );
    assert!(
        excerpt.rect[2] <= 280.0,
        "preview text stays within its padded surface"
    );

    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("surrounding prose"))
    }));
    assert_eq!(
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("source-markdown"))
            .unwrap()
            .rect,
        geometry
    );
    rt.pointer_leave();
    rt.frame(0.0);
    // The open-link child is a real keyboard target; Space previews, never opens a browser.
    rt.update(|_, tx| tx.focus("related-link-one-https://example.test/guide-open", true));
    rt.frame(0.0);
    key(&mut rt, Key::Text(" ".into()));
    assert!(rt.find("related-context-preview").is_some());
    key(&mut rt, Key::Escape);
    rt.frame(0.3);
    assert!(rt.state.reader.related_preview.is_none());
    click(&mut rt, "related-toggle");
    assert!(
        rt.find("related-link-one-https://example.test/guide")
            .is_none()
    );
}

#[test]
fn related_bookmark_uses_source_workspace_and_keeps_reader_after_acknowledgement() {
    let mut rt = related_runtime();
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    click(&mut rt, "related-link-one-https://example.test/guide-save");
    assert!(rt.state.capture.busy && rt.state.capture.background);
    assert_eq!(rt.state.capture.workspace.as_deref(), Some("personal"));
    assert_eq!(rt.state.capture.url.text, "https://example.test/guide");
    let request = rt.state.capture.submission.clone();
    rt.state
        .save_related_link("https://example.test/guide#part", &mut rune::Tx::default());
    assert_eq!(rt.state.capture.submission, request);
    assert!(rt.state.capture.queued.is_empty());
    // A second bookmark captures its workspace and waits behind the first save.
    click(&mut rt, "related-link-one-https://example.test/other-save");
    assert_eq!(rt.state.capture.queued.len(), 1);
    rt.state
        .worker()
        .send(crate::Event::LinkSaved(crate::client::Document {
            id: "related-saved".into(),
            title: "Saved guide".into(),
            source_url: Some("https://example.test/guide".into()),
            workspace_id: Some("personal".into()),
            source_key: "queued".into(),
            ..Default::default()
        }));
    rt.frame(0.0);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    assert!(
        rt.state
            .library
            .documents
            .iter()
            .any(|d| d.id == "related-saved")
    );
    assert_eq!(rt.state.capture.url.text, "https://example.test/other");
    assert!(rt.state.capture.background);
}

#[test]
fn related_index_replaces_old_source_links_on_version_change() {
    let mut rt = related_runtime();
    rt.update(|s, _| {
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .source_key = "v2".into();
        s.insert_source(
            "one".into(),
            "v2".into(),
            "New [version](https://new.test/).".into(),
        );
        s.update_source();
    });
    rt.frame(0.0);
    assert_eq!(rt.state.reader.related.len(), 1);
    assert_eq!(rt.state.reader.related[0].url, "https://new.test/");
}

#[test]
fn related_bookmarks_route_to_the_article_workspace_even_in_all_workspaces() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = None;
    state.select("two".into());
    state.save_related_link("https://linked.test/guide", &mut rune::Tx::default());
    assert_eq!(state.capture.workspace.as_deref(), Some("research"));
    assert!(state.capture.background);
    state.library.documents.push(crate::client::Document {
        id: "existing-related".into(),
        workspace_id: Some("research".into()),
        source_url: Some("https://linked.test/already#part".into()),
        ..Default::default()
    });
    state.save_related_link("https://linked.test/already", &mut rune::Tx::default());
    assert!(
        state.capture.queued.is_empty(),
        "already saved URLs do not queue duplicates"
    );
}

#[test]
fn body_markdown_unfurls_use_native_ranges_without_moving_the_reader() {
    let mut s = State::default();
    crate::library_scene(&mut s);
    s.images = Some(crate::image_store::Store::for_tests());
    s.insert_source(
        "one".into(),
        "preview".into(),
        "Before a [native link](https://example.test/target) after.".into(),
    );
    s.update_source();
    let mut rt = Runtime::new(s, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    let paragraph = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Before a native link after."))
        .unwrap();
    let anchor = rt.text_range_anchor(&paragraph.path, 9..20).unwrap();
    let r = anchor.rects[0];
    rt.pointer_move(r[0] + 5.0, r[1] + r[3] * 0.5);
    rt.frame(0.0);
    assert!(rt.state.unfurls.hover.is_some());
    assert!(rt.find("body-link-preview").is_none());
    let before = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("source-markdown"))
        .unwrap()
        .rect;
    rt.update(|s, _| s.unfurls.hover.as_mut().unwrap().due = std::time::Instant::now());
    rt.frame(0.0);
    assert!(
        rt.find("body-link-preview").is_none(),
        "metadata must be ready before showing the card"
    );
    rt.state.worker().send(crate::Event::Unfurled(
        "https://example.test/target".into(),
        Some(crate::unfurl::Preview {
            title: "Destination title".into(),
            description: Some("The page’s own description.".into()),
            image: Some("https://example.test/cover.png".into()),
            site: "Example".into(),
            final_url: "https://example.test/target".into(),
        }),
    ));
    rt.frame(0.0);
    assert!(
        rt.find("body-link-preview").is_none(),
        "metadata cannot reveal an image placeholder"
    );
    let decoder = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = decoder.rgba(320, 180, vec![180; 320 * 180 * 4]);
    image.wait().unwrap();
    rt.state.images.as_ref().unwrap().insert_ready(
        crate::image_store::Key::Thumbnail(
            "https://example.test/cover.png".into(),
            crate::thumbnails::Style::default(),
        ),
        image,
    );
    rt.state.worker().send(crate::Event::ImagesChanged);
    rt.frame(0.0);
    assert!(
        rt.find("body-link-preview").is_some(),
        "ready metadata and pixels reveal together"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("unfurl-image"))
            .unwrap()
            .rect[3],
        120.0,
        "the cover lands at full size in the first visible frame"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("unfurl-title")
                && e.text.as_deref() == Some("Destination title"))
    );
    assert_eq!(
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("source-markdown"))
            .unwrap()
            .rect,
        before
    );
    assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
    rt.pointer_leave();
    rt.frame(0.0);
    assert!(rt.find("body-link-preview").is_none());
    assert!(
        rt.state
            .images
            .as_ref()
            .unwrap()
            .requested_keys(crate::image_store::Consumer::Preview)
            .is_empty()
    );
}

#[test]
fn processing_logo_is_present_only_for_active_import_stages() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let document = state
        .library
        .documents
        .iter()
        .find(|d| d.id == "one")
        .unwrap()
        .clone();
    state.reader.source = None;
    state.capture.imports.insert(
        document.id.clone(),
        crate::capture::Import {
            document,
            stage: "processing".into(),
            error: None,
        },
    );
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let logos = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("import-loading-shader"))
            .count()
    };
    assert!(
        logos(&rt) >= 2,
        "list and processing panel both use the logo"
    );
    for stage in ["queued", "processing", "cleaning"] {
        rt.update(|s, tx| {
            s.capture.imports.get_mut("one").unwrap().stage = stage.into();
            tx.instant();
        });
        rt.frame(0.0);
        assert!(logos(&rt) >= 2, "{stage} remains animated");
    }
    for stage in ["completed", "failed", "cancelled", "unavailable"] {
        rt.update(|s, tx| {
            s.capture.imports.get_mut("one").unwrap().stage = stage.into();
            tx.instant();
        });
        rt.frame(0.0);
        assert_eq!(logos(&rt), 0, "{stage} must remove the loader");
    }
    rt.update(|s, tx| {
        let import = s.capture.imports.get_mut("one").unwrap();
        import.stage = "processing".into();
        import.error = Some("Extraction failed".into());
        tx.instant();
    });
    rt.frame(0.0);
    assert_eq!(logos(&rt), 0, "an error must not keep animating");
}

#[test]
fn file_drop_and_paste_keep_the_destination_and_prefer_originals_over_clipboard_thumbnails() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.library.workspace = Some("research".into());
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let paths = vec![
        std::path::PathBuf::from("/fixtures/report.PDF"),
        std::path::PathBuf::from("/fixtures/notes.md"),
    ];
    rt.drag_files(paths.clone(), Some((900.0, 200.0)));
    rt.frame(0.0);
    assert!(rt.state.files.over);
    assert!(rt.find("drop-target").is_some());
    rt.drop_files(paths.clone(), Some((900.0, 200.0)));
    rt.frame(0.0);
    assert_eq!(rt.state.files.incoming.len(), 2);
    assert_eq!(rt.state.files.incoming[0].0, "research");
    assert!(!rt.state.files.over);
    assert!(rt.find("drop-target").is_none());
    assert!(rt.find("drop-progress-toast").is_some());
    assert!(rt.find("import-placeholder").is_some());
    assert!(rt.elements().iter().any(|element| !element.exiting && element.text.as_deref() == Some("2 files")));
    // Finder may also offer text and a preview image: import the original file once.
    let png = [
        &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..],
        &[0, 0, 0, 2, 0, 0, 0, 3],
    ]
    .concat();
    let image = rune::ClipboardImage::from_png(png).unwrap();
    rt.paste_content(
        rune::ClipboardContent::new("report.PDF")
            .with_image(image.clone())
            .with_files([paths[0].clone()]),
    );
    rt.frame(0.0);
    assert_eq!(rt.state.files.incoming.len(), 3);
    assert!(matches!(
        rt.state.files.incoming[2].1,
        crate::file_imports::Input::File(_)
    ));
    rt.paste_content(rune::ClipboardContent::new("").with_image(image.clone()));
    rt.frame(0.0);
    assert_eq!(rt.state.files.incoming.len(), 4);
    assert!(matches!(
        rt.state.files.incoming[3].1,
        crate::file_imports::Input::Image(_)
    ));
    // A focused text field owns paste, including a clipboard that also carries a file.
    rt.update(|s, tx| crate::commands::Command::QuickSearch.run(s, tx));
    rt.frame(0.0);
    rt.paste_content(rune::ClipboardContent::new("search me").with_files(paths));
    rt.frame(0.0);
    assert_eq!(rt.state.quick.edit.text, "search me");
    assert_eq!(rt.state.files.incoming.len(), 4);
    rt.update(|s, tx| {
        s.close_quick_search();
        crate::commands::Command::Settings.run(s, tx);
    });
    rt.frame(0.0);
    rt.paste_content(rune::ClipboardContent::new("").with_image(image));
    rt.frame(0.0);
    assert_eq!(rt.state.files.incoming.len(), 4);
}

#[test]
fn unsupported_file_paste_reports_a_problem_without_saving_a_link() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.paste_content(
        rune::ClipboardContent::new("https://example.com")
            .with_files([std::path::PathBuf::from("/fixtures/archive.zip")]),
    );
    rt.frame(0.0);
    assert!(rt.state.files.incoming.is_empty());
    assert!(rt.state.import_feedback.rejection.as_ref().unwrap().1.contains("PDF"));
    assert!(!rt.state.capture.busy);
    assert!(rt.find("drop-rejection-toast").is_some());
}
