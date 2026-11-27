use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn scene(dark: bool, size: (f32, f32)) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt
}
fn click(rt: &mut Runtime<State>, target: &str) {
    let (x, y) = rt
        .find(target)
        .unwrap_or_else(|| panic!("missing {target}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(0.0);
}
fn poll(rt: &mut Runtime<State>) {
    rt.update(|s, tx| {
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
}

#[test]
fn info_is_an_anchored_dialog_and_preserves_reader_geometry_in_both_themes() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut rt = scene(dark, size);
            let source = rt.state.reader.source.clone();
            let before = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("source-title"))
                .unwrap()
                .rect;
            click(&mut rt, "info-toggle");
            assert!(rt.state.info.open);
            assert!(rt.find("info-title").is_some());
            assert!(rt.find("info-rename").is_none());
            let after = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("source-title"))
                .unwrap()
                .rect;
            assert_eq!(before, after);
            assert_eq!(rt.state.reader.source, source);
            let panel = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("info-surface"))
                .unwrap();
            let [x, y, w, h] = panel.rect;
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= size.0 + 0.5 && y + h <= size.1 + 0.5,
                "{:?}",
                panel.rect
            );
            key(&mut rt, Key::Escape);
            assert!(!rt.state.info.open);
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("info-toggle") && e.focused)
            );
        }
    }
}

#[test]
fn switching_info_sections_keeps_the_title_draft() {
    let mut rt = scene(true, (780.0, 560.0));
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-title");
    key(&mut rt, Key::Text(" edited".into()));
    let draft = rt.state.info.title.text.clone();
    assert!(rt.state.info.title_dirty);

    click(&mut rt, "info-section-seg-1");
    assert!(rt.find("reading-controls").is_some());
    assert!(rt.find("info-title").is_none());
    click(&mut rt, "info-section-seg-0");
    assert!(rt.find("info-title-save").is_some());
    assert_eq!(rt.state.info.title.text, draft);

    click(&mut rt, "info-section-seg-1");
    key(&mut rt, Key::Escape);
    assert!(!rt.state.info.open);
    assert!(rt.state.info.title_dirty);
    click(&mut rt, "info-toggle");
    assert!(rt.find("info-title-save").is_some());
    assert_eq!(rt.state.info.title.text, draft);
}

#[test]
fn explicit_rename_and_tag_edits_apply_only_after_acknowledgement() {
    let mut rt = scene(true, (1120.0, 760.0));
    let body = rt.state.reader.source.clone();
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-title");
    rt.update(|s, tx| {
        s.info.title = rune::TextEdit::new("My renamed source");
        s.info_title_changed(tx);
        tx.focus("info-title", true);
    });
    rt.frame(0.0);
    key(&mut rt, Key::Enter);
    assert!(rt.state.info.busy.is_some());
    assert_ne!(rt.state.library.documents[0].title, "My renamed source");
    poll(&mut rt);
    assert_eq!(rt.state.info_document().unwrap().title, "My renamed source");
    assert_eq!(rt.state.reader.source, body);
    assert!(rt.state.info.saved);
    click(&mut rt, "info-tag-add");
    rt.update(|s, tx| {
        s.info.tag = rune::TextEdit::new("Ideas");
        tx.focus("info-tag-search", true);
    });
    rt.frame(0.0);
    key(&mut rt, Key::Enter);
    poll(&mut rt);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.info_document().unwrap().tags, ["Ideas"]);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| { e.key.as_deref() == Some("info-tags-surface") }),
        "Escape must remove the tag modal immediately"
    );
    click(&mut rt, "info-tag-0");
    assert!(rt.state.info.busy.is_some());
    assert_eq!(
        rt.state.info_document().unwrap().tags,
        ["Ideas"],
        "Chip removal waits for its acknowledgement"
    );
    poll(&mut rt);
    assert!(rt.state.info_document().unwrap().tags.is_empty());
}

