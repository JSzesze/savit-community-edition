//! Section-attached personal notes on the isolated recording stage.
use super::*;
use rune::{Key, PopupItem, PopupMenu, TextEdit, Tx, text_input};

impl Fixture {
    pub(super) fn note_target(&self) -> usize {
        self.composer_target
            .or(self.draft_section)
            .unwrap_or(self.index)
            .min(self.index)
    }

    pub(super) fn select_note_section(&mut self, index: usize) {
        let index = index.min(self.index);
        if self.composer_target == Some(index) {
            return;
        }
        self.composer_target = Some(index);
        self.draft_section = None;
        self.editing_note = None;
    }

    fn follow_live(&mut self) {
        self.composer_target = None;
        self.draft_section = None;
        self.editing_note = None;
        self.browsing_history = false;
        self.unseen_sections = 0;
    }

    fn begin_note_draft(&mut self) {
        if self.editing_note.is_some() {
            return;
        }
        let index = self.note_target();
        if self.composer_target.is_none() {
            self.draft_section = Some(index);
        }
        let origin = DraftMedia {
            capture: self.recording,
            position_ms: if self.recording {
                self.capture_position_ms()
            } else {
                self.audio.position_ms()
            },
        };
        let has_content = self
            .note_drafts
            .get(&index)
            .is_some_and(|draft| !draft.text.trim().is_empty() || draft.preedit().is_some());
        if has_content {
            self.draft_media.entry(index).or_insert(origin);
        } else {
            self.draft_media.insert(index, origin);
        }
    }

    fn note_draft(&self) -> &TextEdit {
        if let Some(id) = self.editing_note {
            self.edit_drafts.get(&id).unwrap_or(&self.empty_note_draft)
        } else {
            self.note_drafts
                .get(&self.note_target())
                .unwrap_or(&self.empty_note_draft)
        }
    }

    fn edit_note_draft(&mut self) -> &mut TextEdit {
        if let Some(id) = self.editing_note {
            return self.edit_drafts.entry(id).or_default();
        }
        let index = self.note_target();
        self.note_drafts.entry(index).or_default()
    }

    fn cancel_note_edit(&mut self) {
        if let Some(id) = self.editing_note.take() {
            self.edit_drafts.remove(&id);
        }
    }

    pub(super) fn keep_note_at(&mut self, created_at_ms: u64) -> Option<u64> {
        let section = self.note_target();
        let body = self.note_draft().text.clone();
        if body.trim().is_empty() || self.note_draft().preedit().is_some() {
            return None;
        }
        let id = if let Some(id) = self.editing_note {
            if !self.personal_notes.update(id, &body, created_at_ms) {
                return None;
            }
            self.editing_note = None;
            self.edit_drafts.remove(&id);
            id
        } else {
            let media_time = match self.draft_media.get(&section) {
                Some(origin) if origin.capture && !self.recording => origin.position_ms,
                _ if self.recording => self.capture_position_ms(),
                _ => self.audio.position_ms(),
            };
            let id = self.personal_notes.append(
                SECTIONS[section].id,
                &body,
                media_time,
                created_at_ms,
            )?;
            self.note_drafts.remove(&section);
            self.draft_media.remove(&section);
            id
        };
        self.draft_section = None;
        // A saved note is visible briefly, without turning an automatic section
        // into a permanently pinned card. Explicit manual collapse still wins.
        self.transient_reveals
            .insert(section, self.completed_count());
        Some(id)
    }

    fn open_personal_note(&mut self, id: u64) {
        let Some(note) = self.personal_notes.get(id) else {
            return;
        };
        let Some(section) = SECTIONS.iter().position(|s| s.id == note.section_id) else {
            return;
        };
        let body = note.text.clone();
        self.composer_target = Some(section);
        self.draft_section = None;
        self.editing_note = Some(id);
        // Opening the same note or returning from another card never overwrites
        // its unfinished revision. Only Keep or explicit Cancel clears it.
        self.edit_drafts
            .entry(id)
            .or_insert_with(|| TextEdit::new(body));
        self.expanded_note_sections.insert(section);
    }

