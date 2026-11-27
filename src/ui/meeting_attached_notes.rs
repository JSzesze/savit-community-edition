use crate::{State, client::AnnotationNote, theme::ResolvedTheme};
use rune::{El, Key, PopupItem, PopupMenu, col, row, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize};

pub(super) fn composer(state: &State, t: &ResolvedTheme) -> El {
    let notes = &state.meeting_notes;
    let target = state.meeting_note_target();
    let label = target
        .as_ref()
        .and_then(|id| {
            state
                .meeting_note_sections()
                .into_iter()
                .find(|s| &s.id == id)
        })
        .map(|s| s.heading.as_str())
        .unwrap_or(
            if target.as_deref() == Some(crate::meeting_notes::PENDING_SECTION_ID) {
                "Current section"
            } else {
                "Waiting for a live section"
            },
        );
    let mut heading = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(if notes.editing.is_some() {
                "Editing note"
            } else {
                "Your note"
            })
            .font(t.type_.caption_medium)
            .color(t.colors.text),
        )
        .child(
            text(label)
                .font(t.type_.caption)
                .color(t.colors.muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if notes.target.is_some() || (!notes.following && !notes.draft.text.is_empty()) {
        heading = heading.child(
            Button::new(if state.meeting.phase.capturing() {
                "Back to live"
            } else {
                "Latest section"
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Mini)
            .on_press_tx(|s: &mut State, tx| {
                s.meeting_note_follow();
                s.set_ai_view(crate::ai::AiView::Source, tx);
                s.meeting.show_transcript = false;
                tx.scroll_to_instant(s.selected_reader_key(), 0.0, f32::MAX);
            })
            .build(&t.kit)
            .key("meeting-note-follow"),
        );
    }
    if notes.editing.is_some() {
        heading = heading.child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press(|s: &mut State| s.meeting_note_cancel())
                .build(&t.kit),
        );
    }
    let input = text_input(&notes.draft, t.type_.body)
        .key("meeting-section-note-input")
        .label(format!("Your note for {label}"))
        .placeholder("Add a note…", t.colors.muted)
        .color(t.colors.text)
        .on_edit(|s: &mut State| &mut s.meeting_notes.draft)
        .on_input_change(|s: &mut State, _| s.meeting_notes.following = false)
        .on_input_key(|s: &mut State, event, tx| {
            if event.key == Key::Enter
                && !event.mods.shift
                && s.meeting_notes.draft.preedit().is_none()
            {
                s.meeting_note_keep();
                tx.focus("meeting-section-note-input", true);
                return true;
            }
            if event.key == Key::Escape && s.meeting_notes.editing.is_some() {
                s.meeting_note_cancel();
                return true;
            }
            false
        });
    let status = if let Some(error) = &notes.error {
        error.clone()
    } else if !notes.journal.pending.is_empty() {
        if state.sync.offline {
            "Saved on this Mac · waiting for connection".into()
        } else {
            "Saved on this Mac · syncing…".into()
        }
    } else if !notes.draft.text.is_empty() {
        "Return to keep · Shift Return for a new line".into()
    } else {
        String::new()
    };
    let mut footer = row().w_full().min_h(18.0).center_y().gap(8.0).child(
        col().grow(1.0).min_w(0.0).child(
            text(&status)
                .key("meeting-note-save-status")
                .font(t.type_.caption)
                .color(if notes.error.is_some() {
                    t.colors.danger
                } else {
                    t.colors.muted
                })
                .wrap(),
        ),
    );
    if notes.error.is_some() {
        footer = footer.child(
            Button::new("Retry")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.meeting_notes_retry())
                .build(&t.kit),
        );
    }
    if notes.undo.is_some() {
        footer = footer.child(
            Button::new("Undo Trash")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.meeting_note_undo())
                .build(&t.kit)
                .key("meeting-note-undo"),
        );
    }
    let show_footer = !status.is_empty() || notes.undo.is_some();
    let action = Button::new(if notes.editing.is_some() {
        "Save"
    } else {
        "Add note"
    })
    .variant(ButtonVariant::Ghost)
    .control_size(ControlSize::Small)
    .disabled(
        target.is_none()
            || notes.draft_key.is_none()
            || notes.draft.text.trim().is_empty()
            || notes.draft.preedit().is_some(),
    )
    .on_press(|s: &mut State| s.meeting_note_keep())
    .build(&t.kit)
    .key("meeting-section-note-keep")
    .help("Keep note · Return; Shift Return for a new line");
    let pill = super::note_pill::build(
        heading,
        rune::auto_grow(input, 1, 4).max_h(90.0),
        action,
        show_footer.then_some(footer),
        t,
    );
    let body = row().w_full().min_w(0.0).justify_center().child(pill);
    row()
        .key("meeting-section-note-composer")
        .w_full()
        .min_w(0.0)
        .pl(super::reader::left_inset(t))
        .pr(t.space.reader_x)
        .pin(
            Some(0.0),
            None,
            Some(0.0),
            Some(super::note_pill::DOCK_INSET),
        )
        .justify_center()
        .child(
            super::annotation_margin::frame(state, body.key("document-footer-main"), rune::el(), t)
                .key("document-footer-frame"),
        )
}

