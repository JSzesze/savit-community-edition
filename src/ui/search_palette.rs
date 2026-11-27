//! A list-first native palette; source context is available on demand.
use crate::{State, quick_search::Query, theme::{Accent, ResolvedTheme}};
use rune::{El, Span, Spring, SpringPair, TextStyle, Transition, col, el, icon, row, text};

use rune_kit::{
    Button, ButtonVariant, ControlSize, Markdown, MarkdownStyle, Placement, Select, TextInput,
};

const PALETTE_MOTION: SpringPair = SpringPair::new(Spring::new(0.16, 0.0), Spring::new(0.10, 0.0));
// Stay within the lightest backdrop blur pass at 2x display scale.
const BACKDROP_BLUR: f32 = 2.25;
const FOOTER_HEIGHT: f32 = 42.0;

fn result_text(
    value: &str,
    query: Option<&Query>,
    theme: &ResolvedTheme,
    key: &str,
    font: TextStyle,
    ink: rune::Color,
    background: rune::Color,
) -> El {
    let ranges = query.map_or_else(Vec::new, |query| query.ranges(value));
    // Version the anchor keys: geometry for an old query/string must never paint
    // over a new word while the layout read settles in the current commit.
    let version = rune::memo::digest(&(value, query.map(|q| &q.terms)));
    let scope = format!("{key}-{:016x}{:016x}", version.0, version.1);
    let marks = ranges
        .iter()
        .enumerate()
        .map(|(i, range)| {
            rune::TextHighlight::new(range.clone(), rune::Color::TRANSPARENT)
                .pad(2.0)
                .key(format!("{scope}-match-{i}"))
        })
        .collect::<Vec<_>>();
    let label = text(value)
        .key(format!("{key}-text"))
        .w_full()
        .min_w(0.0)
        .font(font)
        .color(ink)
        .truncate()
        .spans(
            ranges
                .iter()
                .map(|r| Span::new(r.start, r.end).bold().color(theme.colors.text))
                .collect::<Vec<_>>(),
        )
        .text_highlights(marks);
    let origin = rune::memo::layout(key);
    let mut result = el()
        .key(key)
        .w_full()
        .min_w(0.0)
        .clip_rounded(0.0)
        .instant_changes();
    for i in 0..ranges.len() {
        let bounds = rune::memo::layout(&format!("{scope}-match-{i}"));
        if let (Some(origin), Some(bounds)) = (origin, bounds) {
            result = result.child(
                crate::effects::search_match(
                    theme.colors.accent,
                    background,
                    theme.kit.dark,
                )
                .key(format!("search-match-fx-{key}-{i}"))
                .absolute(bounds[0] - origin[0], bounds[1] - origin[1])
                .size(bounds[2], bounds[3]),
            );
        }
    }
    // FX precede the single shaped text node. This preserves Unicode shaping,
    // truncation, accessible text, and glyph positions while decorating matches.
    result.child(label)
}

