use crate::{
    State,
    theme::ResolvedTheme,
    x_bookmarks::{Bookmark, MAX_SELECTION, Operation},
};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Dialog, Placement, Select, SelectAppearance};

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    let picker = &state.x_bookmarks;
    if !picker.open {
        return;
    }

    let working = picker.working.is_some();
    let mut chooser_overlays = Vec::new();
    let mut body = col()
        .key("x-bookmark-picker")
        .w_full()
        .min_w(0.0)
        .padding(theme.surface.padding)
        .gap(theme.surface.gap)
        .children(picker.error.as_ref().map(|error| {
            text(error)
                .key("x-bookmark-error")
                .role("alert")
                .font(theme.type_.small)
                .color(theme.colors.danger)
                .wrap()
        }));

    if let Some(connection) = &picker.connection
        && picker.available == Some(true)
        && !picker.pending
    {
        let mut toolbar = row()
            .w_full()
            .center_y()
            .gap(theme.space.sm)
            .child(
                text(format!("@{}", connection.username))
                    .key("x-bookmark-account")
                    .min_w(0.0)
                    .grow(1.0)
                    .font(theme.type_.body)
                    .color(theme.colors.text)
                    .truncate(),
            )
            .child(
                Button::new(
                    if picker.working == Some(Operation::Page) && !picker.fetched {
                        "Fetching…"
                    } else if picker.showing_inbox {
                        "Browse all bookmarks"
                    } else if picker.fetched {
                        "Refresh"
                    } else {
                        "Fetch bookmarks"
                    },
                )
                .variant(ButtonVariant::Outline)
                .disabled(working || !picker.selected.is_empty())
                .on_press_tx(State::fetch_x_bookmarks)
                .build(&theme.kit)
                .key("x-bookmark-fetch"),
            );
        toolbar = toolbar.child(
            Button::new(if picker.working == Some(Operation::Disconnect) {
                "Disconnecting…"
            } else {
                "Disconnect X"
            })
            .variant(ButtonVariant::Ghost)
            .disabled(working)
            .on_press_tx(State::disconnect_x_bookmarks)
            .build(&theme.kit)
            .key("x-bookmark-disconnect"),
        );
        body = body.child(toolbar);
        if picker.fetched {
            body = body
                .child(bookmark_list(state, theme))
                .child(import_controls(state, theme, &mut chooser_overlays));
        } else if picker.working == Some(Operation::Page) {
            body = body.child(status("Fetching bookmarks…", theme));
        } else if state.x_bookmark_checking || picker.working == Some(Operation::Inbox) {
            body = body.child(status("Checking for new X bookmarks…", theme));
        }
    } else if picker.pending {
        body = body
            .child(status("Finish connecting to X in your browser.", theme))
            .child(
                Button::new("Connect again")
                    .variant(ButtonVariant::Ghost)
                    .disabled(working)
                    .on_press_tx(State::connect_x_bookmarks)
                    .build(&theme.kit)
                    .key("x-bookmark-reconnect"),
            );
    } else if picker.available == Some(false) {
        body = body.child(status(
            "X bookmark import is unavailable on this Savit server.",
            theme,
        ));
    } else if picker.available == Some(true) {
        body = body
            .child(status(
                "Connect your X account to choose bookmarks to save.",
                theme,
            ))
            .child(
                Button::new(if picker.working == Some(Operation::Connect) {
                    "Connecting…"
                } else {
                    "Connect X"
                })
                .disabled(working)
                .on_press_tx(State::connect_x_bookmarks)
                .build(&theme.kit)
                .key("x-bookmark-connect"),
            );
    } else if working {
        body = body.child(status("Checking X connection…", theme));
    } else {
        body = body.child(
            Button::new("Check again")
                .on_press_tx(State::check_x_bookmarks_connection)
                .build(&theme.kit)
                .key("x-bookmark-check-connection"),
        );
    }

    if let Some(notice) = &picker.notice {
        body = body.child(status(notice, theme));
    }

    Dialog::new("x-bookmark-import", "Import X bookmarks")
        .open(true)
        .fit()
        .width(560.0)
        .click_outside(false)
        .on_close(State::close_x_bookmarks)
        .child(body)
        .build(&theme.kit, overlays);
    overlays.extend(chooser_overlays);
}

fn status(message: &str, theme: &ResolvedTheme) -> El {
    text(message)
        .role("status")
        .font(theme.type_.small)
        .color(theme.colors.muted)
        .wrap()
}

fn bookmark_list(state: &State, theme: &ResolvedTheme) -> El {
    let picker = &state.x_bookmarks;
    if picker.bookmarks.is_empty() && picker.next_cursor.is_none() {
        return status("No X bookmarks found.", theme);
    }

    let height = (state.shell.height - 290.0).clamp(120.0, 368.0);
    let mut list = col()
        .key("x-bookmark-list")
        .role("list")
        .label("X bookmarks")
        .w_full()
        .min_w(0.0)
        .h(height)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .border(0.5, theme.colors.border)
        .radius(theme.radius.md)
        .clip_rounded(theme.radius.md)
        .busy(picker.working == Some(Operation::Page));
    for bookmark in &picker.bookmarks {
        let selected = picker.selected.contains(&bookmark.post_id);
        list = list.child(bookmark_row(
            bookmark,
            selected,
            picker.working == Some(Operation::Save)
                || (!selected && picker.selected.len() >= MAX_SELECTION),
            theme,
        ));
    }

    if picker.next_cursor.is_some() {
        list = list.child(
            Button::new(if picker.working == Some(Operation::Page) {
                "Loading more…"
            } else {
                "Load more"
            })
            .variant(ButtonVariant::Ghost)
            .disabled(picker.working.is_some())
            .on_press_tx(State::next_x_bookmarks)
            .build(&theme.kit)
            .key("x-bookmark-more")
            .mx(theme.space.sm)
            .my(theme.space.sm),
        );
    }
    list
}

