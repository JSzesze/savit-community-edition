//! Related links reuse the saved source, account icon store, and extraction queue.
use crate::{State, image_store::Key, related_links, theme::ResolvedTheme};
use rune::{El, Key as InputKey, Stagger, Transition, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Placement, popover};
use std::{collections::HashSet, time::Duration};

fn link_key(document: &str, url: &str) -> String {
    format!("related-link-{document}-{url}")
}

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> Option<El> {
    let document = state
        .reader
        .selected
        .as_ref()
        .and_then(|id| state.library.documents.iter().find(|d| &d.id == id))?;
    if state.reader.related_for.as_ref()
        != Some(&(document.id.clone(), document.source_key.clone()))
        || state.reader.related.is_empty()
    {
        return None;
    }
    let destination = state.related_workspace();
    let workspace = destination.as_deref();
    let mut saved: HashSet<_> = state
        .library
        .documents
        .iter()
        .filter(|d| d.workspace_id.as_deref() == workspace)
        .filter_map(|d| related_links::canonical(d.source_url.as_deref()?))
        .collect();
    if state.capture.busy
        && state.capture.workspace.as_deref() == workspace
        && let Some(url) = related_links::canonical(&state.capture.url.text)
    {
        saved.insert(url);
    }
    saved.extend(
        state
            .capture
            .queued
            .iter()
            .filter(|(_, w, _, _)| Some(w.as_str()) == workspace)
            .map(|(u, _, _, _)| u.clone()),
    );
    let toggle = row()
        .key("related-toggle")
        .role("button")
        .label(format!("Related links · {}", state.reader.related.len()))
        .expanded(!state.reader.related_collapsed)
        .focusable(true)
        .focus_fill(theme.colors.selected)
        .focus_ring(2.0, 2.0, theme.colors.focus)
        .w_full()
        .h(44.0)
        .center_y()
        .gap(10.0)
        .px(12.0)
        .radius(theme.radius.md)
        .on_press_tx(|s: &mut State, tx| {
            s.reader.related_collapsed = !s.reader.related_collapsed;
            s.reader.related_preview = None;
            tx.keep_on_screen("related-toggle");
        })
        .child(
            icon(&super::icons::LINK, 18.0)
                .color(theme.colors.muted)
                .inert()
                .a11y_hidden(),
        )
        .child(
            text(format!("Related links · {}", state.reader.related.len()))
                .font(theme.type_.label)
                .color(theme.colors.text)
                .grow(1.0),
        )
        .child(
            text(if state.reader.related_collapsed {
                "Show links"
            } else {
                "Hide links"
            })
            .key("related-toggle-action")
            .font(theme.type_.caption_medium)
            .color(theme.colors.muted),
        )
        .child(
            icon(&super::icons::CHEVRON_RIGHT, 18.0)
                .key("related-chevron")
                .icon_rotation(if state.reader.related_collapsed {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2
                })
                .color(theme.colors.text)
                .inert()
                .a11y_hidden(),
        );
    let mut section = col()
        .key("related-links")
        // A disclosure is a local fold, not paced streaming text. Large link
        // sections must finish on the same curve as small ones.
        .fold_glide(theme.kit.motion.disclosure)
        .fold_feather(12.0)
        .pt(20.0)
        .w_full()
        .gap(4.0)
        .child(toggle);
    if state.reader.related_collapsed {
        return Some(section);
    }
    let dark = theme.colors.page.r < 0.2;
    for (index, link) in state
        .reader
        .related
        .iter()
        .enumerate()
        .take(state.reader.related_limit.max(40))
    {
        // Extraction deduplicates canonical URLs. Identity follows the link when
        // source edits reorder it; context previews use the same anchor.
        let anchor = link_key(&document.id, &link.url);
        let url = link.url.clone();
        let save_url = url.clone();
        let done = saved.contains(&url);
        let image = crate::site_icons::favicon_url(&url).and_then(|url| {
            state
                .images
                .as_ref()?
                .get_snapshot(&Key::Icon(url, dark))
                .image
        });
        let identity = if let Some(image) = image {
            el().size(20.0, 20.0)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                .inert()
                .a11y_hidden()
        } else {
            icon(&super::icons::EXTERNAL, 17.0)
                .color(theme.colors.muted)
                .inert()
                .a11y_hidden()
        };
        let title = state
            .library
            .documents
            .iter()
            .find(|d| d.source_url.as_deref() == Some(link.url.as_str()))
            .map(super::source::title)
            .unwrap_or(&link.label);
        let open = row()
            .key(format!("{anchor}-open"))
            .grow(1.0)
            .min_w(0.0)
            .gap(12.0)
            .center_y()
            .py(10.0)
            .role("link")
            .label(title)
            .focusable(true)
            .focus_fill(theme.colors.selected)
            .no_focus_ring()
            .description(format!(
                "{}\nSpace previews the source context. Return opens the link.",
                link.url
            ))
            .on_key(move |s: &mut State, event, tx| {
                if event.key == InputKey::Escape {
                    s.reader.related_preview = None;
                    tx.instant();
                    return true;
                }
                if event.key == InputKey::Text(" ".into()) {
                    s.reader.related_preview = if s.reader.related_preview == Some(index) {
                        None
                    } else {
                        Some(index)
                    };
                    tx.instant();
                    return true;
                }
                false
            })
            .on_press(move |_: &mut State| crate::client::open_link(&url))
            .child(identity)
            .child(
                text(title)
                    .font(theme.type_.body)
                    .color(theme.colors.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        section = section.child(
            row()
                .key(&anchor)
                // Follow the fold downward, with a short ripple across the first
                // visible rows. Each Show More batch starts its own bounded ripple.
                .transition(Transition::asymmetric(
                    Transition::offset(0.0, -6.0).combined(Transition::opacity()),
                    Transition::opacity(),
                ))
                .enter_delay(Stagger::new(0.025).delay(index % 40, 40).min(0.15))
                .w_full()
                .center_y()
                .gap(8.0)
                .px(10.0)
                .radius(theme.radius.md)
                .hover(theme.colors.selected.alpha(0.55))
                .hover_delays(Duration::from_millis(240), Duration::ZERO)
                .on_hover_change(move |s: &mut State, inside, tx| {
                    if inside {
                        s.reader.related_preview = Some(index);
                    } else if s.reader.related_preview == Some(index) {
                        s.reader.related_preview = None;
                    }
                    tx.instant();
                })
                .on_visible(move |s: &mut State, visible, tx| {
                    if visible {
                        s.reader.related_visible.insert(index);
                    } else {
                        s.reader.related_visible.remove(&index);
                        if s.reader.related_preview == Some(index) {
                            s.reader.related_preview = None;
                        }
                    }
                    s.request_list_icons();
                    tx.live_only();
                })
                .child(open)
                .child(
                    IconButton::new(if done {
                        &super::icons::SAVED
                    } else {
                        &super::icons::BOOKMARK
                    })
                    .variant(IconButtonVariant::Ghost)
                    .label(if done {
                        "Saved or queued"
                    } else {
                        "Save link to workspace"
                    })
                    .disabled(done || workspace.is_none() || state.capture.open)
                    .on_press_tx(move |s: &mut State, tx| s.save_related_link(&save_url, tx))
                    .build(&theme.kit)
                    .description(if done {
                        "Already saved or queued in this workspace"
                    } else {
                        "Save and extract in this article’s workspace"
                    })
                    .key(format!("{anchor}-save")),
                ),
        );
    }
    if state.reader.related.len() > state.reader.related_limit.max(40) {
        section = section.child(
            Button::new("Show more links")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State| {
                    s.reader.related_limit = s.reader.related_limit.max(40) + 40
                })
                .build(&theme.kit)
                .key("related-more"),
        );
    }
    if let Some(index) = state
        .reader
        .related_preview
        .filter(|i| state.reader.related_visible.contains(i))
        && let Some(link) = state.reader.related.get(index)
    {
        let width = 328.0_f32.min((state.shell.width - 32.0).max(200.0));
        let preview = context_preview(link, theme, width);
        overlays.push(
            popover::anchored(
                &theme.kit,
                super::surfaces::overlay(preview, theme),
                &link_key(&document.id, &link.url),
                if state.shell.width >= 1300.0 {
                    Placement::Left
                } else {
                    Placement::TopStart
                },
                8.0,
            )
            .inert(),
        );
    }
    Some(section)
}

fn context_preview(link: &related_links::Link, theme: &ResolvedTheme, width: f32) -> El {
    super::source_excerpt::build(
        super::source_excerpt::Preview {
            context: &link.context,
            highlight: link.highlight.clone(),
            color: theme.colors.accent,
            underline: true,
            key: "related-context",
            label: "Link context in this source",
        },
        theme,
        width,
    )
}