#[test]
fn save_failure_retains_the_draft_and_selection_changes_dismiss_info() {
    let mut rt = scene(false, (1120.0, 760.0));
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-title");
    rt.update(|s, tx| {
        s.info.title = rune::TextEdit::new("Unsaved draft");
        s.info_title_changed(tx);
        s.info.busy = Some("one".into());
        s.worker().send(crate::Event::InfoFailed(
            "one".into(),
            crate::ApiError::Network,
        ));
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.info.title.text, "Unsaved draft");
    assert!(rt.state.info.title_dirty);
    assert!(rt.state.info.error.as_ref().unwrap().contains("offline"));
    rt.update(|s, _| s.select("two".into()));
    rt.frame(0.0);
    assert!(!rt.state.info.open);
    click(&mut rt, "info-toggle");
    assert_eq!(rt.state.info.document.as_deref(), Some("two"));
    assert_ne!(rt.state.info.title.text, "Unsaved draft");
}

#[test]
fn moving_workspaces_updates_scope_without_losing_the_document_from_the_library() {
    let mut rt = scene(true, (1120.0, 760.0));
    rt.update(|s, tx| s.switch_workspace(Some("personal".into()), tx));
    rt.frame(0.0);
    click(&mut rt, "info-toggle");
    rt.update(|s, tx| s.save_info(crate::info::Change::Workspace("research".into()), tx));
    poll(&mut rt);
    assert_eq!(
        rt.state
            .library
            .documents
            .iter()
            .find(|d| d.id == "one")
            .unwrap()
            .workspace_id
            .as_deref(),
        Some("research")
    );
    assert_eq!(rt.state.library.workspace.as_deref(), Some("personal"));
    assert_ne!(rt.state.reader.selected.as_deref(), Some("one"));
    assert!(!rt.state.info.open);
}

#[test]
fn an_old_manifest_cannot_revert_acknowledged_properties_or_a_draft() {
    let mut rt = scene(true, (1120.0, 760.0));
    let old = rt.state.library.documents.clone();
    click(&mut rt, "info-toggle");
    rt.update(|s, tx| s.save_info(crate::info::Change::Title("New name".into()), tx));
    poll(&mut rt);
    click(&mut rt, "info-title");
    rt.update(|s, tx| {
        s.info.title = rune::TextEdit::new("Draft in progress");
        s.info_title_changed(tx);
        s.worker()
            .send(crate::Event::Update(crate::sync::Update::Documents(old)));
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.info_document().unwrap().title, "New name");
    assert_eq!(rt.state.info.title.text, "Draft in progress");
    assert!(rt.state.info.title_dirty);
}

#[test]
fn escape_cancels_rename_before_closing_and_tab_stays_inside_info() {
    let mut rt = scene(true, (1120.0, 760.0));
    click(&mut rt, "info-toggle");
    for _ in 0..15 {
        key(&mut rt, Key::Tab);
        assert!(
            rt.elements()
                .iter()
                .filter(|e| e.focused)
                .all(|e| e.path.contains("info-surface")),
            "focus must stay in Info"
        );
    }
    click(&mut rt, "info-title");
    rt.update(|s, tx| {
        s.info.title = rune::TextEdit::new("Cancelled");
        s.info_title_changed(tx);
    });
    rt.frame(0.0);
    key(&mut rt, Key::Escape);
    assert!(rt.state.info.open, "first Escape cancels rename");
    assert!(!rt.state.info.title_dirty);
    assert_ne!(rt.state.info_document().unwrap().title, "Cancelled");
    key(&mut rt, Key::Escape);
    assert!(!rt.state.info.open);
}

#[test]
fn long_titles_fields_and_buttons_share_the_popover_insets_without_overflow() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut rt = scene(dark, size);
            rt.update(|s, _| {
                s.library.documents[0].title =
                    "A very long title that must stay within the popover ".repeat(8);
                s.library.workspaces[0].name = "Workspace with a long descriptive name".repeat(4);
            });
            rt.frame(0.0);
            click(&mut rt, "info-toggle");
            click(&mut rt, "info-title");
            key(&mut rt, Key::Text(" edited".into()));
            let elements = rt.elements();
            let panel = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("info-surface"))
                .unwrap()
                .rect;
            let left = panel[0] + super::popover_form::PADDING;
            let right = panel[0] + panel[2] - super::popover_form::PADDING;
            for key in [
                "info-title",
                "info-title-save",
                "info-title-cancel",
                "info-tag-add",
                "info-workspace-trigger",
            ] {
                let rect = elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect;
                assert!(
                    rect[0] >= left - 0.5 && rect[0] + rect[2] <= right + 0.5,
                    "{key} overflows inset: {rect:?}, panel {panel:?}"
                );
                assert!(
                    (rect[3]
                        - if matches!(key, "info-title" | "info-workspace-trigger") {
                            super::popover_form::CONTROL_HEIGHT
                        } else {
                            // Shared Rune Kit Regular push buttons use the
                            // native 24pt size; fields keep their 28pt height.
                            24.0
                        })
                    .abs()
                        < 0.5,
                    "{key} has inconsistent height: {rect:?}"
                );
            }
            let title = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("info-title"))
                .unwrap()
                .rect;
            let workspace = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("info-workspace-trigger"))
                .unwrap()
                .rect;
            assert!((title[0] - workspace[0]).abs() < 0.5);
            assert!((title[2] - workspace[2]).abs() < 0.5);
            assert_eq!(
                rt.state.info.title.text.len(),
                rt.state.info_document().unwrap().title.len() + 7,
                "sizing must not truncate the draft"
            );
        }
    }
}

