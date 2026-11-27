//! Integration coverage for the live composer and shared durable note journal.
use super::*;
use crate::{
    client::{Session, User},
    meeting_view::{MeetingNote, MeetingPhase, MeetingSection},
};

struct Fixture {
    state: State,
    cache: Cache,
}
impl Fixture {
    fn new() -> Self {
        let mut state = State::default();
        let session = Session {
            access_token: "test-only-no-network".into(),
            api_base_url: "https://meeting-note-tests.convex.site".into(),
            user: User {
                id: Some(identity("test-owner")),
                ..Default::default()
            },
        };
        let cache = Cache::for_session(&session).unwrap();
        state.connection.session = Some(session);
        state.meeting.document_id = Some("recording1".into());
        state.meeting.duration = 120.0;
        state.meeting.phase = MeetingPhase::Ready;
        state.meeting.live_note = Some(MeetingNote {
            title: "Planning".into(),
            sections: vec![section("section-one", 0.0), section("section-two", 40.0)],
        });
        state.meeting_notes.document = Some("recording1".into());
        state.meeting_notes_load_editor();
        Self { state, cache }
    }
    fn disk(&self) -> AnnotationJournal {
        self.cache
            .access(&|| true, |s| s.read_annotation_journal("recording1"))
            .unwrap()
            .unwrap()
    }
    fn seed_note(&mut self) {
        self.state.meeting_notes.journal.items.push(Annotation {
            id: "server-section".into(),
            client_id: "section-client".into(),
            source_key: "recording:recording1".into(),
            source_hash: "recording".into(),
            anchor: self.state.meeting_note_anchor("section-one"),
            revision: 3,
            notes: vec![AnnotationNote {
                id: "server-note".into(),
                client_id: "note-client".into(),
                text: "Saved thought".into(),
                revision: 2,
                created_at: 123000.0,
                updated_at: 124000.0,
                media_time_ms: Some(18500),
            }],
            ..Default::default()
        });
        assert!(self.state.meeting_notes_save_local());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.cache.erase();
    }
}
fn section(id: &str, start: f64) -> MeetingSection {
    MeetingSection {
        id: id.into(),
        heading: id.into(),
        start_seconds: Some(start),
        ..Default::default()
    }
}

fn waiting_for_sections(f: &mut Fixture) {
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.duration = 0.0;
    f.state.meeting.elapsed = 12.5;
    f.state.meeting.live_note = None;
    f.state.meeting_notes.target = None;
    f.state.meeting_notes.draft_key = None;
    f.state.meeting_notes.draft = Default::default();
    f.state.meeting_notes_load_editor();
}

#[test]
fn note_before_first_ai_section_is_durable_and_remains_visible_when_evidence_starts_later() {
    let mut f = Fixture::new();
    waiting_for_sections(&mut f);
    assert_eq!(f.state.meeting_note_target().as_deref(), Some(PENDING_SECTION_ID));
    assert!(f.state.meeting_notes.draft_key.is_some());
    f.state.meeting_notes.draft = TextEdit::new("Remember the opening question");
    f.state.meeting_notes_checkpoint();
    f.state.meeting.elapsed = 18.75;
    f.state.meeting_note_keep();
    let before = f.disk();
    let anchor = before.items[0].anchor.recording_section.as_ref().unwrap();
    assert_eq!(anchor.section_id, PENDING_SECTION_ID);
    assert_eq!(anchor.start_ms, 0);
    assert_eq!(anchor.end_ms, 18750);
    let note = &before.items[0].notes[0];
    assert_eq!(note.media_time_ms, Some(18750));
    assert!(note.created_at > 0.0);
    assert_eq!(before.pending[0].write.path, "create");
    assert_eq!(before.pending[0].write.pending_save.as_ref().unwrap().media_time_ms, Some(18750));
    assert_eq!(f.state.meeting_note_display_section(&before.items[0], note).as_deref(), Some(PENDING_SECTION_ID));

    // Restore from disk, then receive an AI section whose first evidence is
    // later than both the note and its stored span. Zero overlap must not hide it.
    f.state.meeting_notes = MeetingNotes::default();
    f.state.meeting_notes.document = Some("recording1".into());
    f.state.meeting_notes.journal = f.disk();
    f.state.meeting_notes.persisted = f.state.meeting_notes.journal.clone();
    f.state.meeting.live_note = Some(MeetingNote {
        sections: vec![section("first-ai", 25.0), section("second-ai", 60.0)],
        ..Default::default()
    });
    f.state.meeting.elapsed = 90.0;
    let restored = &f.state.meeting_notes.journal.items[0];
    let note = &restored.notes[0];
    assert_eq!(f.state.meeting_note_display_section(restored, note).as_deref(), Some("first-ai"));
    assert_eq!(restored.anchor, before.items[0].anchor);
    assert_eq!(note.media_time_ms, before.items[0].notes[0].media_time_ms);
    assert_eq!(note.created_at, before.items[0].notes[0].created_at);
    assert_eq!(f.disk().pending.len(), 1);
}

