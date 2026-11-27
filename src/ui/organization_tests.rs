use super::*;
use crate::organization::Editor;
use rune::{Env, Key, KeyEvent, Mods, Runtime};
fn runtime(size: (f32, f32), dark: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::organization_scene(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt.frame(0.2);
    rt
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.frame(0.2);
}

#[test]
fn sidebar_toggle_preserves_reader_and_collection_scope() {
    let mut rt = runtime((780.0, 560.0), true);
    rt.set_titlebar_inset(rune::Chrome::DEFAULT.titlebar_inset());
    rt.frame(0.0);
    click(&mut rt, "collection-ideas");
    let selected = rt.state.reader.selected.clone();
    click(&mut rt, "navigation-toggle");
    assert!(rt.state.navigation_collapsed());
    assert!(rt.elements().iter().any(|item| {
        item.key.as_deref() == Some("collection-ideas")
            && item.help.as_deref() == Some("Ideas to revisit")
            && item.item_selected
    }));
    assert!(rt.find("library-sidebar").is_some());
    assert!(rt.find("sources-toggle").is_some());
    assert_eq!(rt.state.reader.selected, selected);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    let layout = rt.state.shell.settings();
    assert_eq!(layout.navigation_collapsed, Some(true));
    rt.update(|state, _| state.shell.restore(layout));
    rt.key(KeyEvent {
        key: Key::Command('b'),
        mods: Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        },
    });
    rt.frame(0.0);
    assert!(rt.find("collections-sidebar").is_some());
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert_eq!(rt.state.shell.settings().navigation_collapsed, Some(false));
}

#[test]
fn navigation_sidebar_animates_the_rail_and_toggle_in_both_directions() {
    for reduced in [false, true] {
        let mut rt = runtime((1120.0, 760.0), true);
        rt.set_titlebar_inset(68.0);
        rt.set_system_reduced_motion(reduced);
        click(&mut rt, "breadcrumb-gallery");
        rt.settle_all();
        rt.frame(0.0);

        let bounds = |rt: &Runtime<State>| {
            let rail = rt.presented("navigation-pane").unwrap().0;
            let gallery = rt.presented("gallery-shell").unwrap().0;
            let button = rt.presented("navigation-toggle").unwrap();
            let breadcrumb = rt.presented("breadcrumb-gallery").unwrap().0;
            assert!(
                (rail[2] - gallery[0]).abs() < 1.0,
                "the gallery follows the rail"
            );
            assert_eq!(button.1, 1.0, "the toggle stays visible during travel");
            assert!(
                button.0[0] >= 0.0 && button.0[0] + button.0[2] <= rail[2] && button.0[1] >= 44.0,
                "the toggle stays in the sidebar below the window controls"
            );
            assert!(
                (breadcrumb[0] - gallery[0] - crate::gallery::GRID_PAD).abs() < 1.0,
                "the breadcrumb moves with its header"
            );
            (rail[2], button.0[0])
        };
        let toggle = |rt: &mut Runtime<State>| {
            let (x, y) = rt.find("navigation-toggle").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
        };
        let expanded = bounds(&rt);
        toggle(&mut rt);
        let closing = bounds(&rt);
        rt.frame(0.5);
        let collapsed = bounds(&rt);
        assert!(collapsed.0 < expanded.0 && collapsed.1 > expanded.1);
        let y = |key| rt.presented(key).unwrap().0[1];
        assert!(y("trash-nav") > 600.0);
        assert!(y("trash-nav") < y("settings-toggle"));
        assert!(y("settings-toggle") < y("workspace-trigger"));

        toggle(&mut rt);
        let opening = bounds(&rt);
        if reduced {
            assert_eq!(closing, collapsed);
            assert_eq!(opening, expanded);
        } else {
            for (width, x) in [closing, opening] {
                assert!(
                    width > collapsed.0 && width < expanded.0,
                    "rail width {width}"
                );
                assert!(x > expanded.1 && x < collapsed.1, "toggle x {x}");
            }

            toggle(&mut rt);
            assert!(
                rt.state.navigation_collapsed(),
                "the moving toggle accepts a second click"
            );
            let (width, x) = bounds(&rt);
            assert!(width > collapsed.0 && width < expanded.0);
            assert!(x > expanded.1 && x < collapsed.1);
            toggle(&mut rt);
            assert!(!rt.state.navigation_collapsed());
        }
        rt.frame(0.5);
        assert_eq!(bounds(&rt), expanded);
    }
}