#[test]
fn clicking_the_title_edits_in_place_without_a_rename_mode_or_field_swap() {
    let mut rt = scene(true, (1120.0, 760.0));
    click(&mut rt, "info-toggle");
    let rect = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("info-title"))
            .unwrap()
            .rect
    };
    let before = rect(&rt);
    let original = rt.state.info.title.text.clone();
    assert!(rt.find("info-title-save").is_none());
    assert!(rt.find("info-rename").is_none());
    click(&mut rt, "info-title");
    assert_eq!(
        before,
        rect(&rt),
        "clicking must not replace the title or change its geometry"
    );
    key(&mut rt, Key::Text(" edited".into()));
    assert!(rt.state.info.title_dirty);
    assert_ne!(rt.state.info.title.text, original);
    assert_eq!(rt.state.info_document().unwrap().title, original);
    assert_eq!(
        before,
        rect(&rt),
        "typing keeps the same editor and title position"
    );
    assert!(rt.find("info-title-save").is_some());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.info.title.text, original);
    assert!(!rt.state.info.title_dirty);
    assert_eq!(before, rect(&rt));
}

#[test]
fn info_opens_without_a_caret_and_clicking_elsewhere_releases_the_title() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1120.0, 760.0));
        click(&mut rt, "info-toggle");
        assert!(
            !rt.state.info.title.focused,
            "opening Info must not focus its title editor"
        );
        assert!(!rt.state.info.tag.focused);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("info-heading") && e.focused)
        );
        key(&mut rt, Key::Tab);
        assert!(
            rt.state.info.title.focused,
            "Tab should still reach the title"
        );
        key(&mut rt, Key::Text(" draft".into()));
        let draft = rt.state.info.title.text.clone();
        click(&mut rt, "info-property-type");
        assert!(
            !rt.state.info.title.focused,
            "clicking a non-editable row must release the caret"
        );
        assert_eq!(rt.state.info.title.text, draft, "blur preserves the draft");
        assert!(rt.state.info.title_dirty);
        click(&mut rt, "info-title");
        assert!(
            rt.state.info.title.focused,
            "a deliberate click starts editing again"
        );
        click(&mut rt, "info-title-cancel");
        assert!(!rt.state.info.title.focused, "Cancel should finish editing");
        assert!(!rt.state.info.title_dirty);
        key(&mut rt, Key::Escape);
        click(&mut rt, "info-toggle");
        assert!(
            !rt.state.info.title.focused,
            "reopening Info must not restore the title caret"
        );
    }
}

#[test]
fn saving_a_title_finishes_editing_without_returning_the_caret() {
    let mut rt = scene(true, (1120.0, 760.0));
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-title");
    key(&mut rt, Key::Text(" revised".into()));
    key(&mut rt, Key::Enter);
    poll(&mut rt);
    assert!(rt.state.info.saved);
    assert!(!rt.state.info.title.focused);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("info-heading") && e.focused)
    );
}

