use crate::{
    State,
    collections::{Query, SOURCE_TYPES},
    document_type::DocumentKind,
    gallery::{CARD_HEIGHT, GRID_GAP, GRID_PAD, card_width, columns, row_key},
    import_feedback::LibraryEntry,
    organization::Editor,
    theme::ResolvedTheme,
};
use rune::{El, GrowthSpec, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant};
use std::rc::Rc;

fn rule_summary(query: &Query) -> String {
    let mut rules = Vec::new();
    if let Some(ids) = &query.assigned_document_ids {
        rules.push(format!("Assigned to this collection ({})", ids.len()));
    }
    if let Some(domain) = &query.source_domain {
        rules.push(format!("From {domain}"));
    }
    if !query.types.is_empty() {
        let types: Vec<_> = query
            .types
            .iter()
            .map(|kind| {
                SOURCE_TYPES
                    .iter()
                    .find(|(value, _)| value == kind)
                    .map_or(kind.as_str(), |(_, label)| *label)
            })
            .collect();
        rules.push(types.join(" or "));
    }
    if !query.tags.is_empty() {
        let mode = if query.tag_match == "any" {
            "Any tag"
        } else {
            "All tags"
        };
        rules.push(format!("{mode} ({})", query.tags.join(", ")));
    }
    if rules.is_empty() {
        return "Includes every source in its workspace".into();
    }
    rules.join(" · ")
}

fn header(state: &State, count: usize, theme: &ResolvedTheme) -> El {
    let trash = state.library.trash;
    let collection = state.library.active_collection().filter(|_| !trash);
    let filter = state.library.filter.filter(|_| !trash);
    let title = if trash {
        "Trash"
    } else if let Some(filter) = filter {
        filter.label
    } else {
        collection.map_or("All sources", |c| c.name.as_str())
    };
    let title = text(title)
        .font(theme.type_.page_title)
        .color(theme.colors.text)
        .role("heading")
        .min_w(0.0)
        .shrink()
        .truncate()
        .help(title)
        .key("gallery-scope-title");
    let title = if let Some(filter) = filter {
        row()
            .center_y()
            .min_w(0.0)
            .shrink()
            .gap(10.0)
            .child(
                super::icons::library_filter_mark(filter, 24.0, theme.colors.text)
                    .key("gallery-filter-heading-mark"),
            )
            .child(title)
    } else {
        title
    };
    let mut details = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(theme.space.sm)
        .child(
            text(format!(
                "{count} {}",
                if count == 1 { "source" } else { "sources" }
            ))
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .key("gallery-source-count"),
        );
    if let Some(collection) = collection {
        let summary = rule_summary(&collection.query);
        details = details
            .child(
                text("·")
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .a11y_hidden(),
            )
            .child(
                text(&summary)
                    .key("gallery-collection-rules")
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .min_w(0.0)
                    .shrink()
                    .truncate()
                    .help(summary),
            );
    }
    let heading = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(title)
        .child(details);
    row()
        .w_full()
        .center_y()
        .gap(theme.space.sm)
        .px(GRID_PAD)
        .pt(16.0)
        .pb(12.0)
        .child(heading)
        .children((collection.is_some() || filter.is_some()).then(|| {
            let command = crate::commands::Command::ToggleSources;
            Button::new("Show Sources")
                .icon(&super::icons::LIBRARY)
                .variant(ButtonVariant::Ghost)
                .shortcut(command.metadata().2)
                .disabled(!command.enabled(state))
                .on_press_tx(command.metadata().3)
                .build(&theme.kit)
                .key("gallery-show-sources")
        }))
        .children(collection.map(|c| {
            let collection = c.clone();
            Button::new("Edit rules")
                .variant(ButtonVariant::Neutral)
                .on_press_tx(move |s: &mut State, tx| {
                    s.edit_organization(Editor::CollectionEdit(collection.clone()), tx);
                })
                .build(&theme.kit)
                .key("gallery-collection-edit")
        }))
}

fn sources_heading(state: &State, count: usize, searching: bool, theme: &ResolvedTheme) -> El {
    row()
        .key("gallery-sources-heading")
        .w_full()
        .px(GRID_PAD)
        .pt(8.0)
        .center_y()
        .gap(theme.space.sm)
        .child(
            text(if searching {
                "Search results"
            } else if state.library.scoped_collections().iter().any(|c| {
                c.query
                    .assigned_document_ids
                    .as_ref()
                    .is_some_and(|ids| !ids.is_empty())
            }) {
                "Unassigned sources"
            } else {
                "All sources"
            })
            .role("heading")
            .font(theme.type_.section)
            .color(theme.colors.text),
        )
        .child(
            text(count.to_string())
                .key("gallery-source-count")
                .label(if count == 1 {
                    "1 source".into()
                } else {
                    format!("{count} sources")
                })
                .font(theme.type_.caption)
                .color(theme.colors.muted),
        )
        .child(el().grow(1.0))
        .children(super::gallery_drag::selection_controls(state, theme))
}