    fn delete_personal_note(&mut self, id: u64) {
        if self.personal_notes.soft_delete(id) {
            if self.editing_note == Some(id) {
                self.editing_note = None;
            }
            self.last_deleted_note = self.personal_notes.latest_deleted_id();
        }
    }

    fn undo_note_delete(&mut self) {
        if let Some(id) = self.personal_notes.undo_delete() {
            if let Some(section) = self
                .personal_notes
                .get(id)
                .and_then(|note| SECTIONS.iter().position(|s| s.id == note.section_id))
            {
                self.transient_reveals
                    .insert(section, self.completed_count());
            }
        }
        self.last_deleted_note = self.personal_notes.latest_deleted_id();
    }

    fn move_personal_note(&mut self, id: u64, section: usize, updated_at_ms: u64) {
        if section > self.index {
            return;
        }
        if self
            .personal_notes
            .move_note(id, SECTIONS[section].id, updated_at_ms)
        {
            self.composer_target = Some(section);
            self.draft_section = None;
            self.transient_reveals
                .insert(section, self.completed_count());
            self.expanded_note_sections.insert(section);
        }
    }
}

fn keep(s: &mut Fixture, tx: &mut Tx) {
    s.audio.tick(tx.clock(), s.clock_ms);
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    if s.keep_note_at(created_at_ms).is_some() {
        tx.focus("recording-note-input", true);
        tx.animated();
    }
}

pub(super) fn bar(s: &Fixture, t: &ResolvedTheme, wide: bool) -> El {
    let index = s.note_target();
    let target = if index == s.index && s.phase == Phase::Listening {
        "Live section"
    } else {
        &SECTIONS[index].title
    };
    let mut heading = row()
        .h(28.0)
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(if s.editing_note.is_some() {
                "Editing note"
            } else {
                "Note to"
            })
            .font(t.type_.caption)
            .color(t.colors.muted),
        )
        .child(
            text(target)
                .key("recording-note-target")
                .font(t.type_.caption_medium)
                .color(t.colors.text)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if s.composer_target.is_some()
        || s.draft_section.is_some()
        || s.browsing_history
        || s.unseen_sections > 0
    {
        let label = if !s.recording {
            "Latest section".to_owned()
        } else if s.unseen_sections > 0 {
            format!("Back to live · {} new", s.unseen_sections)
        } else {
            "Back to live".to_owned()
        };
        heading = heading.child(
            Button::new(label)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut Fixture, tx| {
                    s.follow_live();
                    tx.scroll_into_view(format!("recording-section-{}", s.index));
                    tx.animated();
                })
                .build(&t.kit)
                .key("recording-note-follow-live"),
        );
    }
    if let Some(id) = s.editing_note {
        heading = heading.child(note_options(s, id, t));
    }
    let input = text_input(s.note_draft(), NOTE_TEXT)
        .key("recording-note-input")
        .label(format!("Your note for {target}"))
        .w_full()
        .min_w(0.0)
        .color(t.colors.text)
        .placeholder("Add a note, in your own words…", t.colors.muted)
        .caret(t.colors.text, t.kit.selection())
        .no_focus_ring()
        .on_edit(Fixture::edit_note_draft)
        .on_pointer_down_capture(|s: &mut Fixture, _, _| {
            s.begin_note_draft();
        })
        .on_input_key(|s: &mut Fixture, event, tx| {
            if s.composer_target.is_none()
                && s.editing_note.is_none()
                && event.key != Key::Tab
                && event.key != Key::Escape
            {
                s.begin_note_draft();
            }
            if s.note_draft().preedit().is_some() {
                return false;
            }
            if event.key == Key::Enter && !event.mods.shift {
                keep(s, tx);
                return true;
            }
            if event.key == Key::Escape && s.editing_note.is_some() {
                s.cancel_note_edit();
                tx.focus("recording-note-input", true);
                return true;
            }
            false
        })
        .on_submit(keep);
    let save = IconButton::new(t.kit.glyph.check_small)
        .label(if s.editing_note.is_some() {
            "Keep edited note"
        } else {
            "Keep note"
        })
        .help("Keep note · Return; Shift Return for a new line")
        .disabled(s.note_draft().text.trim().is_empty() || s.note_draft().preedit().is_some())
        .on_press_tx(keep)
        .build(&t.kit)
        .key("recording-note-keep");
    let body = col()
        .key("recording-note-composer")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .fill(t.surface.panel)
        .border(0.5, t.surface.border)
        .focus_within_ring(1.0, 0.0, t.colors.focus.alpha(0.45))
        .child(heading)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .center_y()
                .child(
                    rune::auto_grow(input, 1, 4)
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(26.0)
                        .max_h(90.0),
                )
                .child(save),
        );
    let body = if s.last_deleted_note.is_some() {
        col()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(
                row()
                    .key("recording-note-undo-notice")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text("Note moved to Trash")
                            .font(t.type_.caption)
                            .color(t.colors.muted)
                            .grow(1.0),
                    )
                    .child(
                        Button::new("Undo")
                            .variant(ButtonVariant::Ghost)
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut Fixture| s.undo_note_delete())
                            .build(&t.kit)
                            .key("recording-note-undo"),
                    ),
            )
            .child(body)
    } else {
        body
    };
    row()
        .key("recording-note-footer")
        .w_full()
        .min_w(0.0)
        .justify_center()
        .px(24.0)
        .pt(12.0)
        .pb(16.0)
        .fill(t.colors.page)
        .child(
            row()
                .w_full()
                .max_w(if wide { 872.0 } else { 600.0 })
                .min_w(0.0)
                .gap(24.0)
                .child(body.w(0.0).grow(1.0).max_w(600.0))
                .children(wide.then(|| el().w(248.0))),
        )
}