#[test]
fn pending_draft_keeps_its_target_across_first_ai_arrival_until_explicit_follow() {
    let mut f = Fixture::new();
    waiting_for_sections(&mut f);
    f.state.meeting_notes.draft = TextEdit::new("Still writing the first thought");
    f.state.meeting_notes_checkpoint();
    f.state.meeting.live_note = Some(MeetingNote {
        sections: vec![section("first-ai", 25.0)],
        ..Default::default()
    });
    f.state.meeting_notes_load_editor();
    assert_eq!(f.state.meeting_note_target().as_deref(), Some(PENDING_SECTION_ID));
    assert_eq!(f.state.meeting_notes.draft.text, "Still writing the first thought");
    assert_eq!(f.disk().drafts["section:recording-pending"].media_time_ms, Some(12500));
    f.state.meeting_note_follow();
    assert_eq!(f.state.meeting_note_target().as_deref(), Some("first-ai"));
    assert!(f.state.meeting_notes.draft.text.is_empty());
    assert_eq!(f.disk().drafts["section:recording-pending"].text, "Still writing the first thought");
}

#[test]
fn orphan_assignment_prefers_strongest_overlap_then_nearest_time_with_first_tie() {
    let mut f = Fixture::new();
    f.seed_note();
    let mut annotation = f.state.meeting_notes.journal.items[0].clone();
    let anchor = annotation.anchor.recording_section.as_mut().unwrap();
    anchor.section_id = "merged-away".into();
    anchor.start_ms = 30000;
    anchor.end_ms = 50000;
    // Equal 10 second overlap in each section resolves to the first exactly once.
    assert_eq!(f.state.meeting_note_display_section(&annotation, &annotation.notes[0]).as_deref(), Some("section-one"));
    annotation.anchor.recording_section.as_mut().unwrap().end_ms = 60000;
    assert_eq!(f.state.meeting_note_display_section(&annotation, &annotation.notes[0]).as_deref(), Some("section-two"));

    f.state.meeting.live_note.as_mut().unwrap().sections = vec![section("later-one", 25.0), section("later-two", 60.0)];
    annotation.anchor.recording_section.as_mut().unwrap().start_ms = 0;
    annotation.anchor.recording_section.as_mut().unwrap().end_ms = 0;
    annotation.notes[0].media_time_ms = Some(80000);
    assert_eq!(f.state.meeting_note_display_section(&annotation, &annotation.notes[0]).as_deref(), Some("later-two"));
    annotation.notes[0].media_time_ms = Some(1000);
    assert_eq!(f.state.meeting_note_display_section(&annotation, &annotation.notes[0]).as_deref(), Some("later-one"));
    annotation.notes[0].media_time_ms = None;
    assert_eq!(f.state.meeting_note_display_section(&annotation, &annotation.notes[0]).as_deref(), Some("later-one"));
}

