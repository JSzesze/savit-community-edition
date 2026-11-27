use super::popover_form as form;
use crate::{State, info::Change, theme::ResolvedTheme};
use rune::{El, ScrollSpec, col, el, icon, row, text, text_input};
use rune_kit::{
    ButtonVariant, IconButton, IconButtonVariant, Placement, Popover, Select, SelectAppearance,
};

pub(super) fn popover(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let kit = super::menu::kit(theme);
    let mut pickers = Vec::new();
    let has_document = state.selected_info_document().is_some();
    let appearance_open = state.info.appearance_open || !has_document;
    let label = if has_document {
        "Document info"
    } else {
        "Reading appearance"
    };
    let (glyph, help) = if has_document {
        (&super::icons::INFO, "Document info and reading appearance")
    } else {
        (&super::icons::READING, label)
    };
    let trigger = IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(label)
        .help(help)
        .on_press_tx(State::toggle_info)
        .build(&theme.kit)
        .hover_held(state.info.open)
        .no_window_drag()
        .key("info-toggle");
    let mut popover = Popover::new("document-info")
        .label(label)
        .trigger(trigger)
        .padding(form::PADDING)
        .open(state.info.open)
        .placement(Placement::BottomEnd)
        .on_close(|s: &mut State| {
            s.info.open = false;
            s.info.tag_open = false;
            s.info.workspace_open = false;
        });
    if state.info.open {
        let mut content = form::body();
        if has_document {
            content = content.child(super::segmented_picker::build(
                "info-section",
                "Document info sections",
                &["Details", "Appearance"],
                Some(usize::from(appearance_open)),
                theme,
                |s, section, _| {
                    s.info.appearance_open = section == 1;
                    s.info.tag_open = false;
                    s.info.workspace_open = false;
                },
            ));
        }
        let section = if appearance_open {
            super::reading_controls::build(state, theme)
        } else {
            build(state, theme, &mut pickers)
        };
        popover = popover.child(content.child(
            section
                .w(form::BODY_WIDTH)
                .max_h(440.0)
                .scroll(ScrollSpec { stick_bottom: false }),
        ));
    }
    let trigger = popover.build(&kit, overlays).no_window_drag();
    if state.info.open
        && let Some(surface) = overlays.last_mut()
    {
        *surface = std::mem::replace(surface, el())
            .key("info-surface")
            .modal_tx(true, move |s: &mut State, tx| {
                if tx.by_keys() && !appearance_open && s.info.title_dirty && s.info.busy.is_none() {
                    s.cancel_info_title(tx);
                } else {
                    s.info.open = false;
                    s.info.tag_open = false;
                    s.info.workspace_open = false;
                    tx.focus("info-toggle", tx.by_keys());
                }
                tx.instant();
            })
            .focus_return("info-toggle");
    }
    overlays.extend(pickers);
    trigger
}

fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let Some(document) = state.info_document() else {
        return col();
    };
    let kit = form::kit(theme);
    let busy = state.info.busy.is_some();
    let editing_title = state.info.title_dirty;
    let mut content = form::body().key("info-content").child(
        form::heading("Document info", theme)
            .key("info-heading")
            .role("heading")
            .focusable(true)
            .tab_index(-1)
            .autofocus()
            .no_focus_ring(),
    );
    let mut title_controls = col().w_full().min_w(0.0).gap(8.0).child(
        text_input(&state.info.title, kit.ty.ui)
            .single_line()
            .w_full()
            .min_w(0.0)
            .h(form::CONTROL_HEIGHT)
            .color(kit.c.text_base)
            .caret(kit.c.text_base, kit.selection())
            .clip_rounded(0.0)
            .no_focus_ring()
            .label("Document title")
            .description("Edit title. Return saves; Escape cancels.")
            .disabled(busy)
            .on_edit(|s: &mut State| &mut s.info.title)
            .on_input_change(State::info_title_changed)
            .on_submit(State::rename_from_info)
            .key("info-title"),
    );
    if editing_title {
        title_controls = title_controls.child(
            form::actions()
                .child(
                    form::button("Cancel")
                        .variant(ButtonVariant::Outline)
                        .disabled(busy)
                        .on_press_tx(State::cancel_info_title)
                        .build(&kit)
                        .key("info-title-cancel"),
                )
                .child(
                    form::button("Save")
                        .disabled(busy || state.info.title.text.trim().is_empty())
                        .on_press_tx(State::rename_from_info)
                        .build(&kit)
                        .key("info-title-save"),
                ),
        );
    }
    let title = form::field("Title", title_controls, &kit);
    content = content.child(title).child(form::divider(theme));

    {
        let tags_header = row()
            .w_full()
            .min_w(0.0)
            .center_y()
            .justify_between()
            .child(form::label("Tags", &kit))
            .child(super::info_tags::build(state, theme, overlays))
            .key("info-tags-header");
        let mut tags = col().w_full().min_w(0.0).gap(6.0).child(tags_header);
        if !state.info.tag_open && !document.tags.is_empty() {
            tags = tags.child(super::info_tags::chips(state, theme, form::BODY_WIDTH));
        }
        content = content.child(tags);
    }

    if !state.library.workspaces.is_empty() {
        let mut options: Vec<(String, String)> = Vec::new();
        for workspace in &state.library.workspaces {
            let mut name = workspace.name.clone();
            let mut suffix = 2;
            while options.iter().any(|(label, _)| *label == name) {
                name = format!("{} ({suffix})", workspace.name);
                suffix += 1;
            }
            options.push((name, workspace.id.clone()));
        }
        let names: Vec<_> = options.iter().map(|(name, _)| name.clone()).collect();
        let current = options
            .iter()
            .find(|(_, id)| Some(id) == document.workspace_id.as_ref())
            .map(|(name, _)| name.as_str());
        let picker = Select::new("info-workspace", &names)
            .label("Move to workspace")
            .appearance(SelectAppearance::Field)
            .width(form::BODY_WIDTH)
            .current(current)
            .open(state.info.workspace_open)
            .placement(Placement::BottomStart)
            .on_toggle(|s: &mut State| {
                if s.info.busy.is_none() && !s.info.title_dirty {
                    s.info.tag_open = false;
                    s.info.workspace_open = !s.info.workspace_open;
                }
            })
            .on_close(|s: &mut State| s.info.workspace_open = false)
            .on_choose(move |s: &mut State, name, tx| {
                s.info.workspace_open = false;
                if let Some((_, id)) = options.iter().find(|(label, _)| label == name)
                    && s.info_document().and_then(|d| d.workspace_id.as_ref()) != Some(id)
                {
                    s.save_info(Change::Workspace(id.clone()), tx);
                }
            })
            .disabled(busy || editing_title)
            .build(&kit, overlays);
        content = content
            .child(form::field("Workspace", picker, &kit))
            .child(form::divider(theme));
    }
    let mut properties = col().w_full().min_w(0.0).gap(8.0).child(
        form::property(
            "Type",
            form::value(document.document_type().label(), &kit),
            &kit,
        )
        .key("info-property-type"),
    );
    if let Some(date) = super::source::display_date(document.created_at) {
        properties = properties.child(
            form::property("Added", form::value(&date, &kit), &kit).key("info-property-added"),
        );
    }
    if let Some(url) = crate::menus::source_url(document) {
        let url = url.to_owned();
        let host = super::http_host(&url).unwrap_or_else(|| "Open original".into());
        let link = row()
            .min_w(0.0)
            .gap(6.0)
            .center_y()
            .role("link")
            .label(format!("Open {host}"))
            .help(&url)
            .focusable(true)
            .radius(theme.radius.sm)
            .hover(kit.c.hover)
            .press(kit.c.pressed)
            .on_press(move |_: &mut State| crate::client::open_link(&url))
            .child(
                text(host)
                    .font(kit.ty.ui)
                    .color(kit.c.text_base)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(icon(&super::icons::EXTERNAL, 12.0).color(kit.c.icon_muted))
            .key("info-original");
        properties =
            properties.child(form::property("Source", link, &kit).key("info-property-source"));
    }
    let availability = if let Some(import) = state.capture.imports.get(&document.id) {
        if import.error.is_some() {
            "Extraction failed"
        } else if import.loading() {
            "Extracting…"
        } else {
            availability(state, document)
        }
    } else {
        availability(state, document)
    };
    properties = properties.child(
        form::property("Offline", form::value(availability, &kit), &kit)
            .key("info-property-offline"),
    );
    content = content.child(properties);
    if let Some(original) = super::original_file::build(state, &document.id, theme) {
        content = content.child(form::divider(theme)).child(original);
    }
    if busy || state.info.saved || state.info.error.is_some() {
        content = content.child(
            text(if busy {
                "Saving…"
            } else if let Some(error) = &state.info.error {
                error
            } else {
                "Saved"
            })
            .font(theme.type_.small)
            .color(if state.info.error.is_some() {
                theme.colors.danger
            } else {
                theme.colors.muted
            })
            .wrap()
            .key("info-save-status")
            .role("status"),
        );
    }
    content
}

fn availability(state: &State, document: &crate::Document) -> &'static str {
    if state.reader.selected.as_ref() == Some(&document.id) && state.reader.source.is_some()
        || state
            .reader
            .sources
            .get(&document.id)
            .is_some_and(|(key, _)| *key == document.source_key)
    {
        "Available offline"
    } else if state.sync.offline {
        "Not downloaded · offline"
    } else if state.reader.fetching_source {
        "Downloading…"
    } else {
        "Not downloaded"
    }
}