pub(super) fn margin(s: &Fixture, index: usize, t: &ResolvedTheme) -> El {
    let notes: Vec<_> = s
        .personal_notes
        .notes()
        .iter()
        .filter(|n| n.section_id == SECTIONS[index].id)
        .collect();
    let mut margin = col()
        .key(format!("recording-margin-{index}"))
        .w_full()
        .min_w(0.0)
        .gap(12.0);
    if notes.is_empty() {
        return margin;
    }
    if (index < s.index || s.phase == Phase::Ready) && !s.section_expanded(index) {
        let count = format!(
            "{} {}",
            notes.len(),
            if notes.len() == 1 { "note" } else { "notes" }
        );
        return margin.child(
            crate::ui::surfaces::reading_note(row(), rune::oklch(0.78, 0.14, 250.0), t)
                .key(format!("recording-note-count-{index}"))
                .role("button")
                .label(format!("Show {count}"))
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .w_full()
                .h(28.0)
                .px(14.0)
                .center_y()
                .hover(t.colors.hover)
                .focus_ring(2.0, 2.0, t.colors.focus)
                .on_press(move |s: &mut Fixture| {
                    s.select_note_section(index);
                    s.collapsed_sections.remove(&index);
                    s.expanded_sections.insert(index);
                })
                .child(
                    text(count)
                        .font(t.type_.caption_medium)
                        .color(t.colors.muted),
                ),
        );
    }
    let expanded = s.expanded_note_sections.contains(&index);
    let start = if expanded {
        0
    } else {
        notes.len().saturating_sub(2)
    };
    for note in &notes[start..] {
        let id = note.id;
        let text_key = format!("recording-personal-text-{id}");
        let text_expanded = s.expanded_note_text.contains(&id);
        let clipped = rune::memo::layout_size(&text_key).is_some_and(|[_, h]| h >= 87.5);
        let mut note_text = text(&note.text)
            .key(text_key)
            .font(t.type_.body_large.lh(22.0))
            .color(t.colors.muted)
            .wrap();
        if !text_expanded {
            note_text = note_text.max_lines(4);
        }
        let mut preview =
            crate::ui::surfaces::reading_note(col(), rune::oklch(0.78, 0.14, 250.0), t)
                .key(format!("recording-personal-note-{id}"))
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(6.0)
                .gap(6.0)
                .fill(if s.editing_note == Some(id) {
                    t.colors.hover
                } else {
                    Color::TRANSPARENT
                })
                .hover(t.colors.hover)
                .role("button")
                .label(format!("Edit your note at {}", clock(note.media_time_ms)))
                .focusable(true)
                .cursor(rune::Cursor::Text)
                .focus_ring(2.0, 2.0, t.colors.focus)
                .on_press_tx(move |s: &mut Fixture, tx| {
                    s.open_personal_note(id);
                    tx.focus("recording-note-input", true);
                    tx.animated();
                })
                .child(note_text);
        let mut footer = row().w_full().min_w(0.0).gap(8.0).center_y().child(
            text(format!(
                "{} · {}",
                if s.edit_drafts
                    .get(&id)
                    .is_some_and(|draft| draft.text.trim() != note.text)
                {
                    "Unsaved edit"
                } else {
                    "Your note"
                },
                clock(note.media_time_ms)
            ))
            .font(t.type_.caption.features("'tnum' 1"))
            .color(t.colors.muted)
            .grow(1.0),
        );
        if clipped || text_expanded {
            footer = footer.child(
                Button::new(if text_expanded {
                    "Show less"
                } else {
                    "Read full note"
                })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut Fixture| {
                    if !s.expanded_note_text.remove(&id) {
                        s.expanded_note_text.insert(id);
                    }
                })
                .build(&t.kit)
                .key(format!("recording-note-read-{id}")),
            );
        }
        preview = preview.child(footer);
        margin = margin.child(preview);
    }
    if notes.len() > 2 {
        margin = margin.child(
            Button::new(if expanded {
                "Show fewer notes".into()
            } else {
                format!("Show all {} notes", notes.len())
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut Fixture| {
                if !s.expanded_note_sections.remove(&index) {
                    s.expanded_note_sections.insert(index);
                }
            })
            .build(&t.kit)
            .key(format!("recording-notes-density-{index}")),
        );
    }
    margin
}

