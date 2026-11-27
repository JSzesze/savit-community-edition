//! Recording notes are ordinary attached notes with a section anchor. Their
//! journal and requests use the same account cache and annotation writer.
use crate::{
    ApiError, Cache, Event, State,
    annotations::{PendingNoteSave, SelectionDraft, Write},
    client::{Annotation, AnnotationAnchor, AnnotationNote, RecordingSectionAnchor},
    store::annotation_journal::{self, AnnotationDraft, AnnotationJournal},
};
use rune::{TextEdit, Tx};
use serde_json::json;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Personal notes can precede the model's first section. This is an ordinary
/// recording anchor, retained even when generated sections later acquire names.
pub(crate) const PENDING_SECTION_ID: &str = "recording-pending";

pub(crate) struct MeetingNotes {
    pub document: Option<String>,
    pub journal: AnnotationJournal,
    pub persisted: AnnotationJournal,
    pub target: Option<String>,
    pub following: bool,
    pub draft: TextEdit,
    pub draft_key: Option<String>,
    pub editing: Option<String>,
    pub error: Option<String>,
    pub undo: Option<(String, u64)>,
    busy: HashSet<String>,
    next_poll: Instant,
}
impl Default for MeetingNotes {
    fn default() -> Self {
        Self {
            document: None,
            journal: Default::default(),
            persisted: Default::default(),
            target: None,
            following: false,
            draft: Default::default(),
            draft_key: None,
            editing: None,
            error: None,
            undo: None,
            busy: Default::default(),
            next_poll: Instant::now(),
        }
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn identity(kind: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{kind}-{}-{}-{}",
        now(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn write(path: &str, body: serde_json::Value) -> Write {
    Write {
        created_annotation: None,
        path: path.into(),
        pending_save: None,
        editor_generation: 0,
        body,
        clear_draft: None,
        draft_for: None,
    }
}

impl State {
    pub(crate) fn meeting_notes_retry(&mut self) {
        self.meeting_notes.next_poll = Instant::now();
    }
    pub(crate) fn meeting_notes_preview(&mut self) {
        self.meeting_notes.document = self.meeting.document_id.clone();
        let Some(section) = self.meeting_note_target() else {
            return;
        };
        let anchor = self.meeting_note_anchor(&section);
        self.meeting_notes.journal.items = vec![Annotation {
            id: "preview-annotation".into(),
            client_id: "preview-section".into(),
            source_key: format!(
                "recording:{}",
                self.meeting.document_id.as_deref().unwrap_or_default()
            ),
            source_hash: "recording".into(),
            anchor: anchor.clone(),
            color: "blue".into(),
            revision: 1,
            created_at: 1.0,
            updated_at: 1.0,
            notes: vec![AnnotationNote {
                id: "preview-note".into(),
                client_id: "preview-note-client".into(),
                text: "Check the compact recording controls in the next design review.".into(),
                media_time_ms: Some(19000),
                revision: 1,
                created_at: 1.0,
                updated_at: 1.0,
            }],
        }];
        let key = format!("section:{section}");
        self.meeting_notes.journal.drafts.insert(
            key.clone(),
            AnnotationDraft {
                anchor,
                ..Default::default()
            },
        );
        self.meeting_notes.draft_key = Some(key);
    }
    pub(crate) fn meeting_note_sections(&self) -> Vec<&crate::meeting_view::MeetingSection> {
        let note = if self.meeting.final_insights() {
            self.meeting
                .final_note
                .as_ref()
                .or(self.meeting.live_note.as_ref())
        } else {
            self.meeting
                .live_note
                .as_ref()
                .or(self.meeting.final_note.as_ref())
        };
        note.map(|n| n.sections.iter().collect())
            .unwrap_or_default()
    }
    pub(crate) fn meeting_note_target(&self) -> Option<String> {
        self.meeting_notes
            .target
            .clone()
            .or_else(|| {
                self.meeting_notes
                    .draft_key
                    .as_ref()
                    .filter(|_| {
                        !self.meeting_notes.following && !self.meeting_notes.draft.text.is_empty()
                    })
                    .and_then(|key| self.meeting_notes.journal.drafts.get(key))
                    .and_then(|d| {
                        d.anchor
                            .recording_section
                            .as_ref()
                            .map(|s| s.section_id.clone())
                    })
            })
            .or_else(|| self.meeting_note_sections().last().map(|s| s.id.clone()))
            .or_else(|| self.meeting.document_id.as_ref().map(|_| PENDING_SECTION_ID.into()))
    }
    pub(crate) fn meeting_note_anchor(&self, section_id: &str) -> AnnotationAnchor {
        let sections = self.meeting_note_sections();
        let index = sections.iter().position(|s| s.id == section_id);
        let start = index.and_then(|i| self.meeting.section_span(i).map(|span|span.0))
            .or_else(||index.and_then(|i| sections[i].start_seconds)).unwrap_or(0.0);
        let end = index.and_then(|i| self.meeting.section_span(i).map(|span|span.1)).or_else(||index
            .and_then(|i| sections.get(i + 1))
            .and_then(|s| s.start_seconds))
            .unwrap_or(self.meeting.duration.max(self.meeting.elapsed));
        AnnotationAnchor {
            recording_section: Some(RecordingSectionAnchor {
                section_id: section_id.into(),
                start_ms: (start.max(0.0) * 1000.0) as u64,
                end_ms: (end.max(start) * 1000.0) as u64,
            }),
            ..Default::default()
        }
    }

    /// Regenerating the AI draft may remove a section identity. Assign each
    /// attached note once for presentation without rewriting its stored anchor
    /// or original media/creation timestamps.
    pub(crate) fn meeting_note_display_section(
        &self,
        annotation: &Annotation,
        note: &crate::client::AnnotationNote,
    ) -> Option<String> {
        let anchor = annotation.anchor.recording_section.as_ref()?;
        let sections = self.meeting_note_sections();
        if sections.iter().any(|section| section.id == anchor.section_id) {
            return Some(anchor.section_id.clone());
        }
        if sections.is_empty() {
            return self.meeting.document_id.as_ref().map(|_| PENDING_SECTION_ID.into());
        }
        let mut strongest: Option<(&str, u64)> = None;
        let mut nearest: Option<(&str, u64)> = None;
        let time = note.media_time_ms.unwrap_or_else(|| {
            anchor.start_ms.saturating_add(anchor.end_ms.saturating_sub(anchor.start_ms) / 2)
        });
        for section in sections {
            let span = self.meeting_note_anchor(&section.id).recording_section?;
            let overlap = span.end_ms.min(anchor.end_ms)
                .saturating_sub(span.start_ms.max(anchor.start_ms));
            // Strict comparison leaves the first section in place on ties.
            if overlap > 0 && strongest.is_none_or(|(_, best)| overlap > best) {
                strongest = Some((&section.id, overlap));
            }
            let distance = if time < span.start_ms {
                span.start_ms - time
            } else {
                time.saturating_sub(span.end_ms)
            };
            if nearest.is_none_or(|(_, best)| distance < best) {
                nearest = Some((&section.id, distance));
            }
        }
        strongest.or(nearest).map(|(id, _)| id.to_owned())
    }
    fn meeting_notes_save_local(&mut self) -> bool {
        let (Some(session), Some(document)) =
            (&self.connection.session, &self.meeting_notes.document)
        else {
            return false;
        };
        let result = Cache::for_session(session).and_then(|cache| {
            cache.access(&|| true, |store| {
                store.save_annotation_journal_changes(
                    document,
                    &self.meeting_notes.persisted,
                    &mut self.meeting_notes.journal,
                )
            })
        });
        match result {
            Ok(Some(())) => {
                self.meeting_notes.persisted = self.meeting_notes.journal.clone();
                true
            }
            Ok(None) => false,
            Err(error) => {
                self.meeting_notes.error = Some(error.message());
                false
            }
        }
    }
    fn meeting_notes_stash(&mut self) -> bool {
        let Some(key) = self.meeting_notes.draft_key.clone() else {
            return false;
        };
        let body = self.meeting_notes.draft.text.clone();
        let clean = self.meeting_notes.journal.drafts.get(&key)
            == self.meeting_notes.persisted.drafts.get(&key);
        let Some(draft) = self.meeting_notes.journal.drafts.get_mut(&key) else {
            return false;
        };
        let media = if body.trim().is_empty() {
            None
        } else if self.meeting.phase.capturing() && body != draft.text {
            Some((self.meeting.elapsed.max(0.0) * 1000.0) as u64)
        } else {
            draft.media_time_ms
        };
        if draft.text == body && draft.media_time_ms == media && clean {
            return false;
        }
        draft.text = body;
        draft.media_time_ms = media;
        self.meeting_notes_save_local()
    }
    fn meeting_notes_load_editor(&mut self) {
        let Some(section) = self.meeting_note_target() else {
            return;
        };
        let key = self
            .meeting_notes
            .editing
            .as_ref()
            .map(|id| format!("edit:{id}"))
            .unwrap_or_else(|| format!("section:{section}"));
        if self.meeting_notes.draft_key.as_ref() == Some(&key)
            && self.meeting_notes.journal.drafts.contains_key(&key)
        {
            return;
        }
        self.meeting_notes_stash();
        let anchor = self.meeting_note_anchor(&section);
        self.meeting_notes
            .journal
            .drafts
            .entry(key.clone())
            .or_insert_with(|| AnnotationDraft {
                text: String::new(),
                annotation_client_id: identity("section"),
                note_id: None,
                note_client_id: identity("note"),
                anchor,
                media_time_ms: None,
                created_at_ms: now(),
                expected_revision: None,
            });
        self.meeting_notes.draft = TextEdit::new(&self.meeting_notes.journal.drafts[&key].text);
        self.meeting_notes.draft_key = Some(key);
        self.meeting_notes_save_local();
    }
    pub(crate) fn meeting_note_select(&mut self, section: String) {
        self.meeting_notes_stash();
        self.meeting_notes.target = Some(section);
        self.meeting_notes.following = false;
        self.meeting_notes.editing = None;
        self.meeting_notes_load_editor();
    }
    pub(crate) fn meeting_note_follow(&mut self) {
        self.meeting_notes_stash();
        self.meeting_notes.target = None;
        self.meeting_notes.following = true;
        self.meeting_notes.editing = None;
        self.meeting_notes.draft_key = None;
        self.meeting_notes.draft = Default::default();
        self.meeting_notes_load_editor();
    }
    pub(crate) fn meeting_note_edit(&mut self, id: String) {
        let item = self.meeting_notes.journal.items.iter().find_map(|a| {
            a.notes
                .iter()
                .find(|n| n.id == id)
                .map(|n| (a.clone(), n.clone()))
        });
        let Some((annotation, note)) = item else {
            return;
        };
        if note.id.starts_with("local:") {
            return;
        }
        self.meeting_notes_stash();
        self.meeting_notes.target = annotation
            .anchor
            .recording_section
            .as_ref()
            .map(|s| s.section_id.clone());
        self.meeting_notes.editing = Some(id.clone());
        self.meeting_notes
            .journal
            .drafts
            .entry(format!("edit:{id}"))
            .or_insert(AnnotationDraft {
                text: note.text,
                annotation_client_id: annotation.client_id,
                note_id: Some(id),
                note_client_id: note.client_id,
                anchor: annotation.anchor,
                media_time_ms: note.media_time_ms,
                created_at_ms: note.created_at as u64,
                expected_revision: Some(note.revision),
            });
        self.meeting_notes_load_editor();
    }
    pub(crate) fn meeting_note_cancel(&mut self) {
        if self.meeting_notes.editing.take().is_some() {
            if let Some(key) = self.meeting_notes.draft_key.take() {
                self.meeting_notes.journal.drafts.remove(&key);
            }
            self.meeting_notes.draft = Default::default();
            self.meeting_notes_save_local();
            self.meeting_notes_load_editor();
        }
    }
    pub(crate) fn meeting_note_keep(&mut self) {
        if self.meeting_notes.draft.text.trim().is_empty()
            || self.meeting_notes.draft.preedit().is_some()
        {
            return;
        }
        self.meeting_notes_stash();
        let Some(key) = self.meeting_notes.draft_key.clone() else {
            return;
        };
        let Some(mut draft) = self.meeting_notes.journal.drafts.get(&key).cloned() else {
            return;
        };
        let Some(document) = self.meeting_notes.document.clone() else {
            return;
        };
        let before = self.meeting_notes.journal.clone();
        if draft.note_id.is_none() {
            if self.meeting.phase.capturing() {
                draft.media_time_ms = Some((self.meeting.elapsed.max(0.0) * 1000.0) as u64)
            } else if draft.media_time_ms.is_none() {
                draft.media_time_ms =
                    Some((self.meeting.playback_position.max(0.0) * 1000.0) as u64)
            }
            draft.created_at_ms = now();
            if let Some(section) = draft
                .anchor
                .recording_section
                .as_ref()
                .map(|s| s.section_id.clone())
                .filter(|id| id == PENDING_SECTION_ID || self.meeting_note_sections().iter().any(|s| &s.id == id))
            {
                draft.anchor = self.meeting_note_anchor(&section);
            }
        }
        let body = draft.text.trim().to_owned();
        let existing = self.meeting_notes.journal.items.iter().position(|a| {
            a.anchor.recording_section.as_ref().map(|s| &s.section_id)
                == draft
                    .anchor
                    .recording_section
                    .as_ref()
                    .map(|s| &s.section_id)
        });
        let mut operation;
        if let Some(note_id) = &draft.note_id {
            operation = write(
                "note",
                json!({"noteId":note_id,"expectedRevision":draft.expected_revision,"text":body}),
            );
            for a in &mut self.meeting_notes.journal.items {
                if let Some(n) = a.notes.iter_mut().find(|n| &n.id == note_id) {
                    n.text = body.clone();
                    n.updated_at = now() as f64;
                }
            }
        } else {
            let annotation = existing.map(|i| self.meeting_notes.journal.items[i].clone());
            let note = AnnotationNote {
                id: format!("local:{}", draft.note_client_id),
                client_id: draft.note_client_id.clone(),
                text: body.clone(),
                revision: 0,
                created_at: draft.created_at_ms as f64,
                updated_at: draft.created_at_ms as f64,
                media_time_ms: draft.media_time_ms,
            };
            if let Some(annotation) = annotation.as_ref().filter(|a| !a.id.starts_with("local:")) {
                operation = write(
                    "note",
                    json!({"annotationId":annotation.id,"clientId":draft.note_client_id,"text":body,"mediaTimeMs":draft.media_time_ms,"createdAtMs":draft.created_at_ms}),
                );
                self.meeting_notes.journal.items[existing.unwrap()]
                    .notes
                    .push(note);
            } else {
                if let Some(annotation) = &annotation {
                    draft.annotation_client_id = annotation.client_id.clone();
                    draft.anchor = annotation.anchor.clone();
                }
                let selection = SelectionDraft {
                    anchor: draft.anchor.clone(),
                    source_key: format!("recording:{document}"),
                    source_hash: "recording".into(),
                    client_id: draft.annotation_client_id.clone(),
                };
                operation = write(
                    "create",
                    json!({"documentId":document,"clientId":selection.client_id,"sourceKey":selection.source_key,"sourceHash":selection.source_hash,"anchor":selection.anchor,"color":"blue"}),
                );
                operation.pending_save = Some(PendingNoteSave {
                    selection,
                    note_client_id: draft.note_client_id.clone(),
                    text: body.clone(),
                    editor_generation: 0,
                    media_time_ms: draft.media_time_ms,
                    created_at_ms: Some(draft.created_at_ms),
                });
                if let Some(index) = existing {
                    self.meeting_notes.journal.items[index].notes.push(note)
                } else {
                    self.meeting_notes.journal.items.push(Annotation {
                        id: format!("local:{}", draft.annotation_client_id),
                        client_id: draft.annotation_client_id.clone(),
                        source_key: format!("recording:{document}"),
                        source_hash: "recording".into(),
                        anchor: draft.anchor.clone(),
                        color: "blue".into(),
                        revision: 0,
                        created_at: draft.created_at_ms as f64,
                        updated_at: draft.created_at_ms as f64,
                        notes: vec![note],
                    });
                }
            }
        }
        operation.clear_draft = Some(body);
        operation.draft_for = draft.note_id.clone();
        self.meeting_notes
            .journal
            .enqueue(identity("write"), operation);
        self.meeting_notes.journal.drafts.remove(&key);
        if !self.meeting_notes_save_local() {
            self.meeting_notes.journal = before;
            return;
        }
        // Hold the submitted section until the user explicitly returns to live.
        self.meeting_notes.editing = None;
        self.meeting_notes.draft_key = None;
        self.meeting_notes.draft = Default::default();
        self.meeting_notes.error = None;
        self.meeting_notes.next_poll = Instant::now();
        self.meeting_notes_load_editor();
    }
    pub(crate) fn meeting_note_trash(&mut self, id: String) {
        let found = self
            .meeting_notes
            .journal
            .items
            .iter()
            .flat_map(|a| &a.notes)
            .find(|n| n.id == id)
            .cloned();
        let Some(note) = found else { return };
        if note.id.starts_with("local:") {
            return;
        }
        let before = self.meeting_notes.journal.clone();
        let mut tombstone = note.clone();
        tombstone.revision += 1;
        self.meeting_notes.journal.trashed.push(
            crate::store::annotation_journal::TrashedAnnotationNote {
                annotation_id: self
                    .meeting_notes
                    .journal
                    .items
                    .iter()
                    .find(|a| a.notes.iter().any(|n| n.id == id))
                    .unwrap()
                    .id
                    .clone(),
                note: tombstone,
            },
        );
        self.meeting_notes.journal.enqueue(
            identity("trash"),
            write(
                "note/delete",
                json!({"noteId":id,"expectedRevision":note.revision}),
            ),
        );
        for a in &mut self.meeting_notes.journal.items {
            a.notes.retain(|n| n.id != id);
        }
        if self.meeting_notes_save_local() {
            self.meeting_notes.undo = Some((id, note.revision + 1));
            self.meeting_notes.next_poll = Instant::now();
        } else {
            self.meeting_notes.journal = before;
        }
    }
    pub(crate) fn meeting_note_undo(&mut self) {
        let Some((id, revision)) = self.meeting_notes.undo.clone() else {
            return;
        };
        let before = self.meeting_notes.journal.clone();
        self.meeting_notes.journal.enqueue(
            identity("restore"),
            write(
                "note/restore",
                json!({"noteId":id,"expectedRevision":revision}),
            ),
        );
        if let Some(index) = self
            .meeting_notes
            .journal
            .trashed
            .iter()
            .position(|t| t.note.id == id)
        {
            let restored = self.meeting_notes.journal.trashed.remove(index);
            if let Some(annotation) = self
                .meeting_notes
                .journal
                .items
                .iter_mut()
                .find(|a| a.id == restored.annotation_id)
            {
                let mut note = restored.note;
                note.revision += 1;
                annotation.notes.push(note);
            }
        }
        if self.meeting_notes_save_local() {
            self.meeting_notes.undo = None;
            self.meeting_notes.next_poll = Instant::now();
        } else {
            self.meeting_notes.journal = before;
        }
    }
    pub(crate) fn meeting_note_move(&mut self, id: String, section: String) {
        let Some(note) = self
            .meeting_notes
            .journal
            .items
            .iter()
            .flat_map(|a| &a.notes)
            .find(|n| n.id == id)
            .cloned()
        else {
            return;
        };
        if id.starts_with("local:") {
            return;
        }
        let Some(document) = self.meeting_notes.document.clone() else {
            return;
        };
        let before = self.meeting_notes.journal.clone();
        let target = self
            .meeting_notes
            .journal
            .items
            .iter()
            .find(|a| {
                a.anchor
                    .recording_section
                    .as_ref()
                    .is_some_and(|s| s.section_id == section)
            })
            .cloned();
        let body = if let Some(target) = target {
            if target.id.starts_with("local:") {
                json!({"noteId":id,"expectedRevision":note.revision,"annotationClientId":target.client_id})
            } else {
                json!({"noteId":id,"expectedRevision":note.revision,"annotationId":target.id})
            }
        } else {
            let client = identity("section");
            let anchor = self.meeting_note_anchor(&section);
            self.meeting_notes.journal.enqueue(identity("anchor"),write("create",json!({"documentId":document,"clientId":client,"sourceKey":format!("recording:{document}"),"sourceHash":"recording","anchor":anchor,"color":"blue"})));
            self.meeting_notes.journal.items.push(Annotation {
                id: format!("local:{client}"),
                client_id: client.clone(),
                source_key: format!("recording:{document}"),
                source_hash: "recording".into(),
                anchor,
                color: "blue".into(),
                created_at: now() as f64,
                updated_at: now() as f64,
                ..Default::default()
            });
            json!({"noteId":id,"expectedRevision":note.revision,"annotationClientId":client})
        };
        self.meeting_notes
            .journal
            .enqueue(identity("move"), write("note/move", body));
        if self.meeting_notes_save_local() {
            self.meeting_notes.next_poll = Instant::now();
        } else {
            self.meeting_notes.journal = before;
        }
    }
    pub(crate) fn poll_meeting_notes(&mut self, tx: &mut Tx) -> bool {
        if self.demo || self.connection.session.is_none() {
            return false;
        }
        let mut changed = false;
        if self.meeting_notes.document != self.meeting.document_id {
            self.meeting_notes_stash();
            let mut next = MeetingNotes::default();
            next.busy = std::mem::take(&mut self.meeting_notes.busy);
            next.document = self.meeting.document_id.clone();
            if let (Some(session), Some(document)) = (&self.connection.session, &next.document) {
                match Cache::for_session(session).and_then(|cache| {
                    cache.access(&|| true, |s| s.read_annotation_journal(document))
                }) {
                    Ok(Some(journal)) => {
                        next.persisted = journal.clone();
                        next.undo = journal
                            .trashed
                            .last()
                            .map(|t| (t.note.id.clone(), t.note.revision));
                        next.journal = journal;
                    }
                    Err(e) => next.error = Some(e.message()),
                    _ => {}
                }
            }
            self.meeting_notes = next;
            changed = true;
        }
        self.meeting_notes_load_editor();
        changed |= self.meeting_notes_stash();
        tx.wake_after(Duration::from_millis(300));
        if Instant::now() < self.meeting_notes.next_poll {
            return changed;
        }
        self.meeting_notes.next_poll = Instant::now() + Duration::from_secs(8);
        let session = self.connection.session.clone().unwrap();
        let Ok(cache) = Cache::for_session(&session) else {
            return changed;
        };
        let mut documents = cache
            .access(&|| true, |s| s.pending_annotation_documents())
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Some(document) = &self.meeting_notes.document {
            if !documents.contains(document) {
                documents.push(document.clone());
            }
        }
        for document in documents.into_iter().take(32) {
            if !self.meeting_notes.busy.insert(document.clone()) {
                continue;
            }
            let session = session.clone();
            let cache = cache.clone();
            let worker = self.worker();
            std::thread::spawn(move || {
                let result =
                    annotation_journal::flush(&cache, &session, &document, || worker.active())
                        .and_then(|journal| {
                            if !journal.pending.is_empty() {
                                return Ok(journal);
                            }
                            let remote = crate::client::annotations_read(&session, &document)?;
                            if remote.user_id != cache.user || remote.document_id != document {
                                return Err(ApiError::Unauthorized);
                            }
                            cache
                                .access(&|| worker.active(), |s| {
                                    let mut latest = s.read_annotation_journal(&document)?;
                                    latest.merge_remote(&remote);
                                    s.save_annotation_journal(&document, &mut latest)?;
                                    Ok(latest)
                                })?
                                .ok_or(ApiError::Unauthorized)
                        });
                worker.send(Event::MeetingNotes(document, result));
            });
        }
        changed
    }
    pub(crate) fn meeting_notes_received(
        &mut self,
        document: String,
        result: Result<AnnotationJournal, ApiError>,
    ) {
        self.meeting_notes.busy.remove(&document);
        if self.meeting_notes.document.as_ref() != Some(&document) {
            return;
        }
        match result {
            Ok(journal) => {
                // A worker may finish after a newer keystroke/local commit. Always
                // reload the current transaction rather than installing its snapshot.
                let fresh = self
                    .connection
                    .session
                    .as_ref()
                    .and_then(|s| Cache::for_session(s).ok())
                    .and_then(|cache| {
                        cache
                            .access(&|| true, |s| s.read_annotation_journal(&document))
                            .ok()
                            .flatten()
                    })
                    .unwrap_or(journal);
                self.meeting_notes.persisted = fresh.clone();
                self.meeting_notes.journal = fresh;
                self.meeting_notes.error = None;
            }
            Err(e) => self.meeting_notes.error = Some(e.message()),
        }
    }
    pub(crate) fn meeting_notes_checkpoint(&mut self) {
        if self.meeting.phase.capturing()
            && !self.meeting_notes.draft.text.trim().is_empty()
            && self.meeting_notes.editing.is_none()
        {
            if let Some(draft) = self
                .meeting_notes
                .draft_key
                .as_ref()
                .and_then(|key| self.meeting_notes.journal.drafts.get_mut(key))
            {
                draft.media_time_ms = Some((self.meeting.elapsed.max(0.0) * 1000.0) as u64);
            }
        }
        self.meeting_notes_stash();
    }
}

#[cfg(test)]
#[path = "meeting_notes_tests.rs"]
mod tests;
