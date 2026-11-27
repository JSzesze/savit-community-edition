use crate::{State, state::Page, theme::ResolvedTheme};
use rune::{El, SpringPair, Transition, Vec2, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

const PANEL_WINDOW_INSET: f32 = 8.0;

pub(super) fn build(state: &State, theme: &'static ResolvedTheme, cx: &mut rune::Cx<State>) -> El {
    let mut overlays = Vec::new();
    state.gallery.grouping.reduced_motion.set(cx.is_reduced_motion());
    let navigation_width = state.navigation_width();
    let sources_width = state.shell.sources_width(navigation_width);
    let connected = state.connection.session.is_some();
    let library_available = state.library_available();
    let library = library_available && state.page == Page::Library;
    let gallery = library && state.is_gallery();
    let reader = library && !gallery;
    let sources_visible = reader && state.shell.sources.is_open();
    let document_origin = state.gallery.document_origin.as_ref()
        .filter(|id| reader && state.reader.selected.as_ref() == Some(*id));
    // Rune reports the actual trailing edge of AppKit's traffic lights.
    let controls_right = cx.titlebar_inset();
    let controls_clearance = if controls_right > 0.0 {
        controls_right.ceil() + theme.space.sm
    } else {
        0.0
    };
    let rail_width = navigation_width.max(controls_clearance);
    let rail_extra = rail_width - navigation_width;
    let mut main = col()
        .key(if gallery { "gallery-pane" } else { "main-pane" })
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0);
    if gallery {
        // The grid owns its entrance. Only fade the wrapper when the entire pane exits.
        main = main
            .transition(Transition::opacity().springs(SpringPair::new(
                rune::Spring::NONE,
                crate::gallery::FADE_OUT,
            )))
            .flight_opacity(&state.gallery.surface_progress, [0.86, 0.58]);
    }
    if reader {
        main = main.child(
            super::reader::toolbar(state, theme, &mut overlays)
                .h(theme.layout.titlebar_height - PANEL_WINDOW_INSET)
                .pb(PANEL_WINDOW_INSET),
        );
    } else if !library_available {
        main = main.child(disconnected_header(state, theme, rail_width));
    }
    if let Some(error) = &state.error
        && state.page == Page::Library
    {
        main = main.child(
            text(error)
                .font(theme.type_.error)
                .color(theme.colors.danger)
                .padding(theme.space.md)
                .wrap(),
        );
    }
    main = main.child(if state.page == Page::Settings {
        super::settings::build(state, theme)
    } else if gallery {
        super::gallery::build(state, theme)
    } else if library_available {
        super::reader::build(state, theme, &mut overlays, cx.is_reduced_motion())
    } else {
        el().grow(1.0).center().child(
            text("Opening your library…")
                .font(theme.type_.body)
                .color(theme.colors.muted),
        )
    });
    if connected
        && state.meeting.global_widget_visible()
        && !(state.recording_document_visible()
            && state.reader.selected == state.meeting.document_id)
    {
        main = main.child(super::meeting::widget(state, theme));
    }
    let mut panes = row().w_full().h_full().min_h(0.0);
    // Keep the divider at its saved position when the windowed rail needs more room.
    let list_width = (sources_width - rail_extra).max(0.0);
    if library_available {
        panes = panes.child(
            col()
                .key("navigation-pane")
                .w(rail_width)
                .h_full()
                .child(
                    el().key("navigation-header")
                        .w_full()
                        .h(theme.layout.titlebar_height)
                        .window_drag(),
                )
                .child(super::navigation::build(state, theme, rail_width, &mut overlays).grow(1.0)),
        );
    }
    if reader {
        let spring = crate::theme::pane_spring();
        let radius = theme.radius.card;
        let mut panel = row()
            .key("reader-panel")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .ml((PANEL_WINDOW_INSET - rail_extra).max(0.0))
            .mr(PANEL_WINDOW_INSET)
            .my(PANEL_WINDOW_INSET)
            .fill(theme.colors.reader_bg)
            .radius(radius)
            .clip_rounded(radius);
        if let Some(id) = document_origin {
            panel = panel
                .matched(crate::gallery::document_match(&state.library.scope(), id))
                .matched_surface()
                .motion(crate::gallery::ZOOM_IN)
                .transition(Transition::none());
        } else if state.gallery.reading {
            panel = panel.transition(crate::gallery::fade());
        }
        // The slot and reader move together while the full-width list scales inside its clip.
        main = panel
            .child(
                el().key("sources-slot")
                    .w(if sources_visible { list_width } else { 0.0 })
                    .h_full()
                    .motion(spring)
                    .clip_soft(0.0)
                    .children(sources_visible.then(|| {
                        let toggle = Transition::scale_anchor(0.92, Vec2::new(0.0, 0.5))
                            .springs(SpringPair::new(spring, spring));
                        let presence = if cx.is_reduced_motion() {
                            Transition::none()
                        } else if state.gallery.sources_enter_with_reader {
                            Transition::asymmetric(Transition::none(), toggle).springs(toggle.springs)
                        } else {
                            toggle
                        };
                        col()
                            .key("sources-pane")
                            .w(list_width)
                            .pin(Some(0.0), Some(0.0), None, Some(0.0))
                            .transition(presence)
                            .child(super::sidebar::build(state, theme).grow(1.0))
                            .child(super::resize::grip(state, theme))
                    })),
            )
            .child(main)
            .child(
                el().key("reader-panel-border")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(radius)
                    .border(0.5, theme.surface.border)
                    .paint_order(1)
                    .inert()
                    .a11y_hidden(),
            );
    }
    if library_available {
        main = col()
            .key("gallery-shell")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(super::gallery_header::build(state, theme, &mut overlays))
            .child(main);
    }
    let base = col()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(theme.colors.page)
        .on_layout(|s: &mut State, rect| {
            s.shell.width = rect[2];
            s.shell.height = rect[3];
        })
        .on_window_focus(|s: &mut State, focused, _| {
            s.deletion.window_blurred = !focused;
            if !focused {
                s.dismiss_unfurl();
                s.close_menus();
            }
            if !focused && s.shell.dragging.take().is_some() {
                s.save_layout();
            }
        })
        .child(panes.child(main));
    super::import_feedback::build(state, theme, cx.is_reduced_motion(), &mut overlays);
    super::gallery_drag::notice(state, theme, &mut overlays);
    super::capture::build(state, theme, &mut overlays);
    super::organization::build(state, theme, &mut overlays);
    super::unfurl::overlay(state, theme, &mut overlays);
    super::menu::document(state, theme, &mut overlays);
    super::deletion::build(state, theme, &mut overlays);
    if super::annotations::visible(state) {
        // The drawer floats over the reader. Opening it cannot change the source
        // list, article width, Markdown ancestry, or the current reading offset.
        overlays.push(
            super::annotations::sidebar(state, theme)
                .w(300.0)
                .max_w((state.shell.width - 24.0).max(0.0))
                .pin(
                    None,
                    Some(2.0 * theme.layout.titlebar_height + theme.space.md + PANEL_WINDOW_INSET),
                    Some(theme.space.md + PANEL_WINDOW_INSET),
                    Some(theme.space.md + PANEL_WINDOW_INSET),
                ),
        );
    }
    super::passage_lens::overlay(state, theme, cx, &mut overlays);

    super::search_palette::build(state, theme, cx, &mut overlays);
    super::x_bookmarks::build(state, theme, &mut overlays);
    let root = rune_kit::root(base, overlays);
    if state.quick.open
        || (!state.annotations.attached_open && state.annotations.lens_highlight.is_none())
    {
        return root;
    }
    root.on_pointer_down_capture(move |s: &mut State, p, tx| {
        let note_bounds = s.annotations.note_bounds.get();
        let actions_bounds = s.annotations.actions_bounds.get();
        let inside = |[x, y, w, h]: [f32; 4]| {
            p.window_x >= x && p.window_x <= x + w && p.window_y >= y && p.window_y <= y + h
        };
        if s.annotations.attached_open && note_bounds[2] > 0.0 && !inside(note_bounds) {
            s.keep_and_close_attached_note(tx);
        } else if s.annotations.lens_highlight.is_some()
            && actions_bounds[2] > 0.0
            && !inside(actions_bounds)
        {
            s.annotations.lens_highlight = None;
            s.annotations.selection = None;
        }
    })
}

fn disconnected_header(state: &State, theme: &ResolvedTheme, rail_width: f32) -> El {
    row()
        .key("main-header")
        .w_full()
        .h(theme.layout.titlebar_height)
        .center_y()
        .fill(theme.colors.page)
        .window_drag()
        .pl(theme.layout.titlebar_left.max(rail_width))
        .pr(theme.layout.titlebar_right)
        .child(
            text("Savit Offline")
                .font(theme.type_.titlebar)
                .color(theme.colors.text),
        )
        .child(el().grow(1.0))
        .child(
            Button::new(if state.page == Page::Settings {
                "Library"
            } else {
                "Settings"
            })
            .variant(ButtonVariant::Ghost)
            .on_press_tx(|s: &mut State, tx| {
                if s.page == Page::Settings {
                    s.show_library(tx);
                } else {
                    s.open_settings(tx);
                }
            })
            .build(&theme.kit)
            .no_window_drag()
            .key("settings-toggle"),
        )
}
