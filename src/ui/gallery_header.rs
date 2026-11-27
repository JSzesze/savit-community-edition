use crate::{State, commands::Command, gallery::GRID_PAD, state::Page, theme::ResolvedTheme};
use rune::{El, Tx, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Menu, MenuItem, Placement};

const SEARCH_HEIGHT: f32 = 30.0;

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    row()
        .key("gallery-navigation-header")
        .w_full()
        .h(theme.layout.titlebar_height)
        .px(GRID_PAD)
        .gap(theme.space.sm)
        .center_y()
        .window_drag()
        .child(if state.page == Page::Settings {
            row()
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .gap(theme.space.sm)
                .center_y()
                .child(current("settings-title", "Settings", theme))
                .child(
                    Button::new("Done")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(State::close_settings)
                        .build(&theme.kit)
                        .no_window_drag()
                        .key("settings-back"),
                )
        } else {
            breadcrumbs(state, theme)
        })
        .child(search_bar(state, theme))
        .child(if state.is_local_library() {
            row().w(0.0).grow(1.0).min_w(0.0).gap(4.0).justify_end().center_y().children(
                (state.page == Page::Library && !state.library.trash).then(|| {
                    Button::new("Add link")
                        .icon(&super::icons::LINK)
                        .variant(ButtonVariant::Ghost)
                        .disabled(!Command::AddLink.enabled(state))
                        .on_press_tx(Command::AddLink.metadata().3)
                        .build(&theme.kit).no_window_drag().key("gallery-local-link")
                }),
            ).children((state.page == Page::Library && !state.library.trash).then(|| {
                IconButton::new(&super::icons::COLLECTION)
                    .variant(IconButtonVariant::GhostMuted)
                    .label("New collection")
                    .help("New collection")
                    .disabled(!Command::AddLink.enabled(state))
                    .on_press_tx(super::organization::new_collection)
                    .build(&theme.kit)
                    .no_window_drag()
                    .key("gallery-local-collection")
            })).children((state.page == Page::Library && !state.library.trash).then(|| {
                IconButton::new(&super::icons::AUDIO)
                    .variant(IconButtonVariant::GhostMuted)
                    .label("Record")
                    .help(if state.appearance.live_insights_off {
                        "Record audio on this Mac"
                    } else {
                        state.appearance.live_providers.status()
                    })
                    .disabled(!Command::NewRecording.enabled(state))
                    .on_press_tx(Command::NewRecording.metadata().3)
                    .build(&theme.kit)
                    .no_window_drag()
                    .key("meeting-record")
            }))
        } else {
            actions(state, theme, overlays)
        })
}

fn add_menu(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let add = Command::AddLink;
    let enabled = add.enabled(state);
    let open = state.gallery.add_menu_open;
    let chevron = theme.kit.glyph.chevron_down;
    let trigger = Button::new("Add")
        .icon(&super::icons::ADD)
        .label_with(move |font, ink| {
            row()
                .center_y()
                .gap(4.0)
                .child(text("Add").font(font).color(ink))
                .child(icon(chevron, 12.0).color(ink))
        })
        .variant(ButtonVariant::Ghost)
        .disabled(!enabled)
        .expanded(open)
        .on_press_tx(|s: &mut State, tx| {
            let opening = !s.gallery.add_menu_open;
            s.close_menus();
            s.dismiss_unfurl();
            s.library.workspace_open = false;
            s.gallery.add_menu_open = opening;
            tx.instant();
        })
        .build(&theme.kit)
        .no_window_drag()
        .key("gallery-add");
    let trigger = Menu::new("gallery-add")
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .open(open)
        .item(
            MenuItem::new("Add link…")
                .icon(&super::icons::LINK)
                .shortcut("⌘N")
                .disabled(!enabled)
                .on_select_tx(add.metadata().3),
        )
        .item(
            MenuItem::new("New collection…")
                .icon(&super::icons::COLLECTION)
                .disabled(!enabled)
                .on_select_tx(|s: &mut State, tx| {
                    s.close_menus();
                    super::organization::new_collection(s, tx);
                }),
        )
        .on_close(|s: &mut State| s.gallery.add_menu_open = false)
        .build(&theme.kit, overlays);
    if open && let Some(surface) = overlays.last_mut() {
        *surface = std::mem::replace(surface, el())
            .label("Add")
            .focus_return("gallery-add");
    }
    trigger
}

fn actions(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let record = Command::NewRecording;
    row()
        .key("gallery-header-actions")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .center_y()
        .justify_end()
        .child(add_menu(state, theme, overlays))
        .child(
            Button::new("Record")
                .icon(&super::icons::AUDIO)
                .variant(ButtonVariant::Ghost)
                .help("Record microphone and Mac audio")
                .shortcut(record.metadata().2)
                .disabled(!record.enabled(state))
                .on_press_tx(record.metadata().3)
                .build(&theme.kit)
                .no_window_drag()
                .key("meeting-record"),
        )
}

