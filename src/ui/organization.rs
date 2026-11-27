use crate::{State, organization::Editor, theme::ResolvedTheme};
use rune::{Color, El, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Placement, Select, TextInput};

pub(super) fn new_collection(state: &mut State, tx: &mut rune::Tx) {
    if let Some(workspace) = state.library.workspace.clone().or_else(|| {
        state
            .library
            .workspaces
            .iter()
            .min_by_key(|w| !w.is_default)
            .map(|w| w.id.clone())
    }) {
        state.edit_organization(Editor::CollectionCreate(workspace), tx);
    }
}

fn workspace_fields(
    state: &State,
    workspace: &crate::client::Workspace,
    name: El,
    theme: &ResolvedTheme,
) -> El {
    let draft = &state.organization;
    let invalid_color = !draft.workspace_color_valid(workspace);
    let preview = crate::client::Workspace {
        icon: draft.workspace_icon.clone(),
        ..workspace.clone()
    };
    let field_label = |label| text(label).font(theme.type_.label).color(theme.colors.text);
    let mut colors = row()
        .gap(4.0)
        .role("radiogroup")
        .label("Preset colors")
        .focus_group();
    for (id, label, hex) in [
        ("red", "Red", "#ef4444"),
        ("orange", "Orange", "#f97316"),
        ("gold", "Gold", "#eab308"),
        ("green", "Green", "#22c55e"),
        ("teal", "Teal", "#14b8a6"),
        ("blue", "Blue", "#3b82f6"),
        ("purple", "Purple", "#a855f7"),
        ("pink", "Pink", "#ec4899"),
    ] {
        let color = rune::color::hex(hex).unwrap();
        let selected = draft.workspace_color().and_then(rune::color::hex) == Some(color);
        colors = colors.child(
            el().key(format!("workspace-color-{id}"))
                .size(30.0, 34.0)
                .center()
                .radius(theme.radius.sm)
                .role("radio")
                .label(label)
                .help(label)
                .focusable(!draft.busy)
                .focus_selected(selected)
                .checked(selected)
                .disabled(draft.busy)
                .hover(theme.colors.hover)
                .on_press(move |s: &mut State| {
                    s.organization.workspace_color = rune::TextEdit::new(hex);
                    s.organization.error = None;
                })
                .child(
                    el().size(21.0, 21.0)
                        .center()
                        .radius(10.5)
                        .fill(color)
                        .children(selected.then(|| {
                            icon(theme.kit.glyph.check_small, 13.0)
                                .color(if color.luminance() > 0.18 {
                                    Color::BLACK
                                } else {
                                    Color::WHITE
                                })
                                .a11y_hidden()
                        })),
                ),
        );
    }
    let hex = TextInput::new(&draft.workspace_color)
        .width(Some(106.0))
        .height(34.0)
        .label("Hex color. Leave blank for the default color.")
        .placeholder("Default")
        .invalid(invalid_color)
        .disabled(draft.busy)
        .on_edit(|s: &mut State| &mut s.organization.workspace_color)
        .on_change(|s: &mut State, _| s.organization.error = None)
        .on_submit(State::submit_organization)
        .build(&theme.kit)
        .key("workspace-color-hex");
    let chosen_icon = super::workspace_picker::icon_choice(draft.workspace_icon.as_deref());
    let mut icons = row()
        .gap(8.0)
        .role("radiogroup")
        .label("Workspace icon")
        .focus_group();
    for (index, (id, label, glyph)) in super::workspace_picker::ICON_CHOICES
        .into_iter()
        .enumerate()
    {
        let selected = index == chosen_icon;
        icons = icons.child(
            col()
                .key(format!("workspace-icon-{id}"))
                .w(76.0)
                .py(7.0)
                .gap(4.0)
                .items_center()
                .radius(theme.radius.md)
                .border(
                    0.5,
                    if selected {
                        theme.colors.focus
                    } else {
                        theme.colors.border
                    },
                )
                .fill(if selected {
                    theme.colors.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .role("radio")
                .label(label)
                .focusable(!draft.busy)
                .focus_selected(selected)
                .checked(selected)
                .disabled(draft.busy)
                .hover(theme.colors.hover)
                .on_press(move |s: &mut State| {
                    s.organization.workspace_icon = Some(id.into());
                    s.organization.error = None;
                })
                .child(icon(glyph, 19.0).color(theme.colors.text).a11y_hidden())
                .child(
                    text(label)
                        .font(theme.type_.caption)
                        .color(theme.colors.text)
                        .a11y_hidden(),
                ),
        );
    }
    col()
        .w_full()
        .gap(16.0)
        .child(
            col().gap(6.0).child(field_label("Name")).child(
                row()
                    .gap(12.0)
                    .center_y()
                    .child(name.grow(1.0).min_w(0.0).shrink())
                    .child(super::workspace_picker::tile(Some(&preview), theme, 36.0)),
            ),
        )
        .child(
            col()
                .gap(6.0)
                .child(field_label("Color"))
                .child(
                    row()
                        .gap(12.0)
                        .center_y()
                        .flex_wrap()
                        .child(colors)
                        .child(hex),
                )
                .children(invalid_color.then(|| {
                    text("Enter a hex color such as #3B82F6.")
                        .font(theme.type_.small)
                        .color(theme.colors.danger)
                })),
        )
        .child(col().gap(6.0).child(field_label("Icon")).child(icons))
}

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    let Some(editor) = state.organization.editor.as_ref() else {
        return;
    };
    let deleting = matches!(
        editor,
        Editor::WorkspaceDelete(_) | Editor::CollectionDelete(_)
    );
    let collection = matches!(
        editor,
        Editor::CollectionCreate(_) | Editor::CollectionEdit(_) | Editor::CollectionDelete(_)
    );
    let title = match editor {
        Editor::WorkspaceCreate => "New workspace",
        Editor::WorkspaceEdit(_) => "Edit workspace",
        Editor::WorkspaceDelete(_) => "Delete workspace",
        Editor::CollectionCreate(_) => "New collection",
        Editor::CollectionEdit(_) => "Edit collection",
        Editor::CollectionDelete(_) => "Delete collection",
    };
    let busy = state.organization.busy;
    let mut nested = Vec::new();
    let mut body = col().w_full().min_w(0.0).padding(20.0).gap(16.0);
    if deleting {
        let description = match editor {
            Editor::WorkspaceDelete(w) => format!(
                "Delete “{}”? Its sources, tags and collections will move to the workspace below.",
                w.name
            ),
            Editor::CollectionDelete(c) => format!(
                "Delete “{}”? Your sources and their tags will stay in your library.",
                c.name
            ),
            _ => String::new(),
        };
        body = body.child(
            text(description)
                .font(theme.type_.body)
                .color(theme.colors.text)
                .wrap(),
        );
    } else {
        let name = TextInput::new(&state.organization.name)
            .width(None)
            .height(36.0)
            .label(if collection {
                "Collection name"
            } else {
                "Workspace name"
            })
            .placeholder(if collection {
                "Collection name"
            } else {
                "Workspace name"
            })
            .disabled(busy)
            .on_edit(|s: &mut State| &mut s.organization.name)
            .on_change(|s: &mut State, _| s.organization.error = None)
            .on_submit(State::submit_organization)
            .build(&theme.kit)
            .key("organization-name");
        body = if let Editor::WorkspaceEdit(workspace) = editor {
            body.child(workspace_fields(state, workspace, name, theme))
        } else {
            body.child(name)
        };
    }
    if let Editor::WorkspaceDelete(workspace) = editor {
        let options: Vec<_> = state
            .library
            .workspaces
            .iter()
            .filter(|w| w.id != workspace.id)
            .map(|w| (w.name.clone(), w.id.clone()))
            .collect();
        body = body.child(destination(
            state,
            theme,
            options,
            state.organization.destination.as_deref(),
            &mut nested,
            false,
        ));
        if state.organization.destination.is_none() {
            body=body.child(text("Keep at least one workspace. Create another workspace before deleting this one.").font(theme.type_.small).color(theme.colors.muted).wrap());
        }
    }
    if let Editor::CollectionCreate(workspace) = editor {
        let options = state
            .library
            .workspaces
            .iter()
            .map(|w| (w.name.clone(), w.id.clone()))
            .collect();
        body = body.child(destination(
            state,
            theme,
            options,
            Some(workspace),
            &mut nested,
            true,
        ));
    }
    if collection && !deleting {
        if let Editor::CollectionEdit(collection) = editor
            && let Some(ids) = &collection.query.assigned_document_ids
        {
            body = body.child(
                text(format!(
                    "Assigned to this collection · {} sources",
                    ids.len()
                ))
                .key("query-assigned-sources")
                .font(theme.type_.label)
                .color(theme.colors.text)
                .wrap(),
            );
        }
        body = body.child(
            text("Match these source types")
                .font(theme.type_.label)
                .color(theme.colors.text),
        );
        let mut types = row().w_full().gap(4.0).wrap();
        for (value, label) in crate::collections::SOURCE_TYPES {
            let selected = state.organization.types.iter().any(|t| t == value);
            types = types.child(
                Button::new(if selected {
                    format!("✓ {label}")
                } else {
                    label.to_owned()
                })
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .disabled(busy)
                .on_press(move |s: &mut State| {
                    if selected {
                        s.organization.types.retain(|t| t != value);
                    } else {
                        s.organization.types.push(value.into());
                    }
                    s.organization.error = None;
                })
                .build(&theme.kit)
                .key(format!("query-type-{value}"))
                .focus_selected(selected),
            );
        }
        body = body.child(types).child(
            text("No types selected includes every source type.")
                .font(theme.type_.small)
                .color(theme.colors.muted),
        );
        body = body.child(
            TextInput::new(&state.organization.tags)
                .width(None)
                .height(36.0)
                .label("Tags, separated by commas")
                .placeholder("Tags, separated by commas")
                .disabled(busy)
                .on_edit(|s: &mut State| &mut s.organization.tags)
                .on_change(|s: &mut State, _| s.organization.error = None)
                .build(&theme.kit)
                .key("organization-tags"),
        );
        let mut mode = row().gap(8.0).center_y();
        for (any, label) in [(false, "All tags"), (true, "Any tag")] {
            mode = mode.child(
                Button::new(if state.organization.any_tag == any {
                    format!("✓ {label}")
                } else {
                    label.to_owned()
                })
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .disabled(busy)
                .on_press(move |s: &mut State| s.organization.any_tag = any)
                .build(&theme.kit)
                .key(if any { "query-any" } else { "query-all" })
                .focus_selected(state.organization.any_tag == any),
            );
        }
        body = body.child(mode).child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(
                    text("Website")
                        .font(theme.type_.label)
                        .color(theme.colors.text),
                )
                .child(
                    TextInput::new(&state.organization.website)
                        .width(None)
                        .height(36.0)
                        .label("Website")
                        .placeholder("e.g. x.com or medium.com")
                        .disabled(busy)
                        .on_edit(|s: &mut State| &mut s.organization.website)
                        .on_change(|s: &mut State, _| s.organization.error = None)
                        .on_submit(State::submit_organization)
                        .build(&theme.kit)
                        .key("organization-website")
                        .grow(1.0),
                ),
        );
        let workspace = match editor {
            Editor::CollectionCreate(id) => id.as_str(),
            Editor::CollectionEdit(c) => c.workspace_id.as_str(),
            _ => "",
        };
        let query = state.organization.query();
        let invalid_website =
            !state.organization.website.text.trim().is_empty() && query.source_domain.is_none();
        let preview = if invalid_website {
            "Enter a website domain or a link.".to_owned()
        } else {
            let count = state
                .library
                .documents
                .iter()
                .filter(|d| {
                    d.trashed_at.is_none()
                        && d.workspace_id.as_deref() == Some(workspace)
                        && query.matches(d)
                })
                .count();
            format!("{count} matching sources · Updates automatically")
        };
        body = body.child(
            text(preview)
                .font(theme.type_.small)
                .color(if invalid_website {
                    theme.colors.danger
                } else {
                    theme.colors.muted
                })
                .key("query-preview"),
        );
    }
    if let Some(error) = &state.organization.error {
        body = body.child(
            text(error)
                .role("alert")
                .font(theme.type_.small)
                .color(theme.colors.danger)
                .wrap()
                .key("organization-error"),
        );
    }
    let mut actions = row().w_full().center_y().gap(8.0);
    if let Editor::CollectionEdit(c) = editor {
        let c = c.clone();
        actions = actions.child(
            Button::new("Delete…")
                .variant(ButtonVariant::Ghost)
                .disabled(busy)
                .on_press_tx(move |s: &mut State, tx| {
                    s.edit_organization(Editor::CollectionDelete(c.clone()), tx)
                })
                .build(&theme.kit)
                .key("organization-delete"),
        );
    }
    actions = actions
        .child(el().grow(1.0))
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .disabled(busy)
                .on_press(State::close_organization)
                .build(&theme.kit)
                .key("organization-cancel"),
        )
        .child(
            Button::new(if busy {
                if matches!(editor, Editor::WorkspaceDelete(_)) {
                    "Moving sources…"
                } else {
                    "Saving…"
                }
            } else if deleting {
                "Delete"
            } else {
                "Save"
            })
            .variant(if deleting {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Neutral
            })
            .disabled(!state.organization.can_submit())
            .on_press_tx(State::submit_organization)
            .build(&theme.kit)
            .key("organization-save"),
        );
    body = body.child(actions);
    Dialog::new("organization", title)
        .open(true)
        .fit()
        .width(480.0)
        .click_outside(false)
        .on_close(State::close_organization)
        .child(body)
        .build(&theme.kit, overlays);
    overlays.extend(nested);
}
fn destination(
    state: &State,
    theme: &ResolvedTheme,
    options: Vec<(String, String)>,
    selected: Option<&str>,
    overlays: &mut Vec<El>,
    collection: bool,
) -> El {
    // Select labels must remain unique even when workspaces share a name.
    let mut unique: Vec<(String, String)> = Vec::new();
    for (name, id) in options {
        let mut label = name.clone();
        let mut suffix = 2;
        while unique.iter().any(|(s, _)| s == &label) {
            label = format!("{name} ({suffix})");
            suffix += 1;
        }
        unique.push((label, id));
    }
    let names: Vec<_> = unique.iter().map(|(label, _)| label.clone()).collect();
    let current = unique
        .iter()
        .find(|(_, id)| Some(id.as_str()) == selected)
        .map(|(label, _)| label.as_str());
    Select::new("organization-destination", &names)
        .label(if collection {
            "Collection workspace"
        } else {
            "Move sources to workspace"
        })
        .current(current)
        .disabled(state.organization.busy || names.is_empty())
        .open(state.organization.destination_open)
        .placement(Placement::BottomStart)
        .on_toggle(|s: &mut State| {
            s.organization.destination_open = !s.organization.destination_open
        })
        .on_close(|s: &mut State| s.organization.destination_open = false)
        .on_choose(move |s: &mut State, name, _| {
            if let Some((_, id)) = unique.iter().find(|(label, _)| label == name) {
                if collection {
                    s.organization.editor = Some(Editor::CollectionCreate(id.clone()));
                } else {
                    s.organization.destination = Some(id.clone());
                }
            }
            s.organization.destination_open = false;
        })
        .build(&theme.kit, overlays)
        .w_full()
}