#[test]
fn add_opens_searchable_multiselect_and_keeps_it_open_as_chips_populate() {
    let mut rt = scene(true, (1120.0, 760.0));
    rt.update(|s, _| {
        s.info
            .tag_catalog
            .insert("personal".into(), vec!["Ideas".into(), "Reading".into()]);
        s.info
            .tag_catalog
            .insert("research".into(), vec!["Private work tag".into()]);
    });
    rt.frame(0.0);
    click(&mut rt, "info-toggle");
    assert!(rt.find("info-tag-input").is_none());
    click(&mut rt, "info-tag-add");
    assert!(rt.state.info.tag_open);
    assert!(rt.state.info.tag.focused);
    assert!(
        rt.state
            .info_tag_choices()
            .iter()
            .all(|c| c.name != "Private work tag")
    );
    click(&mut rt, "info-tag-option-0");
    poll(&mut rt);
    assert_eq!(rt.state.info_document().unwrap().tags, ["Ideas"]);
    assert!(rt.state.info.tag_open);
    assert!(rt.find("info-tag-0").is_some());
    assert!(rt.state.info_tag_choices()[0].selected);
    click(&mut rt, "info-tag-option-1");
    poll(&mut rt);
    assert_eq!(rt.state.info_document().unwrap().tags, ["Ideas", "Reading"]);
    click(&mut rt, "info-tag-option-0");
    poll(&mut rt);
    assert_eq!(rt.state.info_document().unwrap().tags, ["Reading"]);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.info.tag_open);
    assert!(rt.state.info.open, "Escape closes only the tag selector");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("info-tag-add") && e.focused)
    );
}

#[test]
fn tag_selector_and_add_stay_fixed_when_selected_chips_wrap() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut rt = scene(dark, size);
            rt.update(|s, _| {
                s.info.tag_catalog.insert(
                    "personal".into(),
                    [
                        "Article research",
                        "Book highlights",
                        "Conversation notes",
                        "Design inspiration",
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                );
            });
            rt.frame(0.0);
            click(&mut rt, "info-toggle");
            click(&mut rt, "info-tag-add");
            let rect = |rt: &Runtime<State>, target: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(target))
                    .unwrap()
                    .rect
            };
            let add = rect(&rt, "info-tag-add");
            let selector = rect(&rt, "info-tags-surface");
            let search = rect(&rt, "info-tag-search");
            let results = rect(&rt, "info-tag-results");
            for index in 0..4 {
                click(&mut rt, &format!("info-tag-option-{index}"));
                poll(&mut rt);
                assert_eq!(rect(&rt, "info-tag-add"), add, "Add moved after selection");
                assert_eq!(
                    rect(&rt, "info-tags-surface"),
                    selector,
                    "Selector moved after selection"
                );
                assert_eq!(
                    rect(&rt, "info-tag-search"),
                    search,
                    "Search moved after selection"
                );
                assert_eq!(
                    rect(&rt, "info-tag-results"),
                    results,
                    "Results moved after selection"
                );
                let chips = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("info-tag-chips") && !e.exiting)
                    .unwrap();
                assert!(
                    chips.path.contains("info-tags-surface/"),
                    "Selected chips belong inside the picker, above its options"
                );
                assert!(
                    !chips.path.contains("info-content/"),
                    "An open picker must not leave duplicate chips behind it"
                );
                let selected = rect(&rt, "info-tag-selected-scroll");
                assert!(selected[1] + selected[3] <= search[1] + 0.5);
                assert!(selected[1] >= selector[1]);
            }
            assert_eq!(rt.state.info_document().unwrap().tags.len(), 4);
            assert!(rect(&rt, "info-tag-chips")[3] > 24.0, "Chips should wrap");
            let last = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("info-tag-3") && !e.exiting)
                .unwrap();
            assert!(
                last.visible[3] > 20.0,
                "The newly selected tag stays visible at the top of the picker"
            );
            key(&mut rt, Key::Escape);
            let chips = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("info-tag-chips") && !e.exiting)
                .unwrap();
            assert!(
                chips.path.contains("info-content/"),
                "Closed Info shows the selected tags in its field"
            );
        }
    }
}