fn separator(theme: &ResolvedTheme) -> El {
    icon(&super::icons::CHEVRON_RIGHT, 10.0)
        .color(theme.colors.muted)
        .a11y_hidden()
}

fn breadcrumbs(state: &State, theme: &ResolvedTheme) -> El {
    let folder = if state.library.trash {
        Some("Trash")
    } else {
        state
            .library
            .filter
            .map(|filter| filter.label)
            .or_else(|| state.library.active_collection().map(|c| c.name.as_str()))
    };
    let document = if state.gallery.reading {
        state.selected_info_document()
    } else {
        None
    };
    let mut path = row()
        .key("gallery-breadcrumbs")
        .role("navigation")
        .label("Gallery path")
        // The path reflects the destination immediately while its cards fly.
        .instant_changes()
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .center_y()
        .gap(3.0)
        .children(state.can_go_back().then(|| {
            let label = if state.quick.can_return() {
                "Back to search"
            } else {
                "Back"
            };
            IconButton::new(&super::icons::BACK)
                .variant(IconButtonVariant::Ghost)
                .label(label)
                .help(label)
                .on_press_tx(State::go_back)
                .build(&theme.kit)
                .no_window_drag()
                .key("back-to-gallery")
                // Use the leading gutter so Back never shifts the path.
                .absolute(-GRID_PAD, 0.0)
        }))
        .child(crumb(
            "breadcrumb-gallery",
            if state.is_local_library() { "On This Mac" } else { "Gallery" },
            theme,
            (!state.is_gallery() || folder.is_some()).then_some(State::follow_gallery_breadcrumb),
        ));
    if let Some(name) = folder {
        path = path.child(separator(theme)).child(
            crumb(
                "breadcrumb-collection",
                name,
                theme,
                document.is_some().then_some(State::back_from_gallery),
            )
            .max_w(if state.shell.width < 960.0 { 76.0 } else { 128.0 }),
        );
    }
    if let Some(document) = document {
        path = path.child(separator(theme)).child(current(
            "breadcrumb-document",
            super::source::display_title(state, document),
            theme,
        ));
    }
    path
}

fn current(key: &str, title: &str, theme: &ResolvedTheme) -> El {
    text(title)
        .key(key)
        .min_w(0.0)
        .shrink()
        .font(theme.type_.body)
        .color(theme.colors.text)
        .truncate()
        .help(title)
}

fn crumb(
    key: &str,
    title: &str,
    theme: &ResolvedTheme,
    navigate: Option<fn(&mut State, &mut Tx)>,
) -> El {
    let color = if navigate.is_some() {
        theme.colors.muted
    } else {
        theme.colors.text
    };
    let item = row()
        .key(key)
        .label(title)
        .help(title)
        .h(24.0)
        .px(6.0)
        .center_y()
        .child(
            text(title)
                .font(theme.type_.body)
                .color(color)
                .shrink()
                .truncate()
                .a11y_hidden(),
        );
    if let Some(navigate) = navigate {
        item.role("button")
            .focusable(true)
            .no_window_drag()
            .radius(theme.radius.sm)
            .hover(theme.colors.hover)
            .press(theme.colors.pressed)
            .focus_ring(1.5, 0.0, theme.colors.focus)
            .on_press_tx(navigate)
    } else {
        item.role("text")
    }
}

fn search_bar(state: &State, theme: &ResolvedTheme) -> El {
    row()
        .key("gallery-search")
        .role("button")
        .label("Search library")
        .shortcut_hint("⌘K")
        .focusable(true)
        .disabled(!Command::QuickSearch.enabled(state))
        .no_window_drag()
        .w_frac(0.28)
        .min_w(156.0)
        .max_w(224.0)
        .h(SEARCH_HEIGHT)
        .center_y()
        .gap(theme.space.sm)
        .px(theme.space.md)
        .radius(SEARCH_HEIGHT / 2.0)
        .fill(theme.colors.surface)
        .hover(theme.colors.hover)
        .press(theme.colors.pressed)
        .focus_ring(1.5, 0.0, theme.colors.focus)
        .on_press_tx(|s: &mut State, tx| Command::QuickSearch.run(s, tx))
        .child(
            icon(theme.kit.glyph.search, 16.0)
                .color(theme.colors.muted)
                .a11y_hidden(),
        )
        .child(
            text("Search")
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .a11y_hidden(),
        )
        .child(
            text("⌘K")
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .a11y_hidden(),
        )
}