#[test]
fn section_navigation_preserves_independent_new_note_and_edit_drafts() {
    let mut f = Fixture::new();
    f.seed_note();
    f.state.meeting_note_select("section-one".into());
    f.state.meeting_notes.draft = TextEdit::new("New thought for one");
    f.state.meeting_note_select("section-two".into());
    f.state.meeting_notes.draft = TextEdit::new("New thought for two");
    f.state.meeting_note_edit("server-note".into());
    f.state.meeting_notes.draft = TextEdit::new("Unfinished existing-note edit");
    f.state.meeting_note_select("section-two".into());
    assert_eq!(f.state.meeting_notes.draft.text, "New thought for two");
    f.state.meeting_note_edit("server-note".into());
    assert_eq!(
        f.state.meeting_notes.draft.text,
        "Unfinished existing-note edit"
    );
    f.state.meeting_note_cancel();
    assert_eq!(f.state.meeting_notes.draft.text, "New thought for one");
    assert_eq!(
        f.disk().drafts["section:section-two"].text,
        "New thought for two"
    );
    assert!(!f.disk().drafts.contains_key("edit:server-note"));
}

#[test]
fn live_draft_stays_targeted_through_new_sections_until_explicit_follow() {
    let mut f = Fixture::new();
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 52.0;
    f.state.meeting_notes.draft = TextEdit::new("Finish this thought");
    f.state.meeting_notes_checkpoint();
    f.state
        .meeting
        .live_note
        .as_mut()
        .unwrap()
        .sections
        .push(section("section-three", 60.0));
    f.state.meeting_notes_load_editor();
    assert_eq!(
        f.state.meeting_note_target().as_deref(),
        Some("section-two")
    );
    assert_eq!(f.state.meeting_notes.draft.text, "Finish this thought");
    f.state.meeting_note_follow();
    assert_eq!(
        f.state.meeting_note_target().as_deref(),
        Some("section-three")
    );
    assert_eq!(f.state.meeting_notes.draft.text, "");
    assert_eq!(
        f.disk().drafts["section:section-two"].text,
        "Finish this thought"
    );
}

#[test]
fn explicit_follow_on_the_current_latest_section_resumes_future_handoffs() {
    let mut f = Fixture::new();
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 52.0;
    f.state.meeting_notes.draft = TextEdit::new("Keep this draft available");
    f.state.meeting_notes_checkpoint();
    f.state.meeting_note_follow();
    // Resuming before another section exists must still take effect when it
    // subsequently arrives; preserving the old draft cannot silently repin it.
    f.state
        .meeting
        .live_note
        .as_mut()
        .unwrap()
        .sections
        .push(section("section-three", 60.0));
    f.state.meeting_notes_load_editor();
    assert_eq!(
        f.state.meeting_note_target().as_deref(),
        Some("section-three")
    );
    assert_eq!(
        f.disk().drafts["section:section-two"].text,
        "Keep this draft available"
    );
    f.state.meeting_note_select("section-two".into());
    assert_eq!(
        f.state.meeting_notes.draft.text,
        "Keep this draft available"
    );
}

#[test]
fn live_draft_keeps_capture_timestamp_when_saved_after_stop() {
    let mut f = Fixture::new();
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 52.75;
    f.state.meeting_notes.draft = TextEdit::new("Capture-time thought");
    f.state.meeting_notes_checkpoint();
    f.state.meeting_stop();
    f.state.meeting_notes_checkpoint();
    f.state.meeting.phase = MeetingPhase::Ready;
    f.state.meeting.playback_position = 0.0;
    f.state.meeting_note_keep();
    let saved = f.disk();
    let note = &saved.items[0].notes[0];
    assert_eq!(note.media_time_ms, Some(52750));
    assert!(note.created_at > 0.0);
    let pending = saved.pending[0].write.pending_save.as_ref().unwrap();
    assert_eq!(pending.media_time_ms, Some(52750));
    assert_eq!(pending.created_at_ms, Some(note.created_at as u64));
}

#[test]
fn blank_live_editor_does_not_stamp_a_new_playback_note_with_old_capture_time() {
    let mut f = Fixture::new();
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 52.75;
    f.state.meeting_notes_checkpoint();
    f.state.meeting_stop();
    f.state.meeting_notes_checkpoint();
    f.state.meeting.phase = MeetingPhase::Ready;
    f.state.meeting.playback_position = 8.0;
    f.state.meeting_notes.draft = TextEdit::new("Started while listening back");
    f.state.meeting_note_keep();
    assert_eq!(f.disk().items[0].notes[0].media_time_ms, Some(8000));
}

