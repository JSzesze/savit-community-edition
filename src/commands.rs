//! One command model for native menus, toolbar buttons, and keyboard routing.
use crate::{State, state::Page};
use rune::{Chord, Key, KeyEvent, MenuItem, Tx};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    AddLink,
    PasteSavedLink,
    ImportXBookmarks,
    RefreshXBookmarks,
    NewRecording,
    Settings,
    Library,
    Search,
    QuickSearch,
    FindNext,
    FindPrevious,
    FocusSources,
    FocusReader,
    Previous,
    Next,
    ToggleNavigation,
    ToggleSources,
    Refresh,
    Original,
    FullScreen,
}
macro_rules! commands {
    ($(($variant:ident, $action:ident, $title:literal, $menu:literal, $shortcut:literal)),* $(,)?) => {
        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub fn metadata(self) -> (&'static str, &'static str, &'static str, fn(&mut State, &mut Tx)) {
                match self { $(Self::$variant => ($title, $menu, $shortcut, $action)),* }
            }
        }
        $(fn $action(state: &mut State, tx: &mut Tx) { Command::$variant.run(state, tx); })*
    };
}
commands!(
    (AddLink, add_link, "Add Link…", "File", "mod+n"),
    (
        PasteSavedLink,
        paste_saved_link,
        "Paste as Saved Link",
        "Edit",
        "mod+shift+v"
    ),
    (
        ImportXBookmarks,
        import_x_bookmarks,
        "Import X Bookmarks…",
        "File",
        ""
    ),
    (
        RefreshXBookmarks,
        refresh_x_bookmarks,
        "Refresh X Bookmarks",
        "File",
        ""
    ),
    (
        NewRecording,
        new_recording,
        "New Recording",
        "File",
        "mod+shift+r"
    ),
    (Settings, settings, "Settings…", "", "mod+comma"),
    (Library, library, "Library", "View", "mod+1"),
    (Search, search, "Find in Document…", "Edit", "mod+f"),
    (FindNext, find_next, "Find Next", "Edit", "mod+g"),
    (
        FindPrevious,
        find_previous,
        "Find Previous",
        "Edit",
        "mod+shift+g"
    ),
    (
        QuickSearch,
        quick_search,
        "Search Library…",
        "Edit",
        "mod+k"
    ),
    (
        FocusSources,
        focus_sources,
        "Focus Sources",
        "View",
        "mod+2"
    ),
    (FocusReader, focus_reader, "Focus Reader", "View", "mod+3"),
    (
        Previous,
        previous,
        "Previous Source",
        "Navigate",
        "mod+alt+up"
    ),
    (Next, next, "Next Source", "Navigate", "mod+alt+down"),
    (
        ToggleNavigation,
        toggle_navigation,
        "Toggle Navigation Sidebar",
        "View",
        "mod+shift+b"
    ),
    (
        ToggleSources,
        toggle_sources,
        "Toggle Source List",
        "View",
        "mod+shift+l"
    ),
    (Refresh, refresh, "Refresh Library", "File", "mod+r"),
    (Original, original, "Open Original", "File", "mod+shift+o"),
    (
        FullScreen,
        full_screen,
        "Toggle Full Screen",
        "View",
        "ctrl+mod+f"
    ),
);
impl Command {
    pub fn enabled(self, state: &State) -> bool {
        let connected = state.connection.session.is_some();
        let library = state.library_available();
        if state.organization.editor.is_some() && self != Self::FullScreen {
            return false;
        }
        if state.quick.open && !matches!(self, Self::QuickSearch | Self::FullScreen) {
            return false;
        }
        if state.capture.open
            && !matches!(
                self,
                Self::AddLink | Self::ImportXBookmarks | Self::FullScreen
            )
        {
            return false;
        }
        if state.x_bookmarks.open && self != Self::FullScreen {
            return false;
        }
        match self {
            Self::Search => {
                library
                    && state.page == Page::Library
                    && !state.is_gallery()
                    && state.reader.selected.is_some()
            }
            Self::FindNext | Self::FindPrevious => {
                state.find.open && state.page == Page::Library && !state.is_gallery()
            }
            Self::NewRecording => {
                library
                    && !state.connection.busy
                    && !state.library.workspaces.is_empty()
                    && !state.meeting.phase.capturing()
                    && !state.meeting.phase.working()
            }
            Self::AddLink => {
                library && !state.connection.busy && !state.library.workspaces.is_empty()
            }
            Self::PasteSavedLink => state.can_import_files(),
            Self::ImportXBookmarks => {
                connected
                    && !state.connection.busy
                    && !state.capture.busy
                    && !state.library.workspaces.is_empty()
            }
            Self::RefreshXBookmarks => {
                connected && !state.connection.busy && !state.x_bookmark_checking
            }
            Self::Settings | Self::Library | Self::FullScreen => true,
            Self::Previous | Self::Next => {
                state.page == Page::Library
                    && !state.is_gallery()
                    && state
                        .relative_source(if self == Self::Next { 1 } else { -1 })
                        .is_some()
            }
            Self::Refresh => connected && !state.connection.busy && !state.sync.syncing,
            Self::Original => {
                state.page == Page::Library
                    && !state.is_gallery()
                    && state
                        .reader
                        .selected
                        .as_ref()
                        .is_some_and(|id| state.can_open_original(id))
            }
            Self::FocusReader => library && state.reader.selected.is_some(),
            Self::ToggleNavigation => library,
            Self::ToggleSources => {
                library
                    && state.page == Page::Library
                    && (!state.is_gallery() || state.library.active_folder_id().is_some())
            }
            _ => library,
        }
    }
    pub fn run(self, state: &mut State, tx: &mut Tx) {
        if !self.enabled(state) {
            return;
        }
        state.menu_signature.clear();
        state.close_menus();
        // Menus, shortcuts, and repeated source navigation land immediately.
        tx.instant();
        match self {
            Self::NewRecording => state.meeting_start(tx),
            Self::AddLink => state.open_capture(tx),
            Self::PasteSavedLink => state.paste_saved_link(tx),
            Self::ImportXBookmarks => state.open_x_bookmarks(tx),
            Self::RefreshXBookmarks => state.start_x_bookmark_check(true),
            Self::Settings => state.open_settings(tx),
            Self::Library => state.show_gallery_home(tx),
            Self::QuickSearch => {
                if state.quick.open {
                    state.close_quick_search();
                } else {
                    state.open_quick_search(tx);
                }
            }
            Self::Search => state.open_reader_find(tx),
            Self::FindNext => state.reader_find_step(1, tx),
            Self::FindPrevious => state.reader_find_step(-1, tx),
            Self::FocusSources => {
                if state.shell.library_view == crate::layout::LibraryView::Gallery {
                    state.show_gallery(tx);
                } else {
                    state.show_library_at_selection(tx, true);
                }
                if !state.is_gallery() && !state.shell.sources.is_open() {
                    state.shell.sources.set_open(true);
                    state.save_layout();
                }
                focus_selected(state, tx);
            }
            Self::FocusReader => {
                if state.shell.library_view == crate::layout::LibraryView::Gallery {
                    state.gallery.reading = true;
                }
                state.show_library(tx);
                if state.reader.selected.is_some() {
                    tx.focus(state.selected_reader_key(), tx.by_keys());
                }
            }
            Self::Previous | Self::Next => {
                state.reading.user_changed = true;
                state.select_relative(if self == Self::Next { 1 } else { -1 });
                state.restore_reading(tx);
                if let Some(id) = &state.reader.selected {
                    tx.scroll_into_view_in("library-scroll", format!("doc-{id}"));
                }
            }
            Self::ToggleNavigation => {
                state.close_menus();
                state.shell.navigation_collapsed = Some(!state.navigation_collapsed());
                state.save_layout();
                crate::navigation::animate_shell_panes(tx);
                tx.focus("navigation-toggle", tx.by_keys());
            }
            Self::ToggleSources => {
                if state.is_gallery() {
                    state.show_scoped_sources(tx);
                    return;
                }
                state.gallery.sources_enter_with_reader = false;
                if state.annotations.open
                    && state.ai.view == crate::ai::AiView::Source
                    && !state.ai.show_cleaned
                {
                    state.annotations.open = false;
                    if !state.shell.sources.is_open() {
                        state.shell.sources.toggle();
                    }
                } else {
                    state.shell.sources.toggle();
                }
                state.request_list_icons();
                state.save_layout();
                if state.shell.sources.is_open() {
                    focus_selected(state, tx);
                } else if state.reader.selected.is_some() {
                    tx.focus(state.selected_reader_key(), tx.by_keys());
                }
                crate::navigation::animate_shell_panes(tx);
            }
            Self::Refresh => state.refresh(),
            Self::Original => {
                state.open_original(tx);
            }
            Self::FullScreen => rune_mac::toggle_full_screen(),
        }
    }
    pub fn pointer(self, state: &mut State, tx: &mut Tx) {
        if !self.enabled(state) {
            return;
        }
        self.run(state, tx);
        if self == Self::ToggleSources {
            state.library.pending_list_focus = None;
            tx.focus("sources-toggle", tx.by_keys());
        }
    }
}
fn focus_selected(state: &mut State, tx: &mut Tx) {
    let id = state.reader.selected.clone().or_else(|| {
        state
            .matching_documents()
            .next()
            .map(|document| document.id.clone())
    });
    if let Some(id) = id {
        if state.is_gallery() {
            if let Some(row) = crate::gallery::selected_row(state) {
                tx.scroll_into_view_in("gallery-scroll", row);
            }
            tx.focus(format!("gallery-doc-{id}"), true);
        } else {
            state.focus_list_document(id, tx);
        }
    } else {
        tx.focus(
            if state.is_gallery() {
                "gallery-scroll"
            } else {
                "library-scroll"
            },
            true,
        );
    }
}
pub(crate) fn items(state: &State) -> Vec<MenuItem<State>> {
    Command::ALL
        .iter()
        .filter(|command| !matches!(command, Command::ImportXBookmarks | Command::RefreshXBookmarks | Command::Refresh))
        .map(|&command| {
            let (title, menu, shortcut, action) = command.metadata();
            let mut item = MenuItem::new(title, action)
                .id(format!("savit.{command:?}"))
                .keys_first()
                .enabled(command.enabled(state));
            if !shortcut.is_empty() {
                item = item.key_equivalent(shortcut.parse().expect("valid command shortcut"));
            }
            if !menu.is_empty() {
                item = item.menu(menu);
            }
            match command {
                Command::ToggleNavigation => item.checked(!state.navigation_collapsed()),
                Command::ToggleSources => {
                    item.checked(!state.is_gallery() && state.shell.sources.is_open())
                }
                _ => item,
            }
        })
        .collect()
}
pub(crate) fn signature(state: &State) -> Vec<bool> {
    Command::ALL
        .iter()
        .map(|c| c.enabled(state))
        .chain([
            !state.is_gallery() && state.shell.sources.is_open(),
            !state.navigation_collapsed(),
        ])
        .collect()
}
pub(crate) fn on_key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if state.organization.editor.is_some() {
        if event.key == Key::Escape {
            if state.organization.destination_open {
                state.organization.destination_open = false;
            } else {
                state.close_organization();
            }
            tx.instant();
            return true;
        }
        return false;
    }
    if state.quick_key(event, tx) {
        return true;
    }
    if state.x_bookmarks.open && event.key == Key::Escape {
        if state.x_bookmarks.workspace_open {
            state.x_bookmarks.workspace_open = false;
            tx.focus("x-bookmark-workspace-trigger", true);
        } else {
            state.close_x_bookmarks();
        }
        tx.instant();
        return true;
    }
    if state.capture.open && event.key == Key::Escape {
        if state.capture.workspace_open {
            state.capture.workspace_open = false;
        } else {
            state.close_capture();
        }
        tx.instant();
        return true;
    }
    if event.key == Key::Escape && state.clear_gallery_selection(tx) {
        return true;
    }
    static CHORDS: OnceLock<Vec<(Command, Chord)>> = OnceLock::new();
    let chords = CHORDS.get_or_init(|| {
        Command::ALL
            .iter()
            .filter(|c| !c.metadata().2.is_empty())
            .map(|&command| (command, Chord::parse(command.metadata().2).unwrap()))
            .collect()
    });
    if let Some(&(command, _)) = chords.iter().find(|(_, chord)| chord.matches_tx(event, tx)) {
        if command.enabled(state) {
            command.run(state, tx);
            return true;
        }
        return false;
    }
    if state.x_bookmarks.open {
        return false;
    }
    match event.key {
        Key::Escape if state.library.workspace_open => {
            state.library.workspace_open = false;
            tx.instant();
        }
        Key::Escape if state.page == Page::Settings => state.close_settings(tx),
        Key::Escape if state.find.open && state.page == Page::Library && !state.is_gallery() => {
            state.close_reader_find(tx)
        }
        Key::Escape if state.search.edit.focused
            || (!state.gallery.reading && !state.search.edit.text.is_empty()) => {
            state.search = Default::default();
            focus_selected(state, tx);
            tx.instant();
        }
        Key::Escape if state.annotations.attached_open => {
            state.close_attached_annotation(tx);
            if let Some(id) = &state.reader.selected {
                tx.focus(format!("source-scroll-{id}"), false);
            }
        }
        Key::Escape
            if state.annotations.selection.is_some()
                || state.annotations.lens_highlight.is_some() =>
        {
            state.annotations.lens_highlight = None;
            state.annotations.selection = None;
            tx.clear_text_selection();
            tx.instant();
        }
        Key::Escape
            if state.annotations.open
                && state.ai.view == crate::ai::AiView::Source
                && !state.ai.show_cleaned =>
        {
            state.toggle_annotations(tx);
            tx.focus("notes-toggle", true);
        }
        Key::Escape if state.can_go_back() => state.go_back(tx),
        _ => return false,
    }
    true
}