// Search snippets are source Markdown, not UI copy. Keep their readable words
// while stripping formatting and media, without parsing an unbounded payload.
fn snippet_text(source: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let bounded: String = source.chars().take(600).collect();
    let mut out = String::new();
    let mut image = false;
    for event in Parser::new(&bounded) {
        match event {
            Event::Start(Tag::Image { .. }) => image = true,
            Event::End(TagEnd::Image) => image = false,
            Event::Text(value) | Event::Code(value) if !image => out.push_str(&value),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::TableCell
                | TagEnd::TableRow,
            ) => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn passage_location(anchor: &crate::semantic_search::PassageAnchor) -> Option<String> {
    anchor.timestamp.map(|seconds| crate::meeting_view::clock(seconds as f64))
        .or_else(|| anchor.heading.clone())
}

fn matching_snippet(source: &str, query: &Query) -> Option<String> {
    let snippet = snippet_text(source);
    let first = query.ranges(&snippet).first()?.start;
    // Keep the match inside even the narrow list alongside a preview.
    let Some((start, _)) = snippet[..first].char_indices().rev().nth(21) else {
        return Some(snippet);
    };
    let start = snippet[start..first]
        .find(char::is_whitespace)
        .map_or(start, |space| start + space);
    Some(format!("…{}", snippet[start..].trim_start()))
}

pub(super) fn build(
    state: &State,
    theme: &ResolvedTheme,
    cx: &mut rune::Cx<State>,
    overlays: &mut Vec<El>,
) {
    if !state.quick.open {
        return;
    }
    let c = theme.colors;
    let presence = if cx.is_reduced_motion() {
        Transition::none()
    } else {
        Transition::opacity().springs(PALETTE_MOTION)
    };
    let mut compact_kit = theme.kit.clone();
    compact_kit.ty.ui = TextStyle::new(12.0, 400.0);
    compact_kit.ty.ui_medium = TextStyle::new(12.0, 500.0);
    let window = cx
        .layout_with("app-shell", |rect| [rect[2], rect[3]])
        .unwrap_or([780.0, 560.0]);
    let maximum_width: f32 = 920.0;
    let width = (window[0] - 48.0).max(0.0).min(maximum_width);
    let results_width = width * 0.43;
    // A visible result set and its excerpts/highlights are one snapshot. Keep
    // them together while the next query is debouncing or reading the store.
    let query = Query::parse(state.quick.presented_query()).unwrap_or_default();
    let mut picker_overlays = Vec::new();
    let mut options = vec![("All workspaces".to_owned(), None)];
    for workspace in &state.library.workspaces {
        let mut label = workspace.name.clone();
        let mut suffix = 2;
        while options.iter().any(|(name, _)| name == &label) {
            label = format!("{} ({suffix})", workspace.name);
            suffix += 1;
        }
        options.push((label, Some(workspace.id.clone())));
    }
    let names = options
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    let current = options
        .iter()
        .find(|(_, id)| id == &state.quick.workspace)
        .map(|(name, _)| name.as_str());
    let picker = Select::new("quick-scope", &names)
        .label("Search workspace")
        .current(current)
        .open(state.quick.workspace_open)
        .placement(Placement::BottomEnd)
        .on_toggle(|s: &mut State| s.quick.workspace_open = !s.quick.workspace_open)
        .on_close(|s: &mut State| s.quick.workspace_open = false)
        .on_choose(move |s: &mut State, name, tx| {
            if let Some((_, id)) = options.iter().find(|(label, _)| label == name) {
                s.quick.workspace = id.clone();
            }
            s.quick.workspace_open = false;
            s.quick_search_changed(tx);
            tx.focus("quick-query", true);
        })
        .build(&compact_kit, &mut picker_overlays);
    let input = TextInput::new(&state.quick.edit)
        .width(None)
        .height(60.0)
        .plain()
        .text_style(TextStyle::new(19.0, 400.0))
        .label("Search library")
        .placeholder("Search titles and passages…")
        .leading_icon(theme.kit.glyph.search)
        .leading_icon_size(19.0)
        .spellcheck(false)
        .active_descendant(
            state
                .quick
                .hit()
                .filter(|_| !state.quick.pending)
                .map(|hit| crate::quick_search::result_key(&hit.document.id)),
        )
        .on_edit(|s: &mut State| &mut s.quick.edit)
        .on_change(State::quick_search_changed)
        .on_key(State::quick_key)
        .build(&theme.kit)
        .key("quick-query");
    let header = row()
        .key("quick-search-header")
        .w_full()
        .center_y()
        .px(theme.space.md)
        .gap(theme.space.sm)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.border)
        .child(input.w(0.0).grow(1.0).min_w(0.0))
        .child(
            Button::new("Esc")
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .on_press(State::close_quick_search)
                .build(&compact_kit)
                .key("quick-close")
                .label("Close search"),
        );
    let recent = state.quick.presented_query().trim().is_empty();
    let count = state.quick.results.hits.len();
    let shown = if state.quick.error.is_some() {
        "Search".into()
    } else if recent {
        "Recent sources".into()
    } else if state.quick.initial_titles {
        "Matching titles".into()
    } else {
        match count {
            1 => "1 match".into(),
            crate::quick_search::LIMIT => format!("Top {count} matches"),
            _ => format!("{count} matches"),
        }
    };
    let scope = row()
        .w_full()
        .h(40.0)
        .px(theme.space.sm + theme.space.md)
        .center_y()
        .gap(theme.space.sm)
        .child(
            text(shown)
                .key("quick-coverage")
                .font(theme.type_.small)
                .color(c.muted)
                .truncate(),
        )
        .child(el().grow(1.0))
        .children((state.quick.pending && state.quick.has_presentation()
            && !(recent && state.quick.initial_titles)).then(|| {
            text("Searching…")
                .role("status")
                .font(theme.type_.small)
                .color(c.muted)
        }))
        .child(picker);
    let scroll = state.quick.scroll.clone();
    let mut list = col()
        .key("quick-results-scroll")
        // Search diffs are frequent discrete edits. Keep matching rows mounted
        // and avoid replaying presence/layout animations on every character.
        .instant_changes()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| scroll.set(position.offset))
        .px(theme.space.sm)
        .pb(theme.space.sm)
        .gap(2.0)
        .role("listbox")
        .label("Matching sources")
        .busy(state.quick.pending || state.quick.semantic_pending);
    if (state.quick.pending && !state.quick.has_presentation())
        || (state.quick.semantic_pending && state.quick.results.hits.is_empty() && state.quick.error.is_none())
    {
        list = list.child(message("Searching your library…", "quick-loading", theme));
    } else if let Some(error) = &state.quick.error {
        let mut notice = col()
            .padding(theme.space.sm + theme.space.md)
            .gap(theme.space.sm)
            .child(
                text(error)
                    .key("quick-error")
                    .role("alert")
                    .font(theme.type_.body)
                    .color(c.text)
                    .wrap(),
            );
        if Query::parse(&state.quick.edit.text).is_ok() {
            notice = notice.child(
                Button::new("Try again")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(State::quick_search_changed)
                    .build(&theme.kit)
                    .key("quick-retry"),
            );
        }
        list = list.child(notice);
    } else if count == 0 {
        let (title, detail) = if state.quick.edit.text.trim().is_empty() {
            ("No saved sources", "Saved links, files, and recordings appear here.")
        } else if state.quick.workspace.is_some() {
            ("No matching sources", "Try fewer words or search all workspaces.")
        } else {
            ("No matching sources", "Try fewer words or a different phrase.")
        };
        list = list.child(
            col()
                .padding(theme.space.sm + theme.space.md)
                .gap(4.0)
                .role("status")
                .child(text(title).font(theme.type_.body).color(c.text))
                .child(
                    text(detail)
                        .key("quick-empty")
                        .font(theme.type_.small)
                        .color(c.muted)
                        .wrap(),
                ),
        );
    } else {
        for (index, hit) in state.quick.results.hits.iter().enumerate() {
            let doc = &hit.document;
            let workspace = state
                .library
                .workspaces
                .iter()
                .find(|w| Some(&w.id) == doc.workspace_id.as_ref())
                .map(|w| w.name.as_str())
                .unwrap_or("Library");
            let document_type = doc.document_type();
            let kind = document_type.label();
            let selected = index == state.quick.selected;
            let row_background = if selected {
                c.hover.mix(c.text, 0.04)
            } else {
                theme.surface.inset
            };
            let keyword_query = hit.passage.is_none().then_some(&query);
            let location = hit.passage.as_ref().and_then(passage_location);
            let mut content = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(result_text(
                    &doc.title,
                    keyword_query,
                    theme,
                    &format!("quick-title-{}", doc.id),
                    TextStyle::new(14.0, 550.0).lh(19.0),
                    c.text,
                    row_background,
                ));
            let snippet = if let Some(query) = keyword_query {
                matching_snippet(&hit.snippet, query)
            } else {
                let passage = snippet_text(&hit.snippet);
                (!passage.is_empty()).then_some(passage)
            };
            if let Some(snippet) = snippet {
                let excerpt = result_text(
                    &snippet,
                    keyword_query,
                    theme,
                    &format!("quick-snippet-{}", doc.id),
                    theme.type_.small.lh(17.0),
                    c.muted,
                    row_background,
                ).h(17.0);
                content = content.child(if let Some(location) = &location {
                    row().w_full().min_w(0.0).h(17.0).center_y().gap(6.0)
                        .child(text(location).key(format!("quick-location-{}", doc.id))
                            .font(theme.type_.small.lh(17.0)).color(c.muted)
                            .max_w(112.0).truncate())
                        .child(text("·").font(theme.type_.small).color(c.muted).a11y_hidden())
                        .child(excerpt.grow(1.0))
                } else {
                    excerpt
                });
            } else if let Some(host) = doc.source_url.as_deref().and_then(super::source::http_host) {
                content = content.child(
                    text(host).font(theme.type_.small.lh(17.0)).color(c.muted).truncate(),
                );
            }
            let accessibility_label = match &location {
                Some(location) => format!("{}, {workspace}, {kind}, {location}", doc.title),
                None => format!("{}, {workspace}, {kind}", doc.title),
            };
            list = list.child(
                row()
                    .key(crate::quick_search::result_key(&doc.id))
                    .w_full()
                    .min_w(0.0)
                    .h(56.0)
                    .px(theme.space.md)
                    .gap(theme.space.sm)
                    .center_y()
                    .radius(theme.radius.sm)
                    .fill(if selected { row_background } else { rune::Color::TRANSPARENT })
                    .focus_selected(selected)
                    .cursor(rune::Cursor::Pointer)
                    .role("option")
                    .label(accessibility_label)
                    .child(icon(super::icons::source(document_type), 17.0).color(c.muted).a11y_hidden())
                    .child(content)
                    .child(
                        col()
                            .max_w(84.0)
                            .min_w(0.0)
                            .items_end()
                            .gap(2.0)
                            .child(text(kind).font(theme.type_.small).color(c.muted))
                            .child(text(workspace).font(theme.type_.small).color(c.muted).truncate())
                            .a11y_hidden(),
                    )
                    .hover_delays(std::time::Duration::from_millis(140), std::time::Duration::ZERO)
                    .on_hover_change(move |s: &mut State, hover, tx| {
                        if hover {
                            s.quick_select(index, tx);
                        }
                    })
                    .on_press_tx(move |s: &mut State, tx| {
                        if s.quick.pending {
                            return;
                        }
                        s.quick.selected = index;
                        s.quick_open_selected(tx);
                    }),
            );
        }
    }
    let body = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .child(el().w(results_width).h_full().min_h(0.0).child(list))
        .child(
            preview(state, theme, &query, width - results_width)
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .border_sides([0.0, 0.0, 0.0, 0.5], c.border.alpha(0.6)),
        );
    let results = &state.quick.results;
    let downloading = !state.quick.initial_titles && results.cached < results.total;
    let footer_accent = if c.accent.r == c.accent.g && c.accent.g == c.accent.b {
        Accent::Blue.resolve(c.accent, theme.kit.dark)
    } else {
        c.accent
    };
    let mut footer = row()
        .key("quick-search-footer")
        .w_full()
        .h(FOOTER_HEIGHT)
        .px(theme.space.md)
        .center_y()
        .gap(theme.space.md)
        .child(crate::effects::search_footer_dither(
            footer_accent,
            [width, FOOTER_HEIGHT],
            theme.surface.radius,
            cx.env().scale,
            theme.kit.dark,
        ));
    if count > 0 || downloading {
        footer = footer.border_sides([0.5, 0.0, 0.0, 0.0], c.border);
    }
    if count > 0 {
        footer = footer
            .child(hint("↑↓", "Select", theme))
            .child(hint("↵", "Open", theme));
    }
    footer = footer.child(el().grow(1.0));
    if downloading {
        footer = footer.child(
            text(format!("{} of {} downloaded", results.cached, results.total))
                .font(theme.type_.small)
                .color(c.muted)
                .truncate()
                .help("Titles are searchable now. Source text becomes searchable after download."),
        );
    }
    let panel = super::surfaces::overlay(col().key("quick-search-dialog").role("dialog").label("Search library")
        .description("Search titles and source text saved on this Mac. Use up and down to select, Return to open, Escape to close.")
        .w_full().max_w(maximum_width).h_full().max_h(576.0).min_h(0.0)
        .child(header).child(scope).child(body).child(footer), theme)
        .fill(theme.surface.inset)
        .transition(Transition::none())
        .modal(true, State::close_quick_search).modal_click_outside(true);
    overlays.push(
        el().key("quick-search-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .backdrop_blur(BACKDROP_BLUR)
            .fill(theme.kit.c.scrim.alpha(0.44))
            .transition(presence)
            .a11y_hidden(),
    );
    overlays.push(
        col()
            .key("quick-search-layer")
            .transition(presence)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .px(24.0)
            .pt((window[1] * 0.10).clamp(32.0, 112.0))
            .pb(24.0)
            .items_center()
            .child(panel),
    );
    overlays.extend(picker_overlays);
}

fn hint(key: &str, label: &str, theme: &ResolvedTheme) -> El {
    row()
        .center_y()
        .gap(5.0)
        .child(
            text(key)
                .font(theme.type_.small)
                .color(theme.colors.text)
                .px(5.0)
                .radius(theme.radius.sm)
                .fill(theme.surface.overlay)
                .a11y_hidden(),
        )
        .child(
            text(label)
                .font(theme.type_.small)
                .color(theme.colors.muted),
        )
}
fn message(value: &str, key: &str, theme: &ResolvedTheme) -> El {
    text(value)
        .key(key)
        .role("status")
        .padding(20.0)
        .font(theme.type_.body)
        .color(theme.colors.muted)
        .wrap()
}
fn preview(state: &State, theme: &ResolvedTheme, query: &Query, width: f32) -> El {
    let c = theme.colors;
    let mut pane = col()
        .key("quick-preview")
        .role("region")
        .label("Source preview")
        .busy(state.quick.preview_pending)
        .fill(theme.surface.overlay)
        .padding(22.0)
        .gap(12.0);
    let Some(hit) = state.quick.hit() else {
        return pane.child(message(
            "Select a source to preview.",
            "quick-preview-placeholder",
            theme,
        ));
    };
    pane = pane
        .child(
            text(hit.document.document_type().label())
                .font(theme.type_.small)
                .color(c.muted),
        )
        .child(
            text(&hit.document.title)
                .font(TextStyle::new(17.0, 600.0).lh(23.0))
                .color(c.text)
                .wrap()
                .max_lines(3),
        );
    if let Some(host) = hit
        .document
        .source_url
        .as_deref()
        .and_then(super::source::http_host)
    {
        pane = pane.child(text(host).font(theme.type_.small).color(c.muted).truncate());
    }
    let location = hit.passage.as_ref()
        .or_else(|| state.quick.preview.as_ref().and_then(|preview| preview.anchor.as_ref()))
        .and_then(passage_location);
    if let Some(location) = location {
        pane = pane.child(text(location).key("quick-preview-location")
            .font(theme.type_.caption).color(c.muted).wrap().max_lines(2));
    }
    let content = if hit.passage.is_some() {
        text(&hit.snippet).key("quick-passage-preview")
            .font(theme.type_.body.lh(21.0)).color(c.reader_text).wrap()
    } else if let Some(preview) = &state.quick.preview {
        let source = &preview.source;
        let version = rune::memo::digest(&(
            source,
            &hit.document.title,
            width.to_bits(),
            c.text,
            c.reader_bg,
        ));
        rune::memo::cached(version, || {
            let excerpt = super::gallery_preview::excerpt(source, &hit.document.title);
            Markdown::new(&excerpt)
                .style(
                    MarkdownStyle::from_kit(&theme.kit)
                        .text(c.reader_text)
                        .muted(c.muted)
                        .link(c.accent)
                        .body_font(TextStyle::new(13.0, 400.0).lh(20.0))
                        .heading_font(1, TextStyle::new(16.0, 600.0).lh(22.0))
                        .heading_font(2, TextStyle::new(14.0, 600.0).lh(20.0))
                        .text_width((width - 44.0).max(1.0)),
                )
                .selectable(false)
                .copy_source(false)
                .tasks_read_only()
                .scroll_wide(false)
                .build(&theme.kit)
                .key("quick-preview-markdown")
                .inert()
        })
    } else if let Some(snippet) = matching_snippet(&hit.snippet, query) {
        text(snippet).font(theme.type_.body.lh(21.0)).color(c.reader_text).wrap()
    } else if state.quick.pending || state.quick.preview_pending {
        el()
    } else if let Some(error) = &state.quick.preview_error {
        message(error, "quick-preview-error", theme)
    } else {
        message(
            "Source text isn’t saved on this Mac yet. Open it to download when connected.",
            "quick-preview-empty",
            theme,
        )
    };
    pane.child(
        col()
            .key("quick-preview-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(content),
    )
}