#[test]
fn sidebar_collections_stay_scoped_across_views_and_gallery_opens_the_editor() {
    let mut rt = runtime((780.0, 560.0), true);
    assert!(rt.find("collections-sidebar").is_some());
    click(&mut rt, "collection-edit-ideas");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::CollectionEdit(_))
    ));
    assert!(rt.state.library.collection.is_none());
    click(&mut rt, "organization-cancel");
    click(&mut rt, "breadcrumb-gallery");
    click(&mut rt, "collection-ideas");
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert!(rt.state.is_gallery());
    let elements = rt.elements();
    for (key, expected) in [
        ("gallery-scope-title", "Ideas to revisit"),
        ("gallery-source-count", "2 sources"),
        (
            "gallery-collection-rules",
            "Articles or Recordings · All tags (ideas)",
        ),
    ] {
        let element = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap();
        assert_eq!(element.text.as_deref(), Some(expected));
    }
    click(&mut rt, "gallery-collection-edit");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::CollectionEdit(_))
    ));
    click(&mut rt, "organization-cancel");
    click(&mut rt, "gallery-show-sources");
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    click(&mut rt, "collection-all");
    assert!(rt.state.library.collection.is_none());
    assert!(rt.state.is_gallery());
    click(&mut rt, "gallery-edit-collection-ideas");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::CollectionEdit(_))
    ));
    assert!(rt.state.library.collection.is_none());
    click(&mut rt, "organization-cancel");
    let search = rt.presented("gallery-search").unwrap().0;
    assert!(rt.find("gallery-scope-title").is_none());
    click(&mut rt, "gallery-collection-ideas");
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert!(rt.find("gallery-folders").is_none());
    assert!(rt.find("gallery-grid").is_some());
    assert_eq!(rt.presented("gallery-search").unwrap().0, search);
    click(&mut rt, "workspace-trigger");
    click(&mut rt, "workspace-picker-item4");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::WorkspaceCreate)
    ));
}

#[test]
fn gallery_folders_start_under_the_header_and_creation_is_in_the_header() {
    let mut rt = runtime((780.0, 560.0), false);
    rt.update(|s, _| s.library.collections.clear());
    click(&mut rt, "breadcrumb-gallery");
    assert!(rt.find("gallery-scope-title").is_none());
    assert!(rt.find("gallery-folders-heading").is_none());
    let folders = rt.presented("gallery-folders").unwrap().0;
    let first_card = rt.presented("gallery-collection-recordings").unwrap().0;
    let sources = rt.presented("gallery-sources-heading").unwrap().0;
    assert_eq!(folders[1], 44.0);
    assert_eq!(first_card[1], folders[1]);
    assert!(sources[1] >= folders[1] + folders[3]);
    let gallery = rt.presented("breadcrumb-gallery").unwrap().0;
    let add = rt.presented("gallery-add").unwrap().0;
    let search = rt.presented("gallery-search").unwrap().0;
    assert!(gallery[2] >= 55.0 && gallery[0] + gallery[2] <= search[0]);
    assert!(search[0] + search[2] <= add[0]);
    assert!(add[1] + add[3] <= first_card[1]);
    assert!(rt.find("collection-add").is_none());
    click(&mut rt, "gallery-add");
    click(&mut rt, "gallery-add-item0");
    assert!(rt.state.capture.open);
    assert!(rt.find("gallery-add-menu").is_none());
    rt.update(|s, _| s.close_capture());
    rt.frame(0.0);
    click(&mut rt, "gallery-add");
    click(&mut rt, "gallery-add-item1");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::CollectionCreate(ref workspace)) if workspace == "personal"
    ));
}