fn note_options(s: &Fixture, id: u64, t: &ResolvedTheme) -> El {
    static MORE: Icon = Icon {
        name: "recording-note-options",
        view: 16.0,
        body: r#"<g fill="currentColor"><circle cx="3.5" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="12.5" cy="8" r="1"/></g>"#,
    };
    let current = s.personal_notes.get(id).map(|n| n.section_id);
    let mut moves = PopupMenu::new();
    for (index, section) in SECTIONS.iter().enumerate().take(s.index + 1) {
        moves = moves.item(
            PopupItem::new(format!("move-{index}"), &section.title)
                .checked(current == Some(section.id)),
        );
    }
    let menu = PopupMenu::new()
        .submenu("Move to section", moves)
        .item(PopupItem::new("cancel", "Cancel edit"))
        .separator()
        .item(PopupItem::new("delete", "Move note to Trash").symbol("trash"));
    IconButton::new(&MORE)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label("Note options")
        .help("Move, cancel edit, or move note to Trash")
        .on_press_tx(move |_: &mut Fixture, tx| {
            tx.popup_menu(
                menu.clone(),
                "recording-note-options",
                move |s: &mut Fixture, picked, tx| {
                    match picked {
                        Some("cancel") => s.cancel_note_edit(),
                        Some("delete") => s.delete_personal_note(id),
                        Some(key) => {
                            if let Some(index) = key
                                .strip_prefix("move-")
                                .and_then(|v| v.parse::<usize>().ok())
                            {
                                s.move_personal_note(
                                    id,
                                    index,
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_millis() as u64,
                                );
                            }
                        }
                        None => {}
                    }
                    tx.animated();
                },
            );
        })
        .build(&t.kit)
        .key("recording-note-options")
}