pub(super) fn build(state: &State, theme: &'static ResolvedTheme) -> El {
    let root_scope = !state.library.trash && state.library.active_folder_id().is_none();
    let searching = !state.search.edit.text.trim().is_empty();
    let sources: Rc<Vec<_>> = Rc::new(
        state
            .gallery_entries()
            .into_iter()
            .map(|entry| {
                let key = entry.key().to_owned();
                let (document, receipt) = match entry {
                    LibraryEntry::Document(document, receipt) => {
                        (Some(document.clone()), receipt.map(|r| r.id.clone()))
                    }
                    LibraryEntry::Pending(receipt) => (None, Some(receipt.id.clone())),
                };
                (key, document, receipt)
            })
            .collect(),
    );
    let count = sources.len();
    let all_assigned =
        root_scope && !searching && count == 0 && state.matching_documents().next().is_some();
    // Resolve the grid from the new pane size in the same frame as a sidebar toggle.
    let (n, width) = rune::memo::layout_with("library-gallery", |[_, _, width, _]| {
        (columns(width), card_width(width))
    })
    .unwrap_or_else(|| (columns(state.gallery.width), card_width(state.gallery.width)));
    let rows = count.div_ceil(n);
    let keys: Rc<Vec<_>> = Rc::new(sources.iter().map(|(key, _, _)| key.clone()).collect());
    let visible_sources = sources.clone();
    let style = crate::thumbnails::Style::new(
        state.shell.gallery_dither,
        theme.colors.accent,
        theme.colors.surface,
    );
    let mut grid = col()
        .key("gallery-grid")
        .role("grid")
        .label("Gallery sources")
        .w_full()
        .px(GRID_PAD)
        .pt(if root_scope { 8.0 } else { 16.0 })
        .pb(GRID_PAD)
        .gap(GRID_GAP)
        .growth(GrowthSpec::default())
        .instant_changes()
        .focus_group()
        .virtual_rows(
            rows,
            CARD_HEIGHT,
            move |_: &State, index| {
                row_key(&keys[index * n..((index + 1) * n).min(keys.len())]).into()
            },
            move |s: &State, index| {
                let mut line = row().w_full().h(CARD_HEIGHT).gap(GRID_GAP).min_w(0.0);
                for (_, document, receipt) in sources.iter().skip(index * n).take(n) {
                    let receipt = receipt.as_deref().and_then(|id| s.import_feedback.get(id));
                    let tile = if let Some(document) = document {
                        card(s, document, width, theme)
                    } else if let Some(receipt) = receipt {
                        super::import_feedback::pending_card(s, receipt, width, theme)
                    } else {
                        continue;
                    };
                    line = line.child(if let Some(receipt) = receipt {
                        super::import_feedback::slot(receipt, tile)
                            .w(width)
                            .shrink()
                            .h(CARD_HEIGHT)
                    } else {
                        tile
                    });
                }
                line
            },
        )
        .on_visible_rows(move |s: &mut State, range| {
            // One extra row in either direction lets the small thumbnail worker stay
            // ahead without downloading artwork for the entire library.
            let start = range.start.saturating_sub(1) * n;
            let end = ((range.end + 1) * n).min(visible_sources.len());
            let documents = visible_sources[start.min(end)..end]
                .iter()
                .filter_map(|(_, document, _)| document.as_ref());
            let bookmarks: Vec<_> = documents
                .clone()
                .filter(|document| crate::x_bookmark_reader::is_x_bookmark(&document.source_key))
                .map(|document| document.id.clone())
                .collect();
            let changed = s.reader.x_previews.gallery_visible != bookmarks;
            s.reader.x_previews.gallery_visible = bookmarks;
            let wanted: Vec<_> = documents.map(|document| document.id.clone()).collect();
            s.gallery.visible = wanted.clone();
            s.request_gallery_images(wanted, style);
            changed
        });
    if state.gallery.grouping.landing() {
        grid = grid.animated_changes();
    }
    if count > 0
        && (state.gallery.pending_restore
            || state.gallery.pending_focus.is_some()
            || state.gallery.image_style != Some(style))
    {
        grid = grid.on_layout_tx(move |s: &mut State, _, tx| {
            if s.gallery.image_style != Some(style) {
                s.request_gallery_images(s.gallery.visible.clone(), style);
            }
            if s.gallery.pending_restore {
                s.gallery.pending_restore = false;
                let offset = s.gallery.scroll.get();
                tx.scroll_to_instant("gallery-scroll", offset[0], offset[1]);
                if let Some(id) = &s.reader.selected {
                    tx.focus(format!("gallery-doc-{id}"), s.gallery.restore_by_keys);
                }
            }
            if let Some(id) = s.gallery.pending_focus.take() {
                tx.focus(format!("gallery-doc-{id}"), true);
            }
        });
    }
    let scroll = state.gallery.scroll.clone();
    let mut content = col()
        .key("gallery-scroll")
        .instant_changes()
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| scroll.set(position.offset))
        .children(super::gallery_collections::build(state, theme, n, width));
    if count > 0 {
        content = content
            .children(root_scope.then(|| sources_heading(state, count, searching, theme)))
            .child(grid);
    } else {
        // Empty results have no virtual rows to announce an empty viewport.
        content = content.on_layout(move |s: &mut State, _| {
            s.gallery.visible.clear();
            s.request_gallery_images(Vec::new(), style);
        });
        let trash = state.library.trash;
        let local = state.is_local_library();
        let loading = (state.sync.syncing || local && state.connection.busy)
            && state.library.documents.is_empty();
        let collection = !trash && state.library.active_collection().is_some();
        let filtered = !trash && state.library.filter.is_some();
        let empty_library = !trash && !loading && !searching && !collection && !filtered && !all_assigned;
        content = content.child(
            col()
                .key("gallery-empty")
                .w_full()
                .padding(GRID_PAD)
                .gap(16.0)
                .child(
                    text(if state.library.trash {
                        "Trash is empty."
                    } else if loading {
                        "Loading your library…"
                    } else if searching {
                        "No sources match your search here."
                    } else if collection {
                        "No sources match this collection’s rules yet."
                    } else if filtered {
                        "No sources match this filter yet."
                    } else if all_assigned {
                        "No unassigned sources."
                    } else {
                        "Nothing saved here yet."
                    })
                    .font(theme.type_.body_large)
                    .color(theme.colors.text)
                    .wrap(),
                )
                .children((local && empty_library).then(|| {
                    text("Drop or paste a PDF, Word document, PowerPoint deck, image, Markdown or text file.")
                        .font(theme.type_.body)
                        .color(theme.colors.muted)
                        .wrap()
                }))
                .children(
                    (!loading && (searching || trash || (!local && !(collection || filtered)))).then(|| {
                        Button::new(if trash {
                            "Back to Library"
                        } else if searching {
                            "Clear search"
                        } else {
                            "Add link"
                        })
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(move |s: &mut State, tx| {
                            if trash {
                                crate::commands::Command::Library.run(s, tx);
                            } else if searching {
                                s.search = Default::default();
                                tx.instant();
                            } else {
                                crate::commands::Command::AddLink.run(s, tx);
                            }
                        })
                        .build(&theme.kit)
                        .key("gallery-empty-action")
                    }),
                ),
        );
    }
    let content = super::gallery_drag::viewport(state, content);
    let scope = col()
        .key(format!("gallery-scope-{}-{}", state.library.trash, state.library.scope()))
        .grow(1.0)
        .min_h(0.0)
        .w_full();
    let scope = if let Some(origin) = state.gallery.collection_origin.as_ref()
        .filter(|_| state.can_go_back_to_collections())
    {
        scope
            .matched(crate::gallery::collection_match(&origin.id))
            .matched_surface()
            .animated_changes()
            .motion(crate::gallery::ZOOM_IN)
            .fill(theme.colors.page)
            .radius(theme.radius.lg)
            .clip_rounded(theme.radius.lg)
            .transition(rune::Transition::none())
    } else if state.gallery.returning_surface() {
        scope.instant_changes().transition(rune::Transition::none())
    } else {
        scope
            .instant_changes()
            .transition(crate::gallery::fade())
            .enter_delay(crate::gallery::PANE_ENTER_DELAY)
    };
    let scope = if root_scope {
        scope.flight_opacity(&state.gallery.collection_progress, [0.86, 0.58])
    } else {
        scope
    };
    let gallery = col()
        .key("library-gallery")
        .role("region")
        .label("Library gallery")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme.colors.page)
        .transition(rune::Transition::none())
        .on_layout_tx(|s: &mut State, [_, _, width, _], tx| {
            s.gallery.width = width;
            tx.live_only();
        })
        .child(scope.children((!root_scope).then(|| header(state, count, theme))).child(content));
    super::gallery_drag::overlay(state, gallery, theme)
}

