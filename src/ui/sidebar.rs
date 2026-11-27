use crate::{State, theme::ResolvedTheme};
use rune::{El, ScrollSpec, col, text};
use rune_kit::{Button, ButtonVariant};

const EDGE_FADE: f32 = 20.0;

pub(super) fn build(state: &State, theme: &'static ResolvedTheme) -> El {
    let scope = if state.library.trash {
        "Trash"
    } else if let Some(filter) = state.library.filter {
        filter.label
    } else if let Some(collection) = state.library.active_collection() {
        &collection.name
    } else {
        "All sources"
    };
    let (mut list, count) = super::source_list::build(state, theme);
    if count == 0 {
        let message = if state.library.trash {
            "Trash is empty. Sources you move here can be restored at any time."
        } else if (state.sync.syncing || state.is_local_library() && state.connection.busy)
            && state.library.documents.is_empty()
        {
            "Loading your library…"
        } else if !state.search.edit.text.trim().is_empty() {
            "No sources match your search in this workspace."
        } else if state.library.active_collection().is_some() {
            "No sources match this collection yet. Edit its query or add matching tags to a source."
        } else if state.library.filter.is_some() {
            "No sources match this filter yet."
        } else if state.is_local_library() {
            "Drop or paste a PDF, Word document, PowerPoint deck, image, Markdown or text file."
        } else {
            "Nothing saved here yet. Add a link to start reading."
        };
        list = list.child(
            text(message)
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .wrap()
                .padding(theme.space.row_pad),
        );
        if !state.search.edit.text.trim().is_empty() {
            list = list.child(
                Button::new("Clear search")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(|s: &mut State, tx| {
                        s.search = Default::default();
                        tx.instant();
                    })
                    .build(&theme.kit)
                    .key("clear-search"),
            );
        } else if !state.sync.syncing && !state.library.trash {
            list = list.child(
                Button::new("Add link")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(crate::commands::Command::AddLink.metadata().3)
                    .build(&theme.kit)
                    .key("empty-add-link"),
            );
        }
    }
    // A poll can request restoration before this pane exists or while its
    // empty loading view still has no scroll extent. Consume the receipt only
    // after the populated content has been laid out. Remove this callback once
    // applied so downloads and pure scrolling cannot pull the list back.
    if state.reading.pending_list.is_some() || count == 0 && !state.library.visible_icons.is_empty()
    {
        if state.reading.pending_list.is_some() {
            list = list.instant_changes();
        }
        list = list.on_layout_tx(|s: &mut State, _, tx| {
            if s.matching_documents().next().is_none() {
                s.library.visible_icons.clear();
                s.request_list_icons();
            }
            if let Some(offset) = s.reading.pending_list.take() {
                s.library.scroll.set(offset);
                tx.scroll_to_instant("library-scroll", offset[0], offset[1]);
            }
        });
    }
    let scroll = state.library.scroll.clone();
    col()
        .key("library-sidebar")
        .role("region")
        .label(format!("Sources in {scope}"))
        .w_full()
        .min_h(0.0)
        .fill(theme.colors.reader_bg)
        .border_sides([0.0, 0.5, 0.0, 0.0], theme.surface.border)
        .pt(theme.space.sidebar_heading_top)
        .child(
            text(scope)
                .key("source-list-scope")
                .role("heading")
                .font(theme.type_.label)
                .color(theme.colors.text)
                .px(theme.space.row_pad)
                .pb(theme.space.sm)
                .truncate()
                .help(scope),
        )
        .child(
            col()
                .key("library-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(EDGE_FADE)
                .scroll_margin(EDGE_FADE)
                .on_scroll_offset(move |position| scroll.set(position.offset))
                .child(list),
        )
}
