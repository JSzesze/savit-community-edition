use crate::{
    State,
    layout::NAVIGATION_WIDTH,
    library_filter::LibraryFilter,
    organization::Editor,
    state::Page,
    theme::ResolvedTheme,
};
use rune::{El, Icon, ScrollSpec, Spring, col, el, icon, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

const ROW_HEIGHT: f32 = 32.0;
const COMPACT_ROW_HEIGHT: f32 = 36.0;
const ROW_INSET: f32 = 8.0;
const COLLECTION_ACTION_SIZE: f32 = 24.0;
const COLLECTION_ACTION_INSET: f32 = 4.0;

fn item(
    key: &str,
    title: &str,
    glyph: &'static Icon,
    selected: bool,
    wide: bool,
    theme: &ResolvedTheme,
) -> El {
    let content = if wide {
        row().h(ROW_HEIGHT).center_y().gap(8.0).px(ROW_INSET)
    } else {
        row().h(COMPACT_ROW_HEIGHT).center()
    };
    super::states::sidebar_item(content, selected, theme)
        .key(key)
        .w_full()
        .radius(theme.radius.md)
        .role("button")
        .label(title)
        .help(title)
        .help_keys([if key == "settings-toggle" { "⌘," } else { "" }])
        .focusable(true)
        .focus_selected(selected)
        .child(
            icon(glyph, 18.0)
                .color(if selected {
                    theme.colors.accent
                } else {
                    theme.colors.muted
                })
                .a11y_hidden(),
        )
        .children(wide.then(|| {
            text(title)
                .font(if selected {
                    theme.type_.label
                } else {
                    theme.type_.body
                })
                .color(theme.colors.text)
                .truncate()
                .shrink()
                .min_w(0.0)
                .a11y_hidden()
        }))
}

fn collections(state: &State, theme: &ResolvedTheme, wide: bool) -> El {
    let in_library = state.page == Page::Library && !state.library.trash;
    let all_selected = in_library && state.library.active_folder_id().is_none();
    let library_row_height = if state.shell.height < 640.0 {
        24.0
    } else {
        ROW_HEIGHT
    };
    let all = item(
        "collection-all",
        "All sources",
        &super::icons::LIBRARY,
        all_selected,
        wide,
        theme,
    )
    .h(library_row_height);
    let mut list = col()
        .key("collections-scroll")
        .w_full()
        .min_h(0.0)
        .grow(1.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(wide.then(|| {
            text("Library")
                .font(theme.type_.caption_medium)
                .color(theme.colors.muted)
                .pb(2.0)
                .pl(ROW_INSET)
        }))
        .child(all.on_press_tx(|s: &mut State, tx| {
            s.show_gallery_home(tx);
            tx.focus("collection-all", tx.by_keys());
        }));
    for (filter, count) in LibraryFilter::ALL.into_iter().zip(state.library.filter_counts()) {
        let selected = in_library && state.library.filter == Some(filter);
        if count == 0 && !selected {
            continue;
        }
        let key = format!("library-filter-{}", filter.id);
        let focus_key = key.clone();
        list = list.child(
            item(
                &key,
                filter.label,
                super::icons::library_filter(filter),
                selected,
                wide,
                theme,
            )
            .h(library_row_height)
            .label(format!("{} · {count}", filter.label))
            .checked(selected)
            .children(wide.then(|| el().grow(1.0)))
            .children(wide.then(|| {
                text(count.to_string())
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .a11y_hidden()
            }))
            .on_press_tx(move |s: &mut State, tx| {
                s.switch_library_filter(filter, tx);
                tx.focus(focus_key.clone(), tx.by_keys());
            }),
        );
    }
    let saved = state.library.scoped_collections();
    list = list.children((wide && !saved.is_empty()).then(|| {
        text("Collections")
            .font(theme.type_.caption_medium)
            .color(theme.colors.muted)
            .pt(4.0)
            .pl(ROW_INSET)
    }));
    for collection in saved {
        let selected = in_library && state.library.collection.as_ref() == Some(&collection.id);
        let id = collection.id.clone();
        let key = format!("collection-{id}");
        let focus_key = key.clone();
        let mut destination = item(
            &key,
            &collection.name,
            &super::icons::COLLECTION,
            selected,
            wide,
            theme,
        )
        .on_press_tx(move |s: &mut State, tx| {
            s.switch_collection(Some(id.clone()), tx);
            tx.focus(focus_key.clone(), tx.by_keys());
        });
        if wide {
            destination = destination.pr(COLLECTION_ACTION_SIZE + COLLECTION_ACTION_INSET + 2.0);
        }
        list = list.child(el().w_full().child(destination).children(wide.then(|| {
            let edit = collection.clone();
            IconButton::new(&super::icons::MORE)
                .label(format!("Edit {}", collection.name))
                .help("Edit collection rules")
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Regular)
                .on_press_tx(move |s: &mut State, tx| {
                    s.edit_organization(Editor::CollectionEdit(edit.clone()), tx)
                })
                .build(&theme.kit)
                .key(format!("collection-edit-{}", collection.id))
                .pin(
                    None,
                    Some((ROW_HEIGHT - COLLECTION_ACTION_SIZE) / 2.0),
                    Some(COLLECTION_ACTION_INSET),
                    None,
                )
        })));
    }
    col()
        .key("collections-sidebar")
        .role("region")
        .label("Library and collections")
        .w_full()
        .min_h(0.0)
        .grow(1.0)
        .pt(8.0)
        .gap(4.0)
        .child(list)
}

fn toggle(state: &State, theme: &ResolvedTheme, wide: bool) -> El {
    use crate::commands::Command;
    let expanded = !state.navigation_collapsed();
    let label = if expanded {
        "Collapse navigation sidebar"
    } else {
        "Expand navigation sidebar"
    };
    let slot = row().w_full().h(ROW_HEIGHT).center_y();
    let slot = if wide { slot.pl(5.0) } else { slot.center() };
    slot.child(
        IconButton::new(&super::icons::SIDEBAR)
            .variant(IconButtonVariant::GhostMuted)
            .label(label)
            .help(label)
            .shortcut(Command::ToggleNavigation.metadata().2)
            .disabled(!Command::ToggleNavigation.enabled(state))
            .on_press_tx(Command::ToggleNavigation.metadata().3)
            .build(&theme.kit)
            .expanded(expanded)
            .key("navigation-toggle"),
    )
}

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    rail_width: f32,
    overlays: &mut Vec<El>,
) -> El {
    let navigation_width = state.navigation_width();
    let wide = navigation_width != NAVIGATION_WIDTH;
    let horizontal_padding = theme.space.sm + (rail_width - navigation_width) / 2.0;
    let gap = if wide { 4.0 } else { theme.space.sm };
    col()
        .key("navigation-rail")
        .role("navigation")
        .label("Savit navigation")
        .w(rail_width)
        .min_h(0.0)
        .px(horizontal_padding)
        .pt(theme.space.sm)
        .pb(theme.space.sm)
        .gap(gap)
        .fill(theme.colors.page)
        .clip_soft(0.0)
        .hover_motion_within(Spring::new(0.10, 0.0), Spring::new(0.14, 0.0))
        .child(toggle(state, theme, wide))
        .child(collections(state, theme, wide))
        .child(
            item(
                "trash-nav",
                "Trash",
                &super::icons::TRASH,
                state.page == Page::Library && state.library.trash,
                wide,
                theme,
            )
            .on_press_tx(State::show_trash),
        )
        .child(
            item(
                "settings-toggle",
                "Settings",
                &super::icons::SETTINGS,
                state.page == Page::Settings,
                wide,
                theme,
            )
            .on_press_tx(|s: &mut State, tx| crate::commands::Command::Settings.run(s, tx)),
        )
        .child(super::workspace_picker::build(state, theme, rail_width, horizontal_padding, overlays))
}