pub(super) fn thumbnail(
    state: &State, document: &crate::client::Document, url: &str, theme: &ResolvedTheme,
) -> Option<rune::Image> {
    let library_style = crate::thumbnails::Style::new(
        state.shell.gallery_dither,
        theme.colors.accent,
        theme.colors.surface,
    );
    let style = crate::gallery::artwork_style(document, library_style);
    state
        .images
        .as_ref()?
        .get_snapshot(&crate::image_store::Key::thumbnail(url.to_owned(), style))
        .image
}

pub(super) fn source_card_face(
    state: &State,
    document: &crate::client::Document,
    width: f32,
    selected: bool,
    theme: &ResolvedTheme,
    match_id: Option<String>,
) -> El {
    let document_type = document.document_type();
    let social = document_type.kind.is_social();
    let title = super::source::display_title(state, document);
    let label = document_type.label();
    let source = if document_type.kind == DocumentKind::WebArticle {
        document.source_url.as_deref().and_then(super::source::http_host)
            .map_or_else(|| label.to_owned(), |host| format!("{label} · {host}"))
    } else {
        label.to_owned()
    };
    // A declared cover keeps its fixed image layout while pixels are pending.
    // Documents without a cover use their actual source as the card's content.
    let imported = state.imported_image_key(document);
    let bookmark_cover = social.then(|| state.reader.x_previews.get(document))
        .flatten()
        .and_then(|preview| preview.post.presentation.cover())
        .map(|image| crate::assets::x_image_key(&image.url));
    let url = imported.as_deref().or_else(|| crate::gallery::thumbnail_url(document));
    let has_cover = url.is_some();
    let cover = url.filter(|_| !social).map(|url| {
        let mut cover = el()
            .key("gallery-cover")
            .w_full()
            .h(156.0)
            .fill(theme.colors.code_bg)
            .radius(theme.radius.md)
            .clip_rounded(theme.radius.md);
        let image = if imported.is_some() {
            state.image_snapshot(url).image
        } else {
            thumbnail(state, document, url, theme)
        };
        if let Some(image) = image {
            let fit = if document_type.fits_cover() {
                rune::SurfaceFit::Fit
            } else {
                rune::SurfaceFit::Fill
            };
            cover = cover.child(
                el().key("gallery-cover-image")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pixels_fit(image.pixels(), fit),
            );
        } else if imported.is_some() {
            cover = cover.center().child(
                rune::icon(&super::icons::IMAGE, 24.0)
                    .color(theme.colors.muted)
                    .a11y_hidden(),
            );
        }
        cover
    });
    let mut metadata = row().w_full().gap(8.0).center_y().child(
        text(source)
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .truncate()
            .grow(1.0)
            .min_w(0.0),
    );
    if let Some(date) = super::source::display_date(document.created_at) {
        metadata = metadata.child(
            text(date)
                .font(theme.type_.caption)
                .color(theme.colors.muted),
        );
    }
    let face = col().w_full().h_full();
    let mut content = if social {
        face
    } else {
        super::surfaces::panel(face.padding(12.0).gap(12.0), theme).border(
            0.5,
            if selected {
                theme.colors.accent.alpha(0.5)
            } else {
                theme.surface.border
            },
        )
    };
    if let Some(cover) = cover {
        content = content.child(cover);
        if state
            .capture
            .imports
            .get(&document.id)
            .is_some_and(crate::capture::Import::loading)
        {
            content = content.child(
                crate::effects::loading(
                    theme.colors.accent,
                    theme.colors.muted,
                    theme.colors.surface,
                )
                .pin(None, Some(20.0), Some(20.0), None),
            );
        }
    } else if !social {
        content = content.child(crate::effects::dither_corner(
            theme.colors.accent,
            theme.colors.surface,
            theme.surface.radius,
        ));
    }
    let title = text(title)
        .key("gallery-card-title")
        .font(theme.type_.row_title)
        .color(theme.colors.text)
        .wrap()
        .max_lines(2)
        .w_full();
    if let Some(id) = match_id {
        content = content
            .key("gallery-card-face")
            .animated_changes()
            .matched(id)
            .motion(crate::gallery::ZOOM_OUT)
            .transition(rune::Transition::none());
    }
    if social {
        let size = super::x_content::CardSize::Tile;
        let footer = row().w_full().child(el().grow(1.0))
            .children(super::source::display_date(document.created_at).map(|date| {
                text(date).font(theme.type_.caption).color(theme.colors.muted).truncate()
            }));
        let card = super::x_content::post_card(
            state, document, theme, size, super::x_content::gallery_body(state, document, width, theme),
            social_cover(state, document, bookmark_cover.as_deref(), theme),
            footer,
        ).h_full();
        return content.child(if selected {
            card.border(1.0, theme.colors.accent.alpha(0.7))
        } else {
            card
        });
    }
    content = content.child(title);
    content = if has_cover {
        content.child(el().grow(1.0))
    } else {
        content.child(super::gallery_preview::build(state, document, width, theme).instant_changes())
    };
    content.child(metadata)
}