#[test]
fn growing_live_section_anchor_contains_the_committed_media_timestamp() {
    let mut f = Fixture::new();
    f.state.meeting.duration = 0.0;
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 52.0;
    f.state.meeting_notes.draft_key = None;
    f.state.meeting_notes.journal.drafts.clear();
    f.state.meeting_notes_load_editor();
    f.state.meeting_notes.draft = TextEdit::new("The section continues growing");
    f.state.meeting_notes_checkpoint();
    f.state.meeting.elapsed = 65.0;
    f.state.meeting_note_keep();
    let journal = f.disk();
    let item = &journal.items[0];
    let anchor = item.anchor.recording_section.as_ref().unwrap();
    assert_eq!(anchor.section_id, "section-two");
    assert!(
        anchor.start_ms <= 65000 && anchor.end_ms >= 65000,
        "section span must cover the evidence time"
    );
    assert_eq!(item.notes[0].media_time_ms, Some(65000));
}

#[test]
fn playback_timestamp_and_atomic_commit_survive_reopening_the_journal() {
    let mut f = Fixture::new();
    f.state.meeting.playback_position = 23.125;
    f.state.meeting_notes.draft = TextEdit::new("Playback thought");
    f.state.meeting_note_keep();
    let saved = f.disk();
    assert_eq!(saved.items.len(), 1);
    assert_eq!(saved.pending.len(), 1);
    assert_eq!(saved.items[0].notes[0].media_time_ms, Some(23125));
    assert_eq!(saved.pending[0].write.path, "create");
    assert_eq!(
        saved.pending[0].write.pending_save.as_ref().unwrap().text,
        "Playback thought"
    );
    assert!(
        saved
            .drafts
            .get("section:section-two")
            .is_none_or(|draft| draft.text.is_empty())
    );
    f.state.meeting_notes = MeetingNotes::default();
    f.state.meeting_notes.document = Some("recording1".into());
    f.state.meeting_notes.journal = f.disk();
    f.state.meeting_notes_load_editor();
    assert_eq!(
        f.state.meeting_notes.journal.items[0].notes[0].text,
        "Playback thought"
    );
    assert_eq!(f.state.meeting_notes.journal.pending.len(), 1);
}

#[test]
fn editing_preserves_original_media_and_creation_times() {
    let mut f = Fixture::new();
    f.seed_note();
    f.state.meeting.phase = MeetingPhase::Recording;
    f.state.meeting.elapsed = 99.0;
    f.state.meeting_note_edit("server-note".into());
    f.state.meeting_notes.draft = TextEdit::new("Revised thought");
    f.state.meeting_note_keep();
    let saved = f.disk();
    let note = &saved.items[0].notes[0];
    assert_eq!(note.media_time_ms, Some(18500));
    assert_eq!(note.created_at, 123000.0);
    assert_eq!(saved.pending[0].write.body["expectedRevision"], 2);
    assert_eq!(saved.pending[0].write.body["text"], "Revised thought");
    assert!(saved.pending[0].write.body.get("mediaTimeMs").is_none());
}

#[test]
fn late_worker_completion_cannot_remove_the_active_blank_editor_draft() {
    let mut f = Fixture::new();
    // Editor creation and a worker finishing a prior read can happen before the
    // first keystroke. The active draft must remain usable afterwards.
    let old = f.disk();
    f.state.meeting_notes_received("recording1".into(), Ok(old));
    f.state.meeting_notes.draft = TextEdit::new("Typed after the refresh");
    f.state.meeting_note_keep();
    assert_eq!(f.disk().pending.len(), 1);
    assert_eq!(f.disk().items[0].notes[0].text, "Typed after the refresh");
}

#[test]
fn worker_completion_preserves_keystrokes_newer_than_the_disk_checkpoint() {
    let mut f = Fixture::new();
    f.state.meeting_notes.draft = TextEdit::new("Checkpointed");
    f.state.meeting_notes_checkpoint();
    let old = f.disk();
    f.state.meeting_notes.draft = TextEdit::new("Newer keystrokes");
    f.state.meeting_notes_received("recording1".into(), Ok(old));
    assert_eq!(f.state.meeting_notes.draft.text, "Newer keystrokes");
    f.state.meeting_notes_checkpoint();
    assert_eq!(
        f.disk().drafts["section:section-two"].text,
        "Newer keystrokes"
    );
}

