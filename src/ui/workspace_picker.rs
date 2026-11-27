use crate::{
    State, client::Workspace, effects::sidebar_footer, layout::NAVIGATION_WIDTH,
    organization::Editor, theme::ResolvedTheme,
};
use rune::{El, el, icon, row, text};
use rune_kit::{Menu, MenuItem, Placement};

// Labels are presentation only; the captured ID mapping survives duplicate names.
fn workspace_options(state: &State) -> Vec<(String, Option<String>)> {
    let mut options = vec![("All workspaces".to_owned(), None)];
    let mut workspaces: Vec<_> = state.library.workspaces.iter().collect();
    workspaces.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    for workspace in workspaces {
        let mut label = workspace.name.clone();
        let mut suffix = 2;
        while options.iter().any(|(name, _)| name == &label) {
            label = format!("{} ({suffix})", workspace.name);
            suffix += 1;
        }
        options.push((label, Some(workspace.id.clone())));
    }
    let counts = state.library.workspace_counts();
    for (label, id) in &mut options {
        *label = format!("{label} · {}", counts.count(id.as_deref()));
    }
    options
}

pub(super) const ICON_CHOICES: [(&str, &str, &rune::Icon); 4] = [
    ("folder", "Folder", &super::icons::WORKSPACE_FOLDER),
    ("book-open", "Book", &super::icons::WORKSPACE_BOOK),
    ("briefcase", "Briefcase", &super::icons::WORKSPACE_WORK),
    ("user", "Person", &super::icons::WORKSPACE_PERSON),
];

pub(super) fn icon_choice(value: Option<&str>) -> usize {
    match value {
        Some("book" | "book-open") => 1,
        Some("briefcase" | "work") => 2,
        Some("person" | "user") => 3,
        _ => 0,
    }
}

fn glyph(workspace: Option<&Workspace>) -> &'static rune::Icon {
    workspace.map_or(&super::icons::WORKSPACE_STACK, |w| {
        ICON_CHOICES[icon_choice(w.icon.as_deref())].2
    })
}