#[test]
fn removing_a_selected_chip_inside_the_picker_keeps_search_focus_and_query() {
    for dark in [false, true] {
        let mut rt = scene(dark, (780.0, 560.0));
        rt.update(|s, _| {
            s.info
                .tag_catalog
                .insert("personal".into(), vec!["Ideas".into(), "Reading".into()]);
        });
        rt.frame(0.0);
        click(&mut rt, "info-toggle");
        click(&mut rt, "info-tag-add");
        key(&mut rt, Key::Text("read".into()));
        key(&mut rt, Key::Enter);
        poll(&mut rt);
        assert_eq!(rt.state.info_document().unwrap().tags, ["Reading"]);
        assert_eq!(rt.state.info.tag.text, "read");
        assert!(rt.state.info.tag.focused);
        click(&mut rt, "info-tag-0");
        poll(&mut rt);
        assert!(rt.state.info_document().unwrap().tags.is_empty());
        assert!(rt.state.info.tag_open);
        assert_eq!(rt.state.info.tag.text, "read");
        assert!(
            rt.state.info.tag.focused,
            "Removing a chip keeps the current tag search active"
        );
        assert!(rt.find("info-tag-selection-empty").is_some());
        key(&mut rt, Key::Enter);
        poll(&mut rt);
        assert_eq!(rt.state.info_document().unwrap().tags, ["Reading"]);
        key(&mut rt, Key::Escape);
        assert!(!rt.state.info.tag_open);
        assert!(rt.state.info.open);
    }
}

#[test]
fn tag_selector_filters_creates_and_retains_the_query_on_a_save_error() {
    let mut rt = scene(false, (780.0, 560.0));
    rt.update(|s, _| {
        s.info
            .tag_catalog
            .insert("personal".into(), vec!["Ideas".into(), "Reading".into()]);
    });
    rt.frame(0.0);
    click(&mut rt, "info-toggle");
    click(&mut rt, "info-tag-add");
    key(&mut rt, Key::Text("read".into()));
    assert_eq!(rt.state.info_tag_choices()[0].name, "Reading");
    key(&mut rt, Key::Enter);
    poll(&mut rt);
    assert_eq!(rt.state.info_document().unwrap().tags, ["Reading"]);
    assert_eq!(rt.state.info.tag.text, "read");
    rt.update(|s, tx| {
        s.info.tag = rune::TextEdit::new("New topic");
        s.info.tag_active = 0;
        tx.focus("info-tag-search", true);
    });
    rt.frame(0.0);
    assert!(rt.state.info_tag_choices()[0].create);
    key(&mut rt, Key::Enter);
    poll(&mut rt);
    assert_eq!(
        rt.state.info_document().unwrap().tags,
        ["Reading", "New topic"]
    );
    assert!(rt.state.info.tag_open);
    assert!(rt.state.info.tag.text.is_empty());
    rt.update(|s, tx| {
        s.info.tag = rune::TextEdit::new("Keep query");
        s.info.busy = Some("one".into());
        s.worker().send(crate::Event::InfoFailed(
            "one".into(),
            crate::ApiError::Network,
        ));
        crate::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.info.tag.text, "Keep query");
    assert!(rt.state.info.tag_open);
    assert!(rt.find("info-tag-error").is_some());
    let panel = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("info-tags-surface"))
        .unwrap()
        .rect;
    assert!(
        panel[0] >= 0.0
            && panel[1] >= 0.0
            && panel[0] + panel[2] <= 780.5
            && panel[1] + panel[3] <= 560.5,
        "{panel:?}"
    );
}

#[test]
fn original_file_controls_use_real_info_panel_and_keep_reader_stable(){
 for dark in [false,true]{
    let mut rt=scene(dark,(1120.0,760.0));
    rt.update(|s,_|{
      let id=s.reader.selected.clone().unwrap();
      let revision=s.library.documents.iter().find(|d|d.id==id).unwrap().sidecar_revision.clone();
      s.original_snapshots(vec![crate::originals::Snapshot{file:crate::client::OriginalFile{document_id:id,id:"original-fixture".into(),version:"a".repeat(64),file_name:"Report.pdf".into(),mime_type:"application/pdf".into(),size:Some(2000),sha256:None},revision,sequence:0,pinned:false,local_path:None,preview_path:None}]);
    });rt.frame(0.0);
    let source=rt.state.reader.source.clone();click(&mut rt,"info-toggle");
    assert!(rt.find("original-file").is_some());assert!(rt.find("original-open").is_some());
    click(&mut rt,"original-pin");assert!(rt.state.originals.entries.values().next().unwrap().snapshot.pinned);
    assert_eq!(rt.state.reader.source,source);
    key(&mut rt,Key::Escape);assert!(!rt.state.info.open);
 }
}