#[test]
fn unfinished_new_and_existing_note_edits_restore_after_relaunch() {
    let mut f = Fixture::new();
    f.seed_note();
    f.state.meeting_note_select("section-two".into());
    f.state.meeting_notes.draft = TextEdit::new("Unfinished new note");
    f.state.meeting_notes_checkpoint();
    f.state.meeting_note_edit("server-note".into());
    f.state.meeting_notes.draft = TextEdit::new("Unfinished saved-note edit");
    f.state.meeting_notes_checkpoint();
    let journal = f.disk();
    f.state.meeting_notes = MeetingNotes::default();
    f.state.meeting_notes.document = Some("recording1".into());
    f.state.meeting_notes.journal = journal.clone();
    f.state.meeting_notes.persisted = journal;
    f.state.meeting_note_select("section-two".into());
    assert_eq!(f.state.meeting_notes.draft.text, "Unfinished new note");
    f.state.meeting_note_edit("server-note".into());
    assert_eq!(
        f.state.meeting_notes.draft.text,
        "Unfinished saved-note edit"
    );
    assert_eq!(
        f.state.meeting_notes.journal.drafts["edit:server-note"].media_time_ms,
        Some(18500)
    );
}

#[test]
fn failed_stale_checkpoint_retries_without_losing_the_editor_text() {
    let mut f = Fixture::new();
    f.state.meeting_notes.draft = TextEdit::new("First draft");
    f.state.meeting_notes_checkpoint();
    // A receipt commits between the UI's last read and the next keystroke.
    f.cache
        .access(&|| true, |store| {
            let mut latest = store.read_annotation_journal("recording1")?;
            store.save_annotation_journal("recording1", &mut latest)
        })
        .unwrap();
    f.state.meeting_notes.draft = TextEdit::new("Newer draft after receipt");
    f.state.meeting_notes_checkpoint();
    f.state.meeting_notes_checkpoint();
    assert_eq!(
        f.disk().drafts["section:section-two"].text,
        "Newer draft after receipt"
    );
}

#[test]
fn trash_and_undo_are_durable_ordered_operations_with_original_identity() {
    let mut f = Fixture::new();
    f.seed_note();
    f.state.meeting_note_trash("server-note".into());
    let trash = f.disk();
    assert!(trash.items[0].notes.is_empty());
    assert_eq!(trash.trashed[0].note.media_time_ms, Some(18500));
    assert_eq!(trash.pending[0].write.path, "note/delete");
    f.state.meeting_note_undo();
    let undo = f.disk();
    assert_eq!(undo.pending.len(), 2);
    assert_eq!(undo.pending[1].write.path, "note/restore");
    assert_eq!(undo.pending[1].write.body["noteId"], "server-note");
    assert_eq!(undo.pending[1].write.body["expectedRevision"], 3);
    assert_eq!(undo.items[0].notes[0].id, "server-note");
    assert_eq!(undo.items[0].notes[0].media_time_ms, Some(18500));
    assert_eq!(undo.items[0].notes[0].created_at, 123000.0);
    assert!(f.state.meeting_notes.undo.is_none());
}

#[test]
fn moving_to_a_new_section_durably_queues_anchor_before_note_without_changing_timestamp() {
    let mut f = Fixture::new();
    f.seed_note();
    f.state
        .meeting_note_move("server-note".into(), "section-two".into());
    let saved = f.disk();
    assert_eq!(saved.pending.len(), 2);
    assert_eq!(saved.pending[0].write.path, "create");
    assert_eq!(saved.pending[1].write.path, "note/move");
    assert_eq!(
        saved.pending[0].write.body["anchor"]["recordingSection"]["sectionId"],
        "section-two"
    );
    assert_eq!(
        saved.pending[1].write.body["annotationClientId"],
        saved.pending[0].write.body["clientId"]
    );
    assert_eq!(saved.pending[1].write.body["noteId"], "server-note");
    assert_eq!(saved.pending[1].write.body["expectedRevision"], 2);
    let note = saved
        .items
        .iter()
        .flat_map(|a| &a.notes)
        .find(|n| n.id == "server-note")
        .unwrap();
    assert_eq!(note.media_time_ms, Some(18500));
    assert_eq!(note.created_at, 123000.0);
}