#[test]
fn library_filter_folders_open_the_same_workspace_scope_as_sidebar_rows() {
    let mut rt = runtime((1120.0, 850.0), false);
    rt.update(|s, _| {
        for (id, workspace, trashed_at) in [
            ("pdf-local", "personal", None),
            ("pdf-elsewhere", "research", None),
            ("pdf-trashed", "personal", Some(1)),
        ] {
            s.library.documents.push(crate::Document {
                id: id.into(),
                title: id.into(),
                kind: "text_document".into(),
                source_kind: Some("pdf".into()),
                workspace_id: Some(workspace.into()),
                trashed_at,
                ..Default::default()
            });
        }
    });
    rt.frame(0.0);
    assert!(rt.find("library-filter-pdfs").is_some());
    assert!(rt.find("library-filter-notes").is_none());
    click(&mut rt, "breadcrumb-gallery");
    assert!(rt.find("gallery-folders").is_some());
    assert!(
        rt.find("gallery-collection-pdfs/gallery-folder-artwork/gallery-collection-pocket")
            .is_some()
    );
    assert!(rt.find("gallery-edit-collection-pdfs").is_none());
    click(&mut rt, "gallery-collection-pdfs");
    assert_eq!(rt.state.library.filter.unwrap().label, "PDFs");
    assert!(rt.state.can_go_back_to_collections());
    assert!(rt.find("gallery-folders").is_none());
    assert!(rt.find("gallery-collection-edit").is_none());
    assert_eq!(
        rt.state
            .matching_documents()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["pdf-local"],
    );
    click(&mut rt, "breadcrumb-gallery");
    assert!(rt.state.library.filter.is_none());
    assert!(rt.find("gallery-collection-pdfs").is_some());

    click(&mut rt, "library-filter-pdfs");
    assert_eq!(rt.state.library.filter.unwrap().label, "PDFs");
    click(&mut rt, "gallery-show-sources");
    assert!(!rt.state.is_gallery());
    assert_eq!(rt.state.library.filter.unwrap().label, "PDFs");
    assert!(rt.find("doc-pdf-local").is_some());
    assert!(rt.find("doc-pdf-elsewhere").is_none());
    click(&mut rt, "collection-all");
    assert!(rt.state.library.filter.is_none());
}

#[test]
fn gallery_folders_show_matching_sources_and_lift_the_preview_without_moving_the_card() {
    let mut rt = runtime((780.0, 560.0), false);
    rt.update(|s, _| {
        let mut trashed = s.library.documents[0].clone();
        trashed.id = "trashed-preview".into();
        trashed.trashed_at = Some(1);
        let mut outside = s.library.documents[0].clone();
        outside.id = "outside-preview".into();
        outside.workspace_id = Some("research".into());
        s.library.documents.extend([trashed, outside]);
    });
    click(&mut rt, "breadcrumb-gallery");

    let folder_key = "gallery-collection-ideas";
    let folder = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(folder_key))
        .unwrap();
    assert_eq!(
        folder.label.as_deref(),
        Some("Ideas to revisit · 2 sources")
    );
    let paper = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|element| {
                element.path.starts_with(&folder.path)
                    && element.key.as_deref() == Some("collection-paper-one")
            })
            .unwrap()
            .rect
    };
    let initial = paper(&rt);
    assert!(
        rt.find("collection-paper-one/gallery-folder-source-card")
            .is_some()
    );
    assert!(rt.find("collection-paper-three").is_some());
    assert!(rt.find("collection-paper-trashed-preview").is_none());
    assert!(rt.find("collection-paper-outside-preview").is_none());

    let (x, y) = rt.find(folder_key).unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.frame(0.6);
    assert!(paper(&rt)[1] < initial[1] - 10.0);
    assert_eq!(rt.presented(folder_key).unwrap().0, folder.rect);
    click(&mut rt, folder_key);
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert_eq!(rt.state.matching_documents().count(), 2);
}

#[test]
fn a_long_collection_sidebar_scrolls_without_moving_the_workspace_picker() {
    let mut rt = runtime((780.0, 560.0), true);
    rt.update(|s, _| {
        s.library
            .collections
            .extend((0..30).map(|i| crate::collections::Collection {
                id: format!("item-{i}"),
                name: format!("Z Collection {i:02}"),
                workspace_id: "personal".into(),
                ..Default::default()
            }));
    });
    rt.frame(0.0);
    let picker = rt.find("workspace-trigger").unwrap();
    let visible_height = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .visible[3]
    };
    assert_eq!(visible_height(&rt, "collection-item-29"), 0.0);
    rt.update(|_, tx| tx.scroll_to_instant("collections-scroll", 0.0, 2_000.0));
    rt.frame(0.0);
    assert!(visible_height(&rt, "collection-item-29") > 24.0);
    assert_eq!(rt.find("workspace-trigger"), Some(picker));
    click(&mut rt, "collection-item-29");
    assert_eq!(rt.state.library.collection.as_deref(), Some("item-29"));
    click(&mut rt, "workspace-trigger");
    click(&mut rt, "workspace-picker-item2");
    assert_eq!(rt.state.library.workspace.as_deref(), Some("research"));
    assert!(rt.find("collection-item-29").is_none());
    assert!(rt.find("collection-all").is_some());
}

