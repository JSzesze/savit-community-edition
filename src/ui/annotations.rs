//! Passage-linked personal notes, separate from the imported source body.
use crate::{State, ai::AiView, theme::ResolvedTheme};
use rune::{
    Color, El, Icon, PopupItem, PopupMenu, ScrollSpec, Spring, SpringPair, Transition, col, el,
    row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

pub(super) const COLORS: [&str; 5] = ["yellow", "green", "blue", "pink", "purple"];
fn excerpt(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let mut text: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}
pub(super) fn ink(color: &str) -> Color {
    let hue = match color {
        "green" => 145.0,
        "blue" => 250.0,
        "pink" => 20.0,
        "purple" => 315.0,
        _ => 90.0,
    };
    rune::oklch(0.78, 0.14, hue)
}
pub(super) fn visible(state: &State) -> bool {
    state.annotations.open
        && state.ai.view == AiView::Source
        && !state.ai.show_cleaned
        && state.reader.selected.is_some()
        && !state.library.trash
}
pub(super) fn disabled(state: &State) -> bool {
    state.annotations.busy
        || state.annotations_offline()
        || !state.library_available()
        || state.library.trash
}
static NOTEBOOK: Icon = Icon {
    name: "notebook",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="3" width="15" height="18" rx="2"/><path d="M8 3v18M3 7h4M3 12h4M3 17h4M12 8h4M12 12h4"/></g>"#,
};
pub(super) static CLOSE: Icon = Icon {
    name: "notebook-close",
    view: 24.0,
    body: r#"<path d="m6 6 12 12M18 6 6 18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};
static MORE: Icon = Icon {
    name: "notebook-more",
    view: 24.0,
    body: r#"<g fill="currentColor"><circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/></g>"#,
};

pub(super) fn notebook_button(state: &State, theme: &ResolvedTheme) -> El {
    let count = state.annotations.items.len();
    // The source list and navigation can leave a narrow reader in a wide window.
    // Use this toolbar's measured width, rather than the outer shell breakpoint.
    let compact = rune::memo::layout_size("reader-toolbar").is_none_or(|[w, _]| w < 640.0);
    if compact {
        return IconButton::new(&NOTEBOOK)
            .variant(IconButtonVariant::Ghost)
            .label(if count == 0 {
                "Notebook".into()
            } else {
                format!("Notebook · {count} highlights")
            })
            .expanded(state.annotations.open)
            .help("Document notes, highlights, and attached notes")
            .on_press_tx(State::toggle_annotations)
            .build(&theme.kit)
            .hover_held(state.annotations.open)
            .no_window_drag()
            .key("notes-toggle");
    }
    Button::new(if count == 0 {
        "Notebook".into()
    } else {
        format!("Notebook · {count}")
    })
    .icon(&NOTEBOOK)
    .variant(ButtonVariant::GhostMuted)
    .expanded(state.annotations.open)
    .help("Document notes, highlights, and attached notes")
    .on_press_tx(State::toggle_annotations)
    .build(&theme.kit)
    .hover_held(state.annotations.open)
    .no_window_drag()
    .key("notes-toggle")
    .label("Toggle notebook")
}

pub(super) fn sidebar(state: &State, theme: &ResolvedTheme) -> El {
    let count = state.annotations.items.len();
    let has_document_notes = state
        .annotations
        .document_notes
        .as_ref()
        .is_some_and(|notes| notes.has_content());
    let mut pane = super::surfaces::overlay(col(), theme)
        .key("annotations-sidebar")
        .role("complementary")
        .label("Notebook")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .clip_rounded(theme.surface.radius)
        .transition(
            Transition::offset(12.0, 0.0)
                .combined(Transition::opacity())
                .springs(SpringPair::new(
                    Spring::new(0.18, 0.0),
                    Spring::new(0.10, 0.0),
                )),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .padding(theme.surface.padding)
                .child(
                    col()
                        .grow(1.0)
                        .gap(4.0)
                        .child(
                            text("Notebook")
                                .font(theme.type_.section)
                                .color(theme.colors.text),
                        )
                        .child(
                            text(if count == 0 {
                                "Your reading notes".into()
                            } else {
                                format!("{count} highlight{}", if count == 1 { "" } else { "s" })
                            })
                            .font(theme.type_.caption)
                            .color(theme.colors.muted),
                        ),
                )
                .child(
                    IconButton::new(&CLOSE)
                        .variant(IconButtonVariant::Ghost)
                        .label("Close notebook")
                        .help("Close notebook")
                        .on_press_tx(State::toggle_annotations)
                        .build(&theme.kit)
                        .key("notes-close"),
                ),
        );
    if let Some(error) = &state.annotations.error {
        pane = pane.child(
            col()
                .w_full()
                .gap(8.0)
                .px(16.0)
                .pb(12.0)
                .child(
                    text(error)
                        .font(theme.type_.body)
                        .color(theme.colors.danger)
                        .wrap(),
                )
                .child(
                    Button::new("Refresh notes")
                        .variant(ButtonVariant::GhostMuted)
                        .disabled(state.annotations.busy)
                        .on_press_tx(State::refresh_annotations)
                        .build(&theme.kit)
                        .key("notes-refresh"),
                ),
        );
    }
    if state.annotations_offline() {
        pane = pane.child(
            text("Saved notes · Connect to make changes")
                .key("notes-offline")
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .wrap()
                .px(16.0)
                .pb(12.0),
        );
    }
    let mut items = col()
        .key("annotation-list")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .gap(theme.surface.gap)
        .px(theme.surface.padding)
        .pb(theme.surface.padding)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if let Some(notes) = state
        .annotations
        .document_notes
        .as_ref()
        .filter(|notes| notes.has_content())
    {
        items = items.child(document_notes_card(state, notes, theme));
    }
    if state.annotations.items.is_empty() && !has_document_notes {
        items = items.child(
            col()
                .w_full()
                .gap(8.0)
                .padding(12.0)
                .child(
                    text(if state.annotations.loading && !state.annotations.loaded {
                        "Loading notebook…"
                    } else {
                        "Keep a thought"
                    })
                    .key("notes-empty")
                    .font(theme.type_.section)
                    .color(theme.colors.text)
                    .wrap(),
                )
                .child(
                    text("Select a passage to highlight it or add a note.")
                        .font(theme.type_.body)
                        .color(theme.colors.muted)
                        .wrap(),
                ),
        );
    }
    for item in &state.annotations.items {
        items = items.child(passage_card(state, item, theme));
    }
    pane.child(items)
}

fn document_notes_card(
    state: &State,
    notes: &crate::annotations::DocumentNotes,
    theme: &ResolvedTheme,
) -> El {
    let mut card = super::surfaces::inset(col(), theme)
        .key("document-notes-card")
        .label("Document notes")
        .w_full()
        .min_w(0.0)
        .gap(theme.surface.gap)
        .padding(theme.surface.padding)
        .child(
            text("Notes")
                .font(theme.type_.section)
                .color(theme.colors.text),
        );
    if !notes.text.is_empty() {
        card = card.child(
            text(&notes.text)
                .key("document-notes-text")
                .selectable(true)
                .w_full()
                .min_w(0.0)
                .font(theme.type_.body)
                .color(theme.colors.text)
                .wrap(),
        );
    }
    for (index, url) in notes.images.iter().enumerate() {
        let mut image = col()
            .key(format!("document-note-image-{index}"))
            .w_full()
            .min_w(0.0)
            .gap(6.0);
        if super::source::http_host(url).is_some() {
            let snapshot = state.image_snapshot(url);
            let ratio = snapshot
                .dimensions
                .map_or(1.6, |[w, h]| w as f32 / h.max(1) as f32);
            let mut slot = el()
                .w_full()
                .aspect_ratio(ratio.clamp(0.5, 3.0))
                .radius(theme.surface.radius)
                .fill(theme.colors.code_bg)
                .role("image")
                .label("Note image");
            if let Some(frame) = snapshot.image {
                slot = slot.pixels_fit(frame.pixels(), rune::SurfaceFit::Fit);
            } else {
                slot = slot.center().child(
                    text(if state.sync.offline {
                        "Connect to load this image"
                    } else if snapshot.phase == crate::image_store::Phase::Failed {
                        "Image could not load"
                    } else {
                        "Loading image…"
                    })
                    .font(theme.type_.caption)
                    .color(theme.colors.muted),
                );
            }
            image = image.child(slot);
        } else {
            image = image.child(
                text("Image hasn’t synced from the device where it was added.")
                    .key(format!("document-note-image-unavailable-{index}"))
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .wrap(),
            );
        }
        card = card.child(image);
    }
    if notes.image_count > notes.images.len() {
        card = card.child(
            text(format!(
                "{} more images in this note",
                notes.image_count - notes.images.len()
            ))
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .wrap(),
        );
    }
    card
}

/// A saved entry in the notebook overview; editing stays beside the passage.
pub(super) fn passage_card(
    state: &State,
    item: &crate::client::Annotation,
    theme: &ResolvedTheme,
) -> El {
    let selected = state.annotations.selected.as_ref() == Some(&item.id);
    let current = state
        .reader
        .selected
        .as_ref()
        .and_then(|id| state.library.documents.iter().find(|d| &d.id == id))
        .is_some_and(|d| {
            d.source_key == item.source_key
                && state.reader.sources.get(&d.id).is_some_and(|(_, raw)| {
                    raw.get(item.anchor.start..item.anchor.end) == Some(item.anchor.exact.as_str())
                })
        });
    let id = item.id.clone();
    let mut card = super::surfaces::inset(col(), theme)
        .key(format!("annotation-card-{}", item.id))
        .w_full()
        .min_w(0.0)
        .gap(theme.surface.gap)
        .padding(theme.surface.padding)
        .border(
            0.5,
            if selected {
                theme.colors.focus.alpha(0.45)
            } else {
                theme.surface.border
            },
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(el().w(7.0).h(7.0).radius(3.5).fill(ink(&item.color)))
                .child(
                    text(if item.notes.is_empty() {
                        "Highlight".into()
                    } else {
                        format!(
                            "{} note{}",
                            item.notes.len(),
                            if item.notes.len() == 1 { "" } else { "s" }
                        )
                    })
                    .font(theme.type_.caption_medium)
                    .color(theme.colors.muted),
                )
                .child(el().grow(1.0))
                .child(highlight_options(state, item, theme, "annotation-menu")),
        )
        .child(
            text(format!("“{}”", excerpt(&item.anchor.quote, 180)))
                .key(format!("annotation-quote-{}", item.id))
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .wrap()
                .role("button")
                .label("Jump to highlighted passage")
                .focusable(true)
                .on_press_tx(move |s: &mut State, tx| {
                    s.select_annotation(id.clone(), tx);
                    s.open_attached_annotation(id.clone(), tx);
                }),
        );
    if !current {
        card = card.child(
            text("From an earlier note version")
                .font(theme.type_.caption)
                .color(theme.colors.muted)
                .wrap(),
        );
    }
    for note in item
        .notes
        .iter()
        .take(if selected { usize::MAX } else { 1 })
    {
        let mut note_row = row().w_full().min_w(0.0).gap(6.0).child(
            text(if selected {
                note.text.clone()
            } else {
                excerpt(&note.text, 200)
            })
            .selectable(true)
            .grow(1.0)
            .min_w(0.0)
            .font(theme.type_.body)
            .color(theme.colors.text)
            .wrap(),
        );
        if selected {
            note_row = note_row.child(note_options(state, note, theme, "note-menu"));
        }
        card = card.child(note_row);
    }
    {
        let id = item.id.clone();
        card = card.child(
            Button::new(if selected || item.notes.is_empty() {
                "Add note"
            } else {
                "View notes"
            })
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .disabled(disabled(state) && (selected || item.notes.is_empty()))
            .on_press_tx(move |s: &mut State, tx| {
                // Notebook entries are explicit navigation; reveal their passage
                // before handing editing to the attached surface.
                s.select_annotation(id.clone(), tx);
                if selected
                    || s.annotations
                        .items
                        .iter()
                        .find(|a| a.id == id)
                        .is_some_and(|a| a.notes.is_empty())
                {
                    s.begin_annotation_note(id.clone(), tx);
                } else {
                    s.open_attached_annotation(id.clone(), tx);
                }
            })
            .build(&theme.kit)
            .key(format!("annotation-open-{}", item.id)),
        );
    }
    card
}

/// Shared native actions keep the notebook and attached card consistent.
pub(super) fn highlight_options(
    state: &State,
    item: &crate::client::Annotation,
    theme: &ResolvedTheme,
    key_prefix: &str,
) -> El {
    let id = item.id.clone();
    let key = format!("{key_prefix}-{}", item.id);
    let anchor = key.clone();
    IconButton::new(&MORE)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label("Highlight options")
        .help("Highlight options")
        .disabled(disabled(state))
        .on_press_tx(move |s: &mut State, tx| {
            let color = s
                .annotations
                .items
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.color.as_str())
                .unwrap_or("yellow");
            let mut colors = PopupMenu::new();
            for value in COLORS {
                let title = match value {
                    "green" => "Green",
                    "blue" => "Blue",
                    "pink" => "Pink",
                    "purple" => "Purple",
                    _ => "Yellow",
                };
                colors = colors.item(PopupItem::new(value, title).checked(color == value));
            }
            let menu = PopupMenu::new()
                .submenu("Highlight color", colors)
                .separator()
                .item(PopupItem::new("remove", "Remove highlight").symbol("trash"));
            let id = id.clone();
            tx.popup_menu(
                menu,
                anchor.clone(),
                move |s: &mut State, picked, tx| match picked {
                    Some("remove") => s.delete_annotation(id.clone(), tx),
                    Some(color) if COLORS.contains(&color) => {
                        s.set_annotation_color(id.clone(), color, tx)
                    }
                    _ => {}
                },
            );
        })
        .build(&theme.kit)
        .key(key)
}

pub(super) fn note_options(
    state: &State,
    note: &crate::client::AnnotationNote,
    theme: &ResolvedTheme,
    key_prefix: &str,
) -> El {
    let id = note.id.clone();
    let reveal_passage = key_prefix == "note-menu";
    let key = format!("{key_prefix}-{}", note.id);
    let anchor = key.clone();
    IconButton::new(&MORE)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label("Note options")
        .help("Edit or delete note")
        .disabled(disabled(state))
        .on_press_tx(move |_: &mut State, tx| {
            let id = id.clone();
            tx.popup_menu(
                PopupMenu::new()
                    .item(PopupItem::new("edit", "Edit note").symbol("pencil"))
                    .item(PopupItem::new("delete", "Delete note").symbol("trash")),
                anchor.clone(),
                move |s: &mut State, picked, tx| match picked {
                    Some("edit") => {
                        if reveal_passage
                            && let Some(owner) = s
                                .annotations
                                .items
                                .iter()
                                .find(|item| item.notes.iter().any(|note| note.id == id))
                                .map(|item| item.id.clone())
                        {
                            s.select_annotation(owner, tx);
                        }
                        s.edit_annotation_note(id.clone(), tx);
                    }
                    Some("delete") => s.delete_annotation_note(id.clone(), tx),
                    _ => {}
                },
            );
        })
        .build(&theme.kit)
        .key(key)
}