pub(super) fn tile(workspace: Option<&Workspace>, theme: &ResolvedTheme, size: f32) -> El {
    el().size(size, size)
        .center()
        .radius(theme.radius.md)
        .fill(theme.colors.surface)
        .child(icon(glyph(workspace), size * 0.64).color(theme.colors.text))
        .a11y_hidden()
}

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    footer_width: f32,
    horizontal_padding: f32,
    overlays: &mut Vec<El>,
) -> El {
    let active = state
        .library
        .workspaces
        .iter()
        .find(|w| Some(&w.id) == state.library.workspace.as_ref());
    let name = active.map_or("All workspaces", |w| w.name.as_str());
    let inset = theme.space.sm;
    let wide = state.navigation_width() != NAVIGATION_WIDTH;
    let trigger = if wide {
        row().h(40.0).w_full().center_y().px(inset).gap(inset)
    } else {
        row().size(NAVIGATION_WIDTH - inset * 2.0, 40.0).center()
    };
    let trigger = trigger
        .key("workspace-trigger")
        .radius(theme.radius.md)
        .role("button")
        .label("Switch workspace")
        .a11y_value(name.to_owned())
        .help(name)
        .focusable(true)
        .focus_ring(1.5, 0.0, theme.colors.focus)
        .hover_group()
        .hover_held(state.library.workspace_open)
        .child(
            sidebar_footer(theme.colors.accent, theme.colors.page, footer_width).pin(
                Some(-horizontal_padding),
                None,
                None,
                Some(-inset),
            ),
        )
        .child(
            icon(glyph(active), 19.2)
                .key("workspace-trigger-icon")
                .color(theme.colors.muted)
                .group_color(theme.colors.text)
                .a11y_hidden(),
        )
        .children(wide.then(|| {
            text(name)
                .font(theme.type_.body)
                .color(theme.colors.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .a11y_hidden()
        }))
        .children(wide.then(|| {
            icon(theme.kit.glyph.chevron_down, 12.0)
                .key("workspace-trigger-chevron")
                .color(theme.colors.muted)
                .group_color(theme.colors.text)
                .a11y_hidden()
        }))
        .on_press(|s: &mut State| {
            let open = !s.library.workspace_open;
            s.close_menus();
            s.dismiss_unfurl();
            s.library.workspace_open = open;
        });
    let mut menu = Menu::new("workspace-picker")
        .trigger(trigger)
        .placement(Placement::Right)
        .min_width(248.0)
        .open(state.library.workspace_open)
        .on_close(|s: &mut State| s.library.workspace_open = false);
    if state.library.workspace_open {
        for (label, id) in workspace_options(state) {
            let workspace = state
                .library
                .workspaces
                .iter()
                .find(|w| Some(&w.id) == id.as_ref());
            menu = menu.item(
                MenuItem::new(label)
                    .lead(tile(workspace, theme, 21.0))
                    .checked(id == state.library.workspace)
                    .on_select_tx(move |s: &mut State, tx| {
                        s.switch_workspace(id.clone(), tx);
                        tx.focus("workspace-trigger", tx.by_keys());
                    }),
            );
        }
        menu =
            menu.separator()
                .item(
                    MenuItem::new("New workspace…").on_select_tx(|s: &mut State, tx| {
                        s.edit_organization(Editor::WorkspaceCreate, tx)
                    }),
                );
        if let Some(workspace) = active {
            let edit = workspace.clone();
            menu = menu.item(
                MenuItem::new("Edit workspace…").on_select_tx(move |s: &mut State, tx| {
                    s.edit_organization(Editor::WorkspaceEdit(edit.clone()), tx);
                }),
            );
            if !state.is_local_library() {
                let delete = workspace.clone();
                menu = menu.item(
                    MenuItem::new("Delete workspace…")
                        .danger(true)
                        .on_select_tx(move |s: &mut State, tx| {
                            s.edit_organization(Editor::WorkspaceDelete(delete.clone()), tx);
                        }),
                );
            }
        }
    }
    let trigger = menu.build(&theme.kit, overlays);
    if state.library.workspace_open
        && let Some(surface) = overlays.last_mut()
    {
        *surface = std::mem::replace(surface, el()).focus_return("workspace-trigger");
    }
    trigger
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_trigger_uses_foreground_feedback_in_both_rail_sizes() {
        for dark in [false, true] {
            for collapsed in [false, true] {
                let mut state = State::default();
                crate::scenes::organization_scene(&mut state);
                state.shell.navigation_collapsed = Some(collapsed);
                let theme = ResolvedTheme::get(state.appearance.settings, dark);
                let mut rt = rune::Runtime::new(
                    state,
                    crate::ui::view,
                    (1120.0, 760.0),
                    rune::Env::new(dark, 1.0),
                );
                rt.frame(0.0);
                let element = |rt: &rune::Runtime<State>, key| {
                    rt.elements()
                        .into_iter()
                        .find(|element| element.key.as_deref() == Some(key))
                        .unwrap()
                };
                let icons = ["workspace-trigger-icon", "workspace-trigger-chevron"];
                let icons = &icons[..if collapsed { 1 } else { 2 }];
                let ink = |rt: &rune::Runtime<State>, key| element(rt, key).text_color.unwrap().hex();
                for key in icons {
                    assert_eq!(ink(&rt, key), theme.colors.muted.hex());
                }
                let (x, y) = rt.find("workspace-trigger").unwrap();
                rt.pointer_move(x, y);
                rt.frame(0.0);
                rt.frame(0.5);
                for key in icons {
                    assert_eq!(ink(&rt, key), theme.colors.text.hex());
                }
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.0);
                assert!(rt.state.library.workspace_open);
                assert_eq!(
                    element(&rt, "workspace-trigger").fill,
                    rune::Color::TRANSPARENT
                );
            }
        }
    }

    #[test]
    fn workspace_counts_include_unassigned_sources_and_duplicate_names_keep_ids() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.library.workspaces[1].name = "Personal".into();
        state.library.documents.push(crate::client::Document {
            id: "unassigned".into(),
            ..Default::default()
        });
        let options = workspace_options(&state);
        assert_eq!(
            options,
            vec![
                ("All workspaces · 5".into(), None),
                ("Personal · 2".into(), Some("personal".into())),
                ("Personal (2) · 2".into(), Some("research".into()))
            ]
        );
    }
}