#[test]
fn workspace_editor_previews_and_saves_name_color_and_icon_without_changing_scope() {
    let mut rt = runtime((780.0, 560.0), true);
    click(&mut rt, "collection-ideas");
    let selected = rt.state.reader.selected.clone();
    click(&mut rt, "workspace-trigger");
    click(&mut rt, "workspace-picker-item5");
    assert_eq!(rt.state.organization.name.text, "Personal");
    assert_eq!(rt.state.organization.workspace_color.text, "#3b82f6");
    assert_eq!(
        rt.state.organization.workspace_icon.as_deref(),
        Some("folder")
    );
    click(&mut rt, "workspace-color-green");
    click(&mut rt, "workspace-icon-book-open");
    assert_eq!(rt.state.organization.workspace_color.text, "#22c55e");
    assert_eq!(
        rt.state.organization.workspace_icon.as_deref(),
        Some("book-open")
    );
    assert_eq!(
        rt.state.library.workspaces[0].icon.as_deref(),
        Some("folder")
    );
    rt.update(|s, tx| {
        s.organization.name = rune::TextEdit::new("Studio");
        s.organization.workspace_color = rune::TextEdit::new("#invalid");
        s.submit_organization(tx);
    });
    rt.frame(0.0);
    assert!(!rt.state.organization.can_submit());
    assert_eq!(rt.state.library.workspaces[0].name, "Personal");
    rt.update(|s, _| s.organization.workspace_color = rune::TextEdit::new("#5265a4"));
    rt.frame(0.0);
    click(&mut rt, "organization-save");
    assert!(rt.state.organization.editor.is_none());
    let workspace = &rt.state.library.workspaces[0];
    assert_eq!(workspace.name, "Studio");
    assert_eq!(workspace.color.as_deref(), Some("#5265a4"));
    assert_eq!(workspace.icon.as_deref(), Some("book-open"));
    assert_eq!(rt.state.library.workspace.as_deref(), Some("personal"));
    assert_eq!(rt.state.library.collection.as_deref(), Some("ideas"));
    assert_eq!(rt.state.reader.selected, selected);
}

#[test]
fn collection_crud_updates_native_navigation_and_query_membership_without_editing_tags() {
    let mut rt = runtime((1120.0, 760.0), false);
    click(&mut rt, "gallery-add");
    click(&mut rt, "gallery-add-item1");
    rt.update(|s, _| {
        s.organization.name = rune::TextEdit::new("Reading research");
        s.organization.tags = rune::TextEdit::new("ideas, reading");
    });
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "organization-save");
    let id = rt.state.library.collection.clone().unwrap();
    let workspace = rt
        .state
        .library
        .workspaces
        .iter()
        .find(|w| Some(&w.id) == rt.state.library.workspace.as_ref())
        .unwrap()
        .clone();
    rt.update(|s, tx| s.edit_organization(Editor::WorkspaceEdit(workspace), tx));
    rt.frame(0.0);
    rt.frame(0.2);
    rt.update(|s, _| s.organization.name = rune::TextEdit::new("Renamed personal"));
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "organization-save");
    assert_eq!(
        rt.state.library.collection.as_ref(),
        Some(&id),
        "Renaming a workspace keeps the active query and reading context"
    );
    assert_eq!(
        rt.state
            .matching_documents()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );
    click(&mut rt, &format!("collection-edit-{id}"));
    rt.update(|s, _| s.organization.name = rune::TextEdit::new("Any ideas"));
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "query-any");
    click(&mut rt, "organization-save");
    assert_eq!(rt.state.matching_documents().count(), 2);
    assert_eq!(
        rt.state.library.active_collection().unwrap().name,
        "Any ideas"
    );
    click(&mut rt, &format!("collection-edit-{id}"));
    click(&mut rt, "organization-delete");
    assert!(matches!(
        rt.state.organization.editor,
        Some(Editor::CollectionDelete(_))
    ));
    click(&mut rt, "organization-save");
    assert!(rt.state.library.collection.is_none());
    assert!(!rt.state.library.collections.iter().any(|c| c.id == id));
    assert_eq!(rt.state.library.documents[0].tags, ["Ideas", "Reading"]);
    assert_eq!(rt.state.library.documents.len(), 4);
}