pub(super) fn section_notes(
    state: &State,
    section: &str,
    collapsed: bool,
    t: &ResolvedTheme,
) -> Option<El> {
    let notes = notes_for_section(state, section);
    if notes.is_empty() {
        return None;
    }
    let mut body = col()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .key(format!("meeting-section-margin-{section}"));
    if collapsed {
        return Some(
            body.child(
                text(format!(
                    "{} personal {}",
                    notes.len(),
                    if notes.len() == 1 { "note" } else { "notes" }
                ))
                .font(t.type_.caption)
                .color(t.colors.muted),
            ),
        );
    }
    for note in notes {
        let id = note.id.clone();
        let trash_id = id.clone();
        let pending = id.starts_with("local:")
            || state
                .meeting_notes
                .journal
                .pending
                .iter()
                .any(|p| p.write.body["noteId"].as_str() == Some(id.as_str()));
        let mut header = row().w_full().center_y().gap(6.0).child(
            text(
                note.media_time_ms
                    .map(|ms| crate::meeting_view::clock(ms as f64 / 1000.0))
                    .unwrap_or_default(),
            )
            .font(t.type_.caption)
            .color(t.colors.muted)
            .grow(1.0),
        );
        header = header
            .child(
                Button::new("Edit")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(pending)
                    .on_press(move |s: &mut State| s.meeting_note_edit(id.clone()))
                    .build(&t.kit),
            )
            .child(
                Button::new("Trash")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(pending)
                    .on_press(move |s: &mut State| s.meeting_note_trash(trash_id.clone()))
                    .build(&t.kit),
            );
        let moves: Vec<_> = state
            .meeting_note_sections()
            .iter()
            .filter(|s| s.id != section)
            .map(|s| (s.id.clone(), s.heading.clone()))
            .collect();
        if !moves.is_empty() {
            let move_id = note.id.clone();
            let menu_key = format!("meeting-move-{move_id}");
            let anchor_key = menu_key.clone();
            header = header.child(
                Button::new("Move")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .disabled(pending)
                    .on_press_tx(move |_: &mut State, tx| {
                        let id = move_id.clone();
                        let destinations = moves.clone();
                        let mut menu = PopupMenu::new();
                        for (i, (_, title)) in destinations.iter().enumerate() {
                            menu = menu.item(PopupItem::new(i.to_string(), title));
                        }
                        tx.popup_menu(
                            menu,
                            anchor_key.as_str(),
                            move |s: &mut State, selection, _| {
                                if let Some((section, _)) = selection
                                    .and_then(|v| v.parse::<usize>().ok())
                                    .and_then(|i| destinations.get(i))
                                {
                                    s.meeting_note_move(id.clone(), section.clone());
                                }
                            },
                        );
                    })
                    .build(&t.kit)
                    .key(menu_key),
            );
        }
        body = body.child(super::surfaces::interactive_reading_note(
            col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(6.0)
                .child(
                    text(&note.text)
                        .font(t.type_.body)
                        .color(t.colors.text)
                        .wrap(),
                )
                .child(header),
            rune::oklch(0.78, 0.14, 250.0),
            t,
            state.annotations.margin_lift(&note.id),
            true,
        ));
    }
    Some(body)
}

/// Note bodies and anchors for the document reader's shared margin. No width,
/// centering, or placement rules belong to recording-specific components.
pub(super) fn margin_entries(
    state: &State,
    t: &ResolvedTheme,
) -> Vec<super::annotation_margin::Entry> {
    if state.reader.selected != state.meeting.document_id
        || state.meeting_notes.document != state.reader.selected
        || state.meeting.show_transcript
    {
        return Vec::new();
    }
    let mut entries = Vec::new();
    if let Some(note) = state
        .meeting
        .displayed_note()
        .filter(|n| !n.sections.is_empty())
    {
        for (index, section) in note.sections.iter().enumerate() {
            if let Some(body) = section_notes(
                state,
                &section.id,
                !state.meeting.section_expanded(index),
                t,
            ) {
                entries.push(super::annotation_margin::Entry {
                    key: format!("recording-note-slot-{}", section.id),
                    anchor: format!("recording-section-row-{}", section.id),
                    active: state.meeting_note_target().as_deref() == Some(section.id.as_str()),
                    body,
                });
            }
        }
    } else if let Some(body) =
        section_notes(state, crate::meeting_notes::PENDING_SECTION_ID, false, t)
    {
        entries.push(super::annotation_margin::Entry {
            key: "recording-pending-note-slot".into(),
            anchor: if state.meeting.phase.capturing() || state.meeting.phase.working() {
                "meeting-pending-section"
            } else {
                "recording-note-sections"
            }
            .into(),
            active: true,
            body,
        });
    }
    entries
}

fn notes_for_section<'a>(state: &'a State, section: &str) -> Vec<&'a AnnotationNote> {
    state
        .meeting_notes
        .journal
        .items
        .iter()
        .flat_map(|annotation| {
            annotation.notes.iter().filter(move |note| {
                state
                    .meeting_note_display_section(annotation, note)
                    .as_deref()
                    == Some(section)
            })
        })
        .collect()
}