fn bookmark_row(
    bookmark: &Bookmark,
    selected: bool,
    selection_blocked: bool,
    theme: &ResolvedTheme,
) -> El {
    let (display_author, preview) = preview(bookmark);
    let a11y_label = if bookmark.saved {
        format!("{display_author}. Already saved")
    } else {
        format!("Select bookmark by {display_author}")
    };
    let post_id = bookmark.post_id.clone();
    let saved = bookmark.saved;
    Checkbox::new(selected || saved)
        .label(a11y_label)
        .hide_label()
        .disabled(saved || selection_blocked)
        .on_toggle(move |s: &mut State| s.select_x_bookmark(&post_id))
        .build(&theme.kit)
        .key(format!("x-bookmark-{}", bookmark.post_id))
        .description(preview.clone())
        .w_full()
        .min_w(0.0)
        .padding(theme.space.sm)
        .border_sides([0.0, 0.0, 0.5, 0.0], theme.colors.border.alpha(0.75))
        .fill(if selected {
            theme.colors.accent_soft
        } else {
            theme.kit.c.bg_deep
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme.space.sm / 2.0)
                .a11y_hidden()
                .child(
                    row()
                        .w_full()
                        .gap(theme.space.sm)
                        .center_y()
                        .child(
                            text(display_author)
                                .grow(1.0)
                                .min_w(0.0)
                                .font(theme.type_.small)
                                .color(theme.colors.text)
                                .truncate(),
                        )
                        .children(saved.then(|| {
                            text("Saved")
                                .font(theme.type_.small)
                                .color(theme.colors.muted)
                        })),
                )
                .child(
                    text(preview)
                        .w_full()
                        .font(theme.type_.small)
                        .color(theme.colors.muted)
                        .wrap(),
                ),
        )
}

fn preview(bookmark: &Bookmark) -> (String, String) {
    let body = bookmark
        .text
        .as_deref()
        .unwrap_or("Open the original on X to read this post.");
    let single_paragraph = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_paragraph.chars();
    let mut snippet = chars.by_ref().take(220).collect::<String>();
    if chars.next().is_some() {
        snippet.push('…');
    }
    let author = bookmark
        .author
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!("@{}", value.trim_start_matches('@')))
        .unwrap_or_else(|| {
            if let Ok(url) = reqwest::Url::parse(&bookmark.url)
                && let Some(mut segments) = url.path_segments()
                && let Some(author) = segments
                    .next()
                    .filter(|author| *author != "i" && !author.is_empty())
            {
                return format!("@{author}");
            }
            "X post".into()
        });
    (author, snippet)
}

fn import_controls(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let picker = &state.x_bookmarks;
    let options = crate::capture::workspace_options(&state.library.workspaces);
    let names = options
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    let selected_workspace = options
        .iter()
        .find(|(_, id)| picker.workspace.as_ref() == Some(id))
        .map(|(name, _)| name.as_str());
    let has_destination = selected_workspace.is_some();
    let choosing = Select::new("x-bookmark-workspace", &names)
        .label("Save to workspace")
        .appearance(SelectAppearance::Field)
        .placeholder("Choose workspace")
        .disabled(picker.working.is_some() || options.is_empty())
        .current(selected_workspace)
        .open(picker.workspace_open)
        .placement(Placement::TopStart)
        .on_toggle(|state: &mut State| {
            state.x_bookmarks.workspace_open = !state.x_bookmarks.workspace_open;
        })
        .on_close(|state: &mut State| state.x_bookmarks.workspace_open = false)
        .on_choose(move |state: &mut State, name, _| {
            state.x_bookmarks.workspace = options
                .iter()
                .find(|(label, _)| label == name)
                .map(|(_, id)| id.clone());
            state.x_bookmarks.workspace_open = false;
        })
        .build(&theme.kit, overlays);

    let count = picker.selected.len();
    row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(theme.space.sm)
        .child(
            text("Save to")
                .font(theme.type_.small)
                .color(theme.colors.muted),
        )
        .child(choosing.w(0.0).grow(1.0).min_w(0.0))
        .child(
            Button::new(if picker.working == Some(Operation::Save) {
                "Saving…".into()
            } else if count == 0 {
                "Save selected".into()
            } else {
                format!("Save {count}")
            })
            .disabled(picker.working.is_some() || count == 0 || !has_destination)
            .on_press_tx(State::save_x_bookmarks)
            .build(&theme.kit)
            .key("x-bookmark-save"),
        )
}