#[test]
fn website_collections_save_links_as_domains_and_keep_workspace_scope() {
    let mut rt = runtime((780.0, 560.0), true);
    rt.update(|s, _| {
        s.library.documents[0].source_url = Some("https://writer.medium.com/story".into());
        s.library.documents[1].source_url = Some("https://medium.com/other-workspace".into());
        s.library.documents[2].source_url = Some("https://notmedium.com/story".into());
    });
    rt.frame(0.0);
    click(&mut rt, "breadcrumb-gallery");
    click(&mut rt, "gallery-add");
    click(&mut rt, "gallery-add-item1");
    click(&mut rt, "organization-name");
    rt.paste("Medium");
    rt.frame(0.0);
    click(&mut rt, "organization-website");
    rt.paste("https://www.Medium.com/story");
    rt.frame(0.0);
    assert_eq!(
        rt.state.organization.query().source_domain.as_deref(),
        Some("medium.com")
    );
    click(&mut rt, "organization-save");
    assert_eq!(
        rt.state
            .matching_documents()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );

    assert!(rt.find("gallery-doc-one").is_some());
    assert!(rt.find("gallery-doc-three").is_none());
    click(&mut rt, "gallery-collection-edit");
    assert_eq!(rt.state.organization.website.text, "medium.com");
    rt.update(|s, _| s.organization.website = rune::TextEdit::new("not a website"));
    rt.frame(0.0);
    assert!(!rt.state.organization.can_submit());
    rt.update(|s, _| s.organization.website = rune::TextEdit::new("example.org"));
    rt.frame(0.0);
    click(&mut rt, "organization-save");
    assert!(rt.find("gallery-empty").is_some());
    assert!(rt.find("gallery-empty-action").is_none());
    click(&mut rt, "gallery-collection-edit");
    rt.update(|s, _| s.organization.website = rune::TextEdit::default());
    rt.frame(0.0);
    click(&mut rt, "organization-save");
    assert_eq!(rt.state.matching_documents().count(), 2);
}
#[test]
fn workspace_crud_preserves_sources_and_clears_deleted_scope() {
    let mut rt = runtime((1120.0, 760.0), true);
    rt.update(|s, tx| s.edit_organization(Editor::WorkspaceCreate, tx));
    rt.frame(0.0);
    rt.frame(0.2);
    rt.update(|s, _| s.organization.name = rune::TextEdit::new("Team"));
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "organization-save");
    let id = rt.state.library.workspace.clone().unwrap();
    let workspace = rt
        .state
        .library
        .workspaces
        .iter()
        .find(|w| w.id == id)
        .unwrap()
        .clone();
    rt.update(|s, tx| s.edit_organization(Editor::WorkspaceEdit(workspace), tx));
    rt.frame(0.0);
    rt.frame(0.2);
    rt.update(|s, _| s.organization.name = rune::TextEdit::new("Renamed team"));
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "organization-save");
    let workspace = rt
        .state
        .library
        .workspaces
        .iter()
        .find(|w| w.id == id)
        .unwrap()
        .clone();
    assert_eq!(workspace.name, "Renamed team");
    rt.update(|s, tx| s.edit_organization(Editor::WorkspaceDelete(workspace), tx));
    rt.frame(0.0);
    rt.frame(0.2);
    click(&mut rt, "organization-save");
    assert_eq!(rt.state.library.workspace.as_deref(), Some("personal"));
    assert!(!rt.state.library.workspaces.iter().any(|w| w.id == id));
    assert_eq!(rt.state.library.documents.len(), 4);
}
#[test]
fn compact_layout_keeps_query_crud_accessible_and_escape_retains_a_busy_write() {
    for dark in [false, true] {
        let mut rt = runtime((780.0, 560.0), dark);
        assert!(rt.find("collections-sidebar").is_some());
        let collection = rt.state.library.collections[0].clone();
        rt.update(|s, tx| s.edit_organization(Editor::CollectionEdit(collection), tx));
        rt.frame(0.0);
        rt.frame(0.2);
        for key in [
            "organization-name",
            "organization-tags",
            "organization-website",
            "query-type-web_article",
            "query-any",
            "organization-save",
            "organization-delete",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        rt.update(|s, _| s.organization.busy = true);
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert!(rt.state.organization.editor.is_some());
        rt.update(|s, _| s.organization.busy = false);
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        rt.frame(0.2);
        assert!(rt.state.organization.editor.is_none());
    }
}
