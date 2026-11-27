use crate::{
    State,
    document_type::{DocumentKind, DocumentType, FileKind},
    theme::ResolvedTheme,
};
use rune::{El, GrowthSpec, ScrollFade, ScrollSpec, Spring, col, el, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Markdown, ScrollBar};

pub(super) const EDGE_FADE: f32 = 24.0;

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    overlays: &mut Vec<El>,
    reduced: bool,
) -> El {
    let reader = col()
        .key("source-reader")
        .role("main")
        .label("Document reader")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(theme.colors.reader_bg);
    let Some(document) = state.reader.selected.as_ref().and_then(|id| {
        state
            .library
            .documents
            .iter()
            .find(|document| &document.id == id)
    }) else {
        return reader.center().child(
            text(
                if state.library.trash && state.library.visible_documents().next().is_none() {
                    "Trash is empty."
                } else if (state.sync.syncing || state.is_local_library() && state.connection.busy)
                    && state.library.documents.is_empty()
                {
                    "Loading your library…"
                } else if state.library.active_collection().is_some()
                    && state.library.visible_documents().next().is_none()
                {
                    "No sources match this collection yet."
                } else if state.library.filter.is_some()
                    && state.library.visible_documents().next().is_none()
                {
                    "No sources match this filter yet."
                } else if state.library.visible_documents().next().is_none() {
                    "Nothing saved in this workspace yet."
                } else {
                    "Select a source to read."
                },
            )
            .font(theme.type_.empty)
            .color(theme.colors.muted)
            .wrap()
            .padding(theme.space.settings_pad),
        );
    };
    let document_type = document.document_type();
    let recording = document_type.has_recording_view();
    let recording_ready = recording && state.reader.selected == state.meeting.document_id;
    let image_document = document_type.kind == DocumentKind::File(FileKind::Image);
    let summary_view = !image_document && state.ai.view == crate::ai::AiView::Summary;
    let cleaned_view = !image_document && !recording && !summary_view && state.ai.show_cleaned;
    state.find.begin(&format!(
        "{}:{}:{summary_view}:{cleaned_view}:{}",
        document.id, document.source_key, state.meeting.show_transcript
    ));
    let reading_key = state.selected_reader_key();
    let map_context = format!(
        "{}:{}:{summary_view}:{cleaned_view}:{}",
        document.id, document.source_key, state.meeting.show_transcript
    );
    state.reader.minimap.begin(&map_context);
    let x_bookmark = crate::x_bookmark_reader::is_x_bookmark(&document.source_key);
    let x_preview = state.reader.x_previews.get(document);
    let x_kind = document_type.kind.x_kind();
    let social = document_type.kind.is_social() && !summary_view && !cleaned_view;
    let mut social_media = Vec::new();
    let document_id = document.id.clone();
    let mut article = col()
        .key("source-article")
        .role("article")
        .label("Document article")
        .w_full()
        .gap(theme.reader.title_gap);
    if !summary_view {
        article = article.on_link_hover(move |s: &mut State, link, tx| {
            s.body_link_hover(&document_id, link, tx)
        });
    }
    let imported = state.imported_image_key(document);
    let cover_url = imported.as_deref().or_else(|| crate::gallery::thumbnail_url(document));
    let mut metadata = if social {
        super::source::date_and_source(document)
    } else {
        super::source::metadata(document, document_type)
    };
    if !social {
        let title = state.find.plain("title", super::source::display_title(state, document), theme)
            .key("source-title")
            .font(theme.type_.reader_title)
            .color(theme.colors.heading)
            .wrap();
        article = article.child(title);
        let author = document.x_content.as_ref().and_then(|content| content.author.as_deref())
            .or_else(|| x_preview.map(|preview| preview.post.author.as_str()));
        if let Some(author) = author {
            metadata = format!("{author} · {metadata}");
        }
    }
    let metadata = row()
        .key("source-metadata")
        .center_y()
        .gap(theme.reader.header_gap)
        .child(
            text(metadata)
                .font(theme.type_.reader_meta)
                .color(theme.colors.muted)
                .wrap(),
        );
    let social_footer = if social {
        Some(if document_type.link_only {
            el()
        } else {
            row().w_full().gap(theme.space.sm).center_y()
                .child(metadata.grow(1.0))
                .children(super::x_content::open_original(state, document, theme))
        })
    } else {
        article = article.child(metadata);
        None
    };
    article = article.growth(rune::GrowthSpec::default());
    #[cfg(target_os = "macos")]
    if crate::office_preview::path(state, document).is_some() {
        let preview = el()
            .key(crate::office_preview::SLOT)
            .role("group")
            .label("Document preview")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .transition(rune::Transition::none());
        return reader.child(
            col().key(reading_key)
                .grow(1.0).min_h(0.0)
                .focusable(true).no_focus_ring()
                .role("document").label("Read document")
                .child(scroll_content(article.grow(1.0).min_h(0.0).child(preview), theme)
                    .grow(1.0).min_h(0.0)),
        );
    }
    let book_cover = state.book_cover_image_key().map(|key| state.image_snapshot(&key));
    #[cfg(target_os = "macos")]
    let youtube_player = super::youtube::build(state, document, cover_url, theme);
    #[cfg(not(target_os = "macos"))]
    let youtube_player: Option<El> = None;
    let has_youtube_player = youtube_player.is_some();
    article = article.children(youtube_player);
    if let Some(cover) = &book_cover
        && cover.phase != crate::image_store::Phase::Failed
    {
        let mut frame = el()
            .key("source-cover-slot")
            .w(172.0)
            .h(248.0)
            .radius(theme.reader.hero_radius)
            .transition(rune::Transition::none());
        if let Some(image) = &cover.image {
            frame = frame.child(
                el().key("source-cover")
                    .role("image")
                    .label("Book cover")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(theme.reader.hero_radius)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
            );
        }
        article = article.child(frame);
    }
    if !image_document && !social && let Some(overview) = super::overview::build(state, theme) {
        article = article.child(overview);
    }
    if recording_ready {
        article = article.child(super::recorder_card::build(state, theme, reduced));
    } else if let Some(cover) = x_preview.and_then(|preview| preview.post.presentation.cover()) {
        let cover = x_image(state, cover, true, theme);
        if social {
            social_media.push(cover);
        } else {
            article = article.child(cover);
        }
    } else if !recording && !has_youtube_player && book_cover.is_none()
        && let Some(url) = cover_url
    {
        // The hero has a fixed display ratio, independent of decoded pixels.
        // Reserve that space on source entry so a late image cannot insert a
        // full-width row above the passage the user already started reading.
        let hero = state.image_snapshot(url);
        let mut cover = el()
            .key("source-cover-slot")
            .w_full()
            .aspect_ratio(theme.reader.hero_ratio)
            .radius(theme.reader.hero_radius)
            .transition(rune::Transition::none());
        if imported.is_none() {
            cover = cover.fill(theme.colors.code_bg);
        }
        let frame = hero.image.or_else(|| {
            if state.gallery.reading && imported.is_none() {
                super::gallery::thumbnail(state, document, url, theme)
            } else {
                None
            }
        });
        if hero.dimensions.is_some() || frame.is_some() {
            // Eviction retains dimensions and the same image identity. Unknown
            // replacement URLs have only the reserved slot until ready.
            let mut image = el()
                .key("source-cover")
                .role("image")
                .label(if imported.is_some() { "Saved image" } else { "Cover image" })
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(theme.reader.hero_radius)
                .transition(rune::Transition::none());
            if let Some(frame) = frame {
                let fit = if imported.is_some() || document_type.fits_cover() {
                    rune::SurfaceFit::Fit
                } else {
                    rune::SurfaceFit::Fill
                };
                image = image.pixels_fit(frame.pixels(), fit);
            }
            cover = cover.child(image);
        } else if imported.is_some() && hero.phase == crate::image_store::Phase::Failed {
            cover = cover.center().child(
                text("Image preview unavailable")
                    .font(theme.type_.body)
                    .color(theme.colors.muted),
            );
        }
        let cover = cover.clip_rounded(theme.reader.hero_radius);
        if social {
            social_media.push(cover);
        } else {
            article = article.child(cover);
        }
    }
    let body = if x_bookmark {
        x_preview.map(|preview| preview.markdown.as_str())
    } else if cleaned_view {
        state.ai.cleaned_transcript.as_deref()
    } else {
        state.reader.source.as_deref()
    };
    let content_body = if summary_view && !x_bookmark {
        super::ai::summary_content(state, theme, overlays)
    } else if state.reader.selected == state.meeting.document_id
        && super::document_content::has_insights(state)
        && !cleaned_view
    {
        super::meeting_cards::content(state, theme, reduced)
    } else if recording {
        super::meeting_cards::pending(state, theme)
    } else if document_type.has_transcript_view() && !state.reader.transcript_open {
        transcript_entry(state, theme)
    } else if cleaned_view && body.is_none() {
        col()
            .w_full()
            .gap(8.0)
            .child(
                text(if state.ai.offline {
                    "This transcript isn’t saved on this Mac."
                } else if state.ai.error.is_some() && !state.ai.loading {
                    "Couldn’t load this transcript."
                } else {
                    "Loading cleaned transcript…"
                })
                .key("cleaned-transcript-loading")
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .wrap(),
            )
            .children(state.ai.error.is_some().then(|| {
                Button::new("Try again")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(State::refresh_ai)
                    .build(&theme.kit)
                    .key("cleaned-transcript-retry")
            }))
    } else {
        match body {
            Some(source) if !source.trim().is_empty() => {
                // Both pixels and intrinsic size come from the same store entry.
                // A known image keeps its box while evicted pixels reload from disk.
                let frames = std::rc::Rc::new(
                    state
                        .images
                        .as_ref()
                        .map(|store| {
                            store.presentation_images(crate::image_store::Consumer::Reader)
                        })
                        .unwrap_or_default(),
                );
                let pictures = frames.clone();
                let mut highlights: Vec<_> = if !summary_view && !cleaned_view {
                    state
                        .annotations
                        .items
                        .iter()
                        .filter_map(|item| {
                            let raw = state.reader.sources.get(&document.id)?.1.as_str();
                            if item.source_key != document.source_key
                                || raw.get(item.anchor.start..item.anchor.end)? != item.anchor.exact
                            {
                                return None;
                            }
                            let display = state
                                .reader
                                .source_mapping
                                .as_ref()?
                                .display_range(item.anchor.start..item.anchor.end)?;
                            let active = (state.annotations.attached_open
                                || state.annotations.open
                                || state.annotations.lens_highlight.as_ref() == Some(&item.id))
                                && state.annotations.selected.as_ref() == Some(&item.id);
                            let mut paint = rune_kit::markdown::Highlight::new()
                                .bg(super::annotations::ink(&item.color).alpha(if active {
                                    0.30
                                } else {
                                    0.20
                                }))
                                .key(format!("annotation-{}", item.id));
                            if active {
                                paint = paint
                                    .ring(super::annotations::ink(&item.color).alpha(0.6), 0.5);
                            }
                            Some((display, paint))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if !summary_view
                    && !cleaned_view
                    && state.annotations.attached_open
                    && let Some(pending) = &state.annotations.pending_note
                    && pending.source_key == document.source_key
                    && state
                        .reader
                        .sources
                        .get(&document.id)
                        .is_some_and(|(_, raw)| {
                            raw.get(pending.anchor.start..pending.anchor.end)
                                == Some(pending.anchor.exact.as_str())
                        })
                    && let Some(display) = state
                        .reader
                        .source_mapping
                        .as_ref()
                        .and_then(|m| m.display_range(pending.anchor.start..pending.anchor.end))
                {
                    highlights.push((
                        display,
                        rune_kit::markdown::Highlight::new()
                            .bg(super::annotations::ink("yellow").alpha(0.25))
                            .key("pending-note-anchor"),
                    ));
                }
                let mut highlights: Vec<_> = highlights
                    .into_iter()
                    .map(|(range, paint)| (vec![range], paint))
                    .collect();
                highlights.extend(state.find.markdown("source", source, theme));
                if let Some(anchor) = state.active_search_passage()
                    && !x_bookmark && !summary_view && !cleaned_view
                    && let Some(display) = state.reader.source_mapping.as_ref().and_then(|m| m.display_range(anchor.range.clone()))
                {
                    highlights.extend(state.search_passage_highlight(source, display, theme));
                }
                state.reader.minimap.markdown("source-markdown", source);
                Markdown::new(source)
                    .highlights(highlights)
                    .style(theme.markdown_style(state.appearance.reader))
                    .selectable(true)
                    .images(move |url| pictures.get(url).map(|frame| frame.image.clone()))
                    .image_frame(move |image, frame| match frames.get(frame.src) {
                        Some(presentation) => {
                            let [w, h] = presentation.dimensions;
                            image.max_w(w as f32).aspect_ratio(w as f32 / h as f32)
                        }
                        None => image,
                    })
                    .on_link(|_: &mut State, url| crate::client::open_link(url))
                    .build(&theme.kit)
                    .key("source-markdown")
                    .on_selection_change(move |s: &mut State, change, tx| {
                        if x_bookmark || s.ai.view != crate::ai::AiView::Source || s.ai.show_cleaned
                        {
                            return;
                        }
                        let released = s.annotations.selection_dragging && !change.dragging();
                        s.annotations.selection_dragging = change.dragging();
                        let selection = change.selection();
                        let range = selection.and_then(|value| {
                            let source = s.reader.source.as_deref()?;
                            let display = rune_kit::markdown::selection_source_range(
                                source,
                                "source-markdown",
                                value,
                            )?;
                            s.reader.source_mapping.as_ref()?.source_range(display)
                        });
                        let quote = selection
                            .map(|value| value.text().to_owned())
                            .unwrap_or_default();
                        s.annotation_selection(range, quote, tx);
                        // Only pointer release reveals the toolbar with presence.
                        // Keyboard/programmatic selection and native drag painting stay direct.
                        if released && s.annotations.selection.is_some() {
                            tx.animated();
                        }
                    })
                    .on_pointer_down_capture(|s: &mut State, pointer, tx| {
                        let point = pointer.window();
                        s.annotations.pointer = Some([point.x, point.y]);
                        tx.live_only();
                    })
                    .on_background_press_tx(State::annotation_press)
            }
            None if x_bookmark
                && document.trashed_at.is_none()
                && !state.reader.x_previews.unavailable(&document.id)
                && state.reader.x_previews.error.is_none() => el(),
            _ => status(state, document, document_type, theme),
        }
    };
    let mut content = col()
        .key("document-content")
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .children((!image_document).then(|| {
            super::document_content::controls(
                state,
                theme,
                if recording_ready {
                    super::meeting_cards::actions(state, theme)
                } else {
                    el()
                },
            )
        }));
    if !summary_view && !cleaned_view {
        if let Some(page) = state.pdf_search_page(document) {
            content = content.child(text(format!("Page {page}"))
                .key("pdf-search-page").font(theme.type_.small).color(theme.colors.muted));
        }
        if let Some(reason) = state.pdf_reading(document)
            .and_then(|pdf| pdf.coverage.reason.as_deref())
        {
            content = content.child(text(reason.to_owned()).key("pdf-extraction-coverage")
                .font(theme.type_.small).color(theme.colors.muted).wrap());
        }
    }
    if !image_document && !recording
        && !summary_view
        && let Some(controls) = super::ai::cleanup_controls(state, document, theme)
    {
        content = content.child(controls);
    }
    if let Some(preview) = x_preview {
        for image in preview.post.presentation.images.iter().skip(1) {
            let image = x_image(state, image, false, theme);
            if social {
                social_media.push(image);
            } else {
                article = article.child(image);
            }
        }
    }
    article = if let Some(footer) = social_footer {
        let make_card = |body, media, footer| super::x_content::post_card(
            state, document, theme, super::x_content::CardSize::Reader, body, media, footer,
        ).key("x-social-reader");
        if x_kind == Some(crate::client::XKind::Thread) {
            let opening = super::x_content::first_thread_post(state, document)
                .map(|post| super::gallery_preview::excerpt(post, &document.title))
                .unwrap_or_default();
            let preview = Markdown::new(&opening)
                .style(theme.markdown_style(state.appearance.reader))
                .selectable(false)
                .copy_source(false)
                .build(&theme.kit)
                .key("x-thread-opening");
            article.child(make_card(preview, social_media, footer)).child(content.child(content_body))
        } else {
            if !document_type.link_only
                && state.reader.related_for.as_ref().is_some_and(|(id, key)| id == &document.id && key == &document.source_key)
            {
                social_media.extend(super::x_content::linked_article(state, theme));
            }
            let card = make_card(content_body, social_media, footer);
            if document_type.link_only { article.child(card) } else { article.child(content).child(card) }
        }
    } else {
        article.child(content.child(content_body))
    };
    if !x_bookmark && !recording && !summary_view && !cleaned_view {
        article = article.children(super::related::build(state, theme, overlays));
    }
    // Attach a layout callback only for a typography change. Scrolling itself
    // records cells below and never rebuilds the article tree.
    if !cleaned_view && state.reader.reflow_fraction.is_some() {
        let scroll_key = reading_key.clone();
        let padding = theme.space.reader_top + theme.space.reader_bottom;
        article = article
            .instant_changes()
            .on_layout_tx(move |s: &mut State, rect, tx| {
                if let Some(fraction) = s.reader.reflow_fraction.take() {
                    let maximum = (rect[3] + padding - s.reader.viewport_height.get()).max(0.0);
                    let offset = fraction * maximum;
                    s.reader.scroll.set([0.0, offset]);
                    tx.scroll_to_instant(&scroll_key, 0.0, offset);
                }
            });
    }
    let scroll = if cleaned_view {
        state.ai.cleaned_scroll.clone()
    } else {
        state.reader.scroll.clone()
    };
    let max_scroll = if cleaned_view {
        state.ai.cleaned_max_scroll.clone()
    } else {
        state.reader.max_scroll.clone()
    };
    let viewport_height = state.reader.viewport_height.clone();
    let minimap = state.reader.minimap.clone();
    let scroll_context = map_context.clone();
    let dock_clearance = if recording_ready && !state.meeting.notes_open {
        rune::memo::layout_size("document-note-pill").map_or(64.0, |r| r[1])
            + super::note_pill::DOCK_INSET
    } else {
        0.0
    };
    let dock_feather = 32.0;
    let reveal_margin = if dock_clearance > 0.0 {
        dock_clearance + dock_feather
    } else {
        EDGE_FADE
    };
    let viewport = col()
        .key(reading_key)
        .grow(1.0)
        .min_h(0.0)
        .focusable(true)
        .no_focus_ring()
        .role("document")
        .label("Read document")
        .on_key(|s: &mut State, event, tx| {
            if event.key == rune::Key::Escape && s.unfurls.hover.is_some() {
                s.dismiss_unfurl();
                tx.instant();
                return true;
            }
            false
        })
        .scroll(ScrollSpec {
            stick_bottom: recording_ready
                && !summary_view
                && !cleaned_view
                && state.meeting.phase.capturing()
                && !state.meeting.show_transcript
                && state.ai.view == crate::ai::AiView::Source
                && state.meeting_notes.target.is_none()
                && state.meeting_notes.following,
        })
        .scroll_fade(ScrollFade::strength(EDGE_FADE))
        .scroll_margin(if state.find.open {
            reveal_margin.max(52.0)
        } else {
            reveal_margin
        })
        .on_scroll_offset(move |position| {
            scroll.set(position.offset);
            max_scroll.set(position.max);
            viewport_height.set(position.viewport[1]);
            minimap.follow(&scroll_context, position);
        })
        .child(
            scroll_content(super::annotation_margin::flow(state, article, theme), theme)
                .pb(theme.space.reader_bottom.max(reveal_margin)),
        );
    let viewport = if recording_ready {
        viewport.on_drawn_layout_tx(|s: &mut State, rect, tx| {
            s.meeting.recorder_motion.viewport(rect);
            tx.live_only();
        })
    } else {
        viewport
    };
    reader
        .child(viewport.scroll_anchor().scroll_bar(&theme.kit))
        .children(super::reader_minimap::build(state, theme, &map_context, overlays))
        .children((dock_clearance > 0.0).then(|| {
            // An edge fade reaches zero only at the viewport edge. This dock
            // backdrop instead becomes opaque at the pill's top, keeping the
            // entire covered band clear, even beside the rounded pill.
            let height = dock_clearance + dock_feather;
            el().key("reader-dock-backdrop")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(height)
                .linear_gradient(
                    std::f32::consts::PI,
                    [
                        (0.0, theme.colors.reader_bg.alpha(0.0)),
                        (dock_feather / height, theme.colors.reader_bg),
                        (1.0, theme.colors.reader_bg),
                    ],
                )
                .inert()
                .a11y_hidden()
        }))
        .children(recording_ready.then(|| super::meeting_cards::notes(state, theme)))
        .children(super::reader_find::bar(state, theme))
}

fn transcript_entry(state: &State, theme: &ResolvedTheme) -> El {
    let mut actions = row().w_full().wrap().center_y().gap(8.0).child(
        Button::new("View transcript")
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(State::open_transcript)
            .build(&theme.kit)
            .key("transcript-open"),
    );
    if state.ai.has_cleaned_transcript || state.ai.cleaned_transcript.is_some() {
        actions = actions.child(
            Button::new("View cleaned transcript")
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(|s: &mut State, tx| s.show_cleaned_transcript(true, tx))
                .build(&theme.kit)
                .key("transcript-open-cleaned"),
        );
    }
    super::surfaces::inset(
        col()
            .key("transcript-entry")
            .w_full()
            .padding(theme.surface.padding)
            .gap(8.0)
            .child(
                text("Transcript")
                    .font(theme.type_.section)
                    .color(theme.colors.heading),
            )
            .child(
                text("Open a transcript when you want to read the recording in full.")
                    .font(theme.type_.body)
                    .color(theme.colors.muted)
                    .wrap(),
            )
            .child(actions),
        theme,
    )
}

pub(super) fn left_inset(theme: &ResolvedTheme) -> f32 {
    theme.space.reader_x.max(super::reader_minimap::READING_GUTTER)
}

pub(super) fn scroll_content(article: El, theme: &ResolvedTheme) -> El {
    // Rune reads a viewport's direct growth child to compute its presented
    // scroll extent. A nested disclosure alone cannot stop the scroll offset
    // clamping to the collapsed article before the fold finishes.
    col()
        .key("source-flow")
        .w_full()
        .items_center()
        // Reserve the rail's breathing room for short and long sources alike,
        // so the reading column never jumps when a minimap appears.
        .pl(left_inset(theme))
        .pr(theme.space.reader_x)
        .pt(theme.space.reader_top)
        .pb(theme.space.reader_bottom)
        .growth(GrowthSpec::default())
        .child(
            article
                .animate_layout()
                .fold_glide(Spring::new(0.24, 0.0))
                .fold_feather(12.0),
        )
}

fn command_button(
    state: &State,
    theme: &ResolvedTheme,
    command: crate::commands::Command,
    glyph: &'static rune::Icon,
    key: &str,
) -> El {
    let (label, _, shortcut, _) = command.metadata();
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(label)
        .help(label)
        .shortcut(shortcut)
        .disabled(!command.enabled(state))
        .on_press_tx(move |s: &mut State, tx| command.pointer(s, tx))
        .build(&theme.kit)
        .no_window_drag()
        .key(key)
}

fn navigation(state: &State, theme: &ResolvedTheme) -> El {
    use crate::commands::Command;
    let button = |command, glyph, key| command_button(state, theme, command, glyph, key);
    let key = "reader-toolbar";
    let tight = rune::memo::layout_size(key).is_none_or(|[w, _]| w < 440.0);
    let list_open = state.shell.sources.is_open();
    let toggle_label = if list_open {
        "Hide Sources"
    } else {
        "Show Sources"
    };
    let mut leading = row().no_window_drag().gap(theme.space.sm).center_y().child(
        IconButton::new(&super::icons::LIBRARY)
            .variant(IconButtonVariant::Ghost)
            .label(toggle_label)
            .help(toggle_label)
            .shortcut(Command::ToggleSources.metadata().2)
            .expanded(list_open)
            .disabled(!Command::ToggleSources.enabled(state))
            .on_press_tx(|s: &mut State, tx| Command::ToggleSources.pointer(s, tx))
            .build(&theme.kit)
            .key("sources-toggle")
            .no_window_drag(),
    );
    if !tight {
        leading = leading
            .child(button(
                Command::Previous,
                theme.kit.glyph.chevron_up,
                "previous-source",
            ))
            .child(button(
                Command::Next,
                theme.kit.glyph.chevron_down,
                "next-source",
            ));
    }
    leading
}

pub(super) fn toolbar(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    use crate::commands::Command;
    let recording = state.recording_document_selected();
    let mut actions = row().key("trailing").gap(4.0).center_y();
    if (recording || state.ai.view == crate::ai::AiView::Source)
        && !state.ai.show_cleaned
        && !state.library.trash
        && state.reader.selected.is_some()
    {
        actions = actions.child(super::annotations::notebook_button(state, theme));
    }
    if recording && state.reader.selected == state.meeting.document_id {
        actions = actions.child(super::meeting_cards::stop_when_offscreen(state, theme));
    }
    actions = actions.child(super::info::popover(state, theme, overlays));
    if state.original_url().is_some()
        || state
            .reader
            .selected
            .as_ref()
            .is_some_and(|id| state.originals.entries.contains_key(id))
    {
        actions = actions.child(command_button(
            state,
            theme,
            Command::Original,
            &super::icons::EXTERNAL,
            "open-original",
        ));
    }
    row()
        .key("reader-toolbar")
        .role("toolbar")
        .w_full()
        .min_w(0.0)
        .px(theme.space.md)
        .gap(theme.space.sm)
        .center_y()
        .window_drag()
        .child(
            row()
                .key("leading")
                .min_w(0.0)
                .shrink()
                .center_y()
                .child(navigation(state, theme)),
        )
        .children(state.library.trash.then(|| {
            text(format!(
                "Trash · {}",
                state.library.visible_documents().count()
            ))
            .font(theme.type_.label)
            .color(theme.colors.text)
            .min_w(0.0)
            .shrink()
            .truncate()
        }))
        .child(el().grow(1.0).a11y_hidden())
        .child(actions)
}

fn x_image(
    state: &State,
    media: &crate::x_bookmark_reader::Image,
    cover: bool,
    theme: &ResolvedTheme,
) -> El {
    let snapshot = state.image_snapshot(&crate::assets::x_image_key(&media.url));
    let ratio = media.width.zip(media.height)
        .map_or(theme.reader.hero_ratio, |(w, h)| w as f32 / h as f32)
        .clamp(0.85, 3.5);
    let mut frame = el()
        .key(if cover { "source-cover-slot".into() } else { format!("x-image-{}", media.url) })
        .w_full()
        .aspect_ratio(ratio)
        .radius(theme.reader.hero_radius)
        .fill(theme.colors.code_bg)
        .transition(rune::Transition::none());
    if let Some(image) = snapshot.image {
        frame = frame.child(
            el().key(if cover { "source-cover" } else { "attachment" })
                .role("image")
                .label(media.alt.as_deref().unwrap_or("Image from X post"))
                .absolute(0.0, 0.0)
                .w_full().h_full()
                .radius(theme.reader.hero_radius)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        );
    } else if snapshot.phase == crate::image_store::Phase::Failed {
        frame = frame.child(col().absolute(0.0, 0.0).w_full().h_full().center().child(
            text("Image couldn’t load").font(theme.type_.small).color(theme.colors.muted),
        ));
    }
    frame
}

/// These states describe what is known locally; upstream extraction stages are
/// deliberately not guessed from a missing body.
fn status(
    state: &State,
    document: &crate::client::Document,
    document_type: DocumentType,
    theme: &ResolvedTheme,
) -> El {
    if document_type.link_only {
        let x_post = document_type.kind.is_social();
        let extraction = state.import_feedback.document_receipt(&document.id);
        let extraction_error = extraction.and_then(|entry| entry.error.as_deref());
        return col()
            .key("source-status")
            .w_full()
            .gap(theme.space.md)
            .children((!x_post).then(||
                text("Saved link")
                    .key("source-status-title")
                    .font(theme.type_.label)
                    .color(theme.colors.text),
            ))
            .child(
                text(document.source_url.as_deref().unwrap_or_default())
                    .font(theme.type_.body)
                    .color(theme.colors.muted)
                    .wrap(),
            )
            .children(document.link_description.as_deref().map(|description| {
                text(description.to_owned()).key("saved-link-description")
                    .font(theme.type_.body).color(theme.colors.muted).wrap()
            }))
            .children(extraction_error.map(|error| {
                text(error.to_owned()).key("link-extraction-error")
                    .font(theme.type_.body).color(theme.colors.muted).wrap()
            }))
            .children(state.can_open_original(&document.id).then(|| {
                row().gap(theme.space.sm).child(
                    Button::new(if x_post { "Open on X" } else { "Open original" })
                        .variant(ButtonVariant::Outline)
                        .on_press_tx(crate::commands::Command::Original.metadata().3)
                        .build(&theme.kit)
                        .key("source-open-original"),
                ).children(extraction.filter(|entry| entry.retryable).map(|entry| {
                    let id = entry.id.clone();
                    Button::new("Retry extraction").variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |state: &mut State, tx| state.retry_link_import(&id, tx))
                        .build(&theme.kit).key("retry-link-extraction")
                }))
            }));
    }
    if let Some(import) = state.capture.imports.get(&document.id) {
        let title = match import.stage.as_str() {
            "completed" => "Downloading source…",
            "failed" | "cancelled" => "Couldn’t extract this link",
            "unavailable" => "Link saved",
            "queued" => "Waiting to extract…",
            _ => "Extracting link…",
        };
        let detail = import
            .error
            .as_deref()
            .unwrap_or("You can keep browsing. The source will appear here when it’s ready.");
        return col()
            .key("source-status")
            .w_full()
            .gap(theme.space.md)
            .children(import.loading().then(|| {
                crate::effects::loading(
                    theme.colors.accent,
                    theme.colors.muted,
                    theme.colors.reader_bg,
                )
                .size(72.0, 72.0)
            }))
            .child(
                text(title)
                    .key("source-status-title")
                    .font(theme.type_.label)
                    .color(theme.colors.text)
                    .wrap(),
            )
            .child(
                text(detail)
                    .font(theme.type_.body)
                    .color(theme.colors.muted)
                    .wrap(),
            )
            .children(document.link_description.as_deref().map(|description| {
                text(description.to_owned()).key("saved-link-description")
                    .font(theme.type_.body).color(theme.colors.muted).wrap()
            }))
            .children(import.error.is_some().then(|| {
                let id = document.id.clone();
                row().gap(theme.space.sm).child(
                    Button::new("Open original")
                        .variant(ButtonVariant::Ghost)
                        .on_press_tx(crate::commands::Command::Original.metadata().3)
                        .build(&theme.kit)
                        .key("source-open-original"),
                ).children((!state.is_local_library() && matches!(document.kind.as_str(), "web_article" | "github")).then(|| {
                    Button::new("Retry extraction").variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |state: &mut State, tx| state.retry_article(&id, tx))
                        .build(&theme.kit).key("retry-link-extraction")
                }))
            }));
    }
    let availability = state
        .reader
        .source_pending
        .get(&format!("{}:{}", document.id, document.source_key));
    let pending = availability.is_some();
    let file_without_text = document.source_key.starts_with("local:")
        && matches!(document_type.kind, DocumentKind::File(FileKind::Pdf | FileKind::Word | FileKind::Slides))
        && state.reader.source.as_ref().is_some_and(|source| source.trim().is_empty());
    let x_bookmark = crate::x_bookmark_reader::is_x_bookmark(&document.source_key);
    let x_unavailable = x_bookmark && state.reader.x_previews.unavailable(&document.id);
    let (title, detail, retry) = if x_bookmark && document.trashed_at.is_some() {
        (
            "Bookmark in Trash",
            "Restore this bookmark to read it.",
            false,
        )
    } else if x_unavailable {
        (
            "Post text unavailable",
            "Open the original on X or refresh your bookmarks from Import X Bookmarks.",
            false,
        )
    } else if let Some(error) = state
        .reader
        .x_previews
        .error
        .as_deref()
        .filter(|_| x_bookmark)
    {
        ("Couldn’t open this source", error, true)
    } else if availability == Some(&true) {
        (
            "Full article unavailable",
            "The website only provided a preview. Open the original article to read it.",
            false,
        )
    } else if pending && document.source_key.starts_with("document:") {
        (
            "No source text yet",
            "This document doesn’t have readable source text. Open the original or try again after adding content in Savit.",
            true,
        )
    } else if pending {
        (
            "Source unavailable",
            "Savit hasn’t received readable text for this source. You can try again or open the original.",
            true,
        )
    } else if file_without_text {
        ("No readable text found", "The original file is saved on this Mac.", false)
    } else if state.reader.source.is_some() {
        (
            "This source is empty",
            "The saved source contains no readable text.",
            false,
        )
    } else if state.reader.error.is_some() && state.sync.offline {
        (
            "This source isn’t saved on this Mac",
            "Reconnect to download it for offline reading.",
            true,
        )
    } else if let Some(error) = state.reader.error.as_deref() {
        ("Couldn’t open this source", error, true)
    } else if state.reader.fetching_source {
        (
            "Downloading source…",
            "Once saved, you can read it offline.",
            false,
        )
    } else {
        ("Opening saved source…", "", false)
    };
    let mut panel = col()
        .key("source-status")
        .w_full()
        .gap(theme.space.md)
        .child(
            text(title)
                .key("source-status-title")
                .font(theme.type_.label)
                .color(theme.colors.text)
                .wrap(),
        );
    if !detail.is_empty() {
        panel = panel.child(
            text(detail)
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .wrap(),
        );
    }
    if pending && !state.is_local_library() && matches!(document.kind.as_str(), "web_article" | "github")
        && document.source_url.is_some() && document.trashed_at.is_none()
    {
        let id = document.id.clone();
        panel = panel.child(
            Button::new("Retry extraction").variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |state: &mut State, tx| state.retry_article(&id, tx))
                .build(&theme.kit).key("retry-link-extraction"),
        );
    }
    let pdf_without_text = file_without_text && document_type.kind == DocumentKind::File(FileKind::Pdf);
    if (availability == Some(&true) || x_unavailable || pdf_without_text) && state.can_open_original(&document.id) {
        panel = panel.child(
            row().child(
                Button::new("Open original")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(crate::commands::Command::Original.metadata().3)
                    .build(&theme.kit)
                    .key("source-open-original"),
            ),
        );
    } else if retry {
        panel = panel.child(
            row().child(
                Button::new("Try again")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(State::retry_source)
                    .build(&theme.kit)
                    .key("source-retry"),
            ),
        );
    }
    panel
}