fn social_cover(state: &State, document: &crate::client::Document, bookmark: Option<&str>, theme: &ResolvedTheme) -> Option<El> {
    let frame = if let Some(url) = bookmark {
        state.image_snapshot(url).image
    } else {
        crate::gallery::thumbnail_url(document).and_then(|url| thumbnail(state, document, url, theme))
    }?;
    Some(el().key("x-social-cover")
        .w_full().h(106.0)
        .radius(theme.radius.md)
        .clip_rounded(theme.radius.md)
        .pixels_fit(frame.pixels(), rune::SurfaceFit::Fill))
}

fn card(
    state: &State,
    document: &crate::client::Document,
    width: f32,
    theme: &ResolvedTheme,
) -> El {
    let title = super::source::display_title(state, document);
    let selected = state.reader.selected.as_ref() == Some(&document.id);
    let keyboard_id = document.id.clone();
    let menu_id = document.id.clone();
    let dark = theme.colors.page.r < 0.2;
    let lift = state.gallery.lift(&document.id);
    let lifted = col()
        .key("gallery-card-presentation")
        .w_full()
        .h_full()
        .live_offset(lift.smooth(rune::Spring::new(0.4, 0.0)))
        .child(source_card_face(
            state,
            document,
            width,
            selected,
            theme,
            Some(crate::gallery::document_match(
                &state.library.scope(),
                &document.id,
            )),
        ))
        .child(crate::effects::card_glow(theme.colors.accent, dark));
    let tile = col()
        .key(format!("gallery-doc-{}", document.id))
        .w(width)
        .shrink()
        .h(CARD_HEIGHT)
        .min_w(0.0)
        .radius(theme.surface.radius)
        .hover_group()
        .hover_group_focus()
        .hover_held(
            state
                .document_menu
                .as_ref()
                .is_some_and(|menu| menu.id == document.id),
        )
        .hover_motion(rune::Spring::new(0.4, 0.0), rune::Spring::new(0.25, 0.0))
        .on_hover_change_any(move |inside, tx| {
            lift.set([0.0, if inside { -2.0 } else { 0.0 }]);
            tx.live_only();
        })
        .role("button")
        .label(title)
        .help(format!("{title}\n{}", super::source::metadata(document, document.document_type())))
        .focus_selected(selected)
        .focusable(true)
        .on_secondary_press(move |s: &mut State, point, tx| {
            s.open_document_menu(menu_id.clone(), format!("gallery-doc-{menu_id}"), point, tx);
        })
        .focus_ring(2.0, 2.0, theme.colors.focus)
        .press_scale(0.995)
        .on_key(move |s: &mut State, event, tx| {
            if event.mods != rune::Mods::default() {
                return false;
            }
            let entries = s.gallery_entries();
            let ids: Vec<_> = entries.iter().filter_map(|entry| match entry {
                LibraryEntry::Document(document, _) => Some(document.id.clone()),
                _ => None,
            }).collect();
            let Some(index) = ids.iter().position(|id| id == &keyboard_id) else {
                return false;
            };
            let n = columns(s.gallery.width);
            let next = match event.key {
                rune::Key::Left => index.saturating_sub(1),
                rune::Key::Right => (index + 1).min(ids.len() - 1),
                rune::Key::Up => index.saturating_sub(n),
                rune::Key::Down => (index + n).min(ids.len() - 1),
                rune::Key::Home => 0,
                rune::Key::End => ids.len() - 1,
                _ => return false,
            };
            if let Some(row) = crate::gallery::entry_row(s, |entry| {
                matches!(entry, LibraryEntry::Document(document, _) if document.id == ids[next])
            }) {
                tx.scroll_into_view_in("gallery-scroll", row);
            }
            tx.focus(format!("gallery-doc-{}", ids[next]), true);
            s.gallery.pending_focus = Some(ids[next].clone());
            tx.instant();
            true
        })
        ;
    super::gallery_drag::card(state, document, tile, lifted, theme)
}
