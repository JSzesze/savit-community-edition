//! Local attachments for the recording playground, independent of account notes.
use serde::{Deserialize, Serialize};

const SNAPSHOT_VERSION: u32 = 1;
const FIXTURE_RECORDING_ID: &str = "lantern-design-call-v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SectionNote {
    pub id: u64,
    pub recording_id: String,
    pub section_id: usize,
    pub text: String,
    pub media_time_ms: u64,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug)]
pub(super) struct SectionNotes {
    recording_id: String,
    notes: Vec<SectionNote>,
    // Deletion order is retained so Undo restores the most recent removal.
    trashed: Vec<SectionNote>,
    next_id: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    recording_id: String,
    notes: Vec<SectionNote>,
    trashed: Vec<SectionNote>,
    next_id: u64,
}

#[derive(Serialize)]
struct SnapshotRef<'a> {
    version: u32,
    recording_id: &'a str,
    notes: &'a [SectionNote],
    trashed: &'a [SectionNote],
    next_id: u64,
}

impl Default for SectionNotes {
    fn default() -> Self {
        Self::for_recording(FIXTURE_RECORDING_ID)
    }
}

impl SectionNotes {
    pub(super) fn for_recording(recording_id: &str) -> Self {
        assert!(
            !recording_id.trim().is_empty(),
            "notes require a recording identity"
        );
        Self {
            recording_id: recording_id.to_owned(),
            notes: Vec::new(),
            trashed: Vec::new(),
            next_id: 1,
        }
    }

    pub(super) fn recording_id(&self) -> &str {
        &self.recording_id
    }

    pub(super) fn notes(&self) -> &[SectionNote] {
        &self.notes
    }

    pub(super) fn append(
        &mut self,
        section_id: usize,
        text: &str,
        media_time_ms: u64,
        created_at_ms: u64,
    ) -> Option<u64> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let next_id = self.next_id.checked_add(1)?;
        let id = self.next_id;
        self.notes.push(SectionNote {
            id,
            recording_id: self.recording_id.clone(),
            section_id,
            text: text.to_owned(),
            media_time_ms,
            created_at_ms,
            updated_at_ms: created_at_ms,
        });
        self.next_id = next_id;
        Some(id)
    }

    /// Edits never change a note's section or original media/creation times.
    pub(super) fn update(&mut self, id: u64, text: &str, updated_at_ms: u64) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let Some(note) = self.notes.iter_mut().find(|note| note.id == id) else {
            return false;
        };
        note.text = text.to_owned();
        note.updated_at_ms = updated_at_ms;
        true
    }

    pub(super) fn get(&self, id: u64) -> Option<&SectionNote> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// Removing a note is recoverable. Its complete attachment travels to Trash.
    pub(super) fn soft_delete(&mut self, id: u64) -> bool {
        let Some(index) = self.notes.iter().position(|note| note.id == id) else {
            return false;
        };
        self.trashed.push(self.notes.remove(index));
        true
    }

    pub(super) fn undo_delete(&mut self) -> Option<u64> {
        let note = self.trashed.pop()?;
        let id = note.id;
        let index = self
            .notes
            .binary_search_by_key(&id, |note| note.id)
            .unwrap_or_else(|index| index);
        self.notes.insert(index, note);
        Some(id)
    }

    pub(super) fn trash_len(&self) -> usize {
        self.trashed.len()
    }

    pub(super) fn latest_deleted_id(&self) -> Option<u64> {
        self.trashed.last().map(|note| note.id)
    }

    /// Explicit reassignment preserves identity and its place in the audio timeline.
    pub(super) fn move_note(&mut self, id: u64, section_id: usize, updated_at_ms: u64) -> bool {
        let Some(note) = self.notes.iter_mut().find(|note| note.id == id) else {
            return false;
        };
        note.section_id = section_id;
        note.updated_at_ms = updated_at_ms;
        true
    }

    pub(super) fn snapshot(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&SnapshotRef {
            version: SNAPSHOT_VERSION,
            recording_id: &self.recording_id,
            notes: &self.notes,
            trashed: &self.trashed,
            next_id: self.next_id,
        })
    }

    /// Reject malformed snapshots instead of dropping, repairing or reassigning notes.
    pub(super) fn restore(json: &str) -> Result<Self, serde_json::Error> {
        let snapshot: Snapshot = serde_json::from_str(json)?;
        let invalid = |message: &str| <serde_json::Error as serde::de::Error>::custom(message);
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(invalid("unsupported notes snapshot version"));
        }
        if snapshot.recording_id.trim().is_empty() {
            return Err(invalid("notes snapshot has no recording identity"));
        }
        let mut ids = std::collections::HashSet::new();
        let mut max_id = 0;
        for note in snapshot.notes.iter().chain(&snapshot.trashed) {
            if note.id == 0 || !ids.insert(note.id) {
                return Err(invalid(
                    "notes snapshot has duplicate or invalid identities",
                ));
            }
            if note.recording_id != snapshot.recording_id {
                return Err(invalid("note belongs to a different recording"));
            }
            if note.text.trim().is_empty() {
                return Err(invalid("notes snapshot contains an empty note"));
            }
            max_id = max_id.max(note.id);
        }
        if !snapshot
            .notes
            .windows(2)
            .all(|pair| pair[0].id < pair[1].id)
        {
            return Err(invalid("active notes are out of creation order"));
        }
        if snapshot.next_id == 0 || snapshot.next_id <= max_id {
            return Err(invalid("notes snapshot would reuse an identity"));
        }
        Ok(Self {
            recording_id: snapshot.recording_id,
            notes: snapshot.notes,
            trashed: snapshot.trashed,
            next_id: snapshot.next_id,
        })
    }

    /// A journal reader should supply its expected recording to prevent cross-recording restore.
    pub(super) fn restore_for(recording_id: &str, json: &str) -> Result<Self, serde_json::Error> {
        let notes = Self::restore(json)?;
        if notes.recording_id != recording_id {
            return Err(<serde_json::Error as serde::de::Error>::custom(
                "notes snapshot does not belong to this recording",
            ));
        }
        Ok(notes)
    }

    pub(super) fn clear(&mut self) {
        self.notes.clear();
        self.trashed.clear();
        self.next_id = 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_submissions_do_not_create_notes_or_consume_ids() {
        let mut notes = SectionNotes::default();
        for text in ["", " \t\n", "\u{2003}\r\n"] {
            assert_eq!(notes.append(19, text, 42_000, 900), None);
        }
        assert!(notes.notes().is_empty());
        assert_eq!(notes.append(19, "First thought", 42_000, 900), Some(1));
    }

    #[test]
    fn ids_and_section_attachments_stay_stable_across_interleaved_notes_and_edits() {
        let mut notes = SectionNotes::default();
        let first = notes.append(0, "First section", 35_000, 1_000).unwrap();
        let second = notes.append(39, "Later section", 280_000, 2_000).unwrap();
        let third = notes.append(0, "Return to first", 300_000, 3_000).unwrap();
        assert_eq!([first, second, third], [1, 2, 3]);
        assert!(notes.update(second, "Updated later section", 4_000));
        assert_eq!(notes.get(first).unwrap().section_id, 0);
        assert_eq!(notes.get(second).unwrap().section_id, 39);
        assert_eq!(notes.get(third).unwrap().section_id, 0);
        assert_eq!(
            notes.notes().iter().map(|note| note.id).collect::<Vec<_>>(),
            [first, second, third]
        );
        assert_eq!(notes.get(first).unwrap().text, "First section");
        assert_eq!(notes.get(third).unwrap().text, "Return to first");
    }

    #[test]
    fn editing_preserves_the_original_media_time_and_creation_time() {
        let mut notes = SectionNotes::default();
        let id = notes.append(59, "Original", 493_500, 15_000).unwrap();
        assert_eq!(notes.get(id).unwrap().updated_at_ms, 15_000);
        assert!(notes.update(id, "  Revised thought  ", 20_000));
        assert_eq!(
            notes.get(id),
            Some(&SectionNote {
                id,
                recording_id: FIXTURE_RECORDING_ID.into(),
                section_id: 59,
                text: "Revised thought".into(),
                media_time_ms: 493_500,
                created_at_ms: 15_000,
                updated_at_ms: 20_000,
            })
        );
    }

    #[test]
    fn trim_preserves_internal_newlines_and_spacing() {
        let mut notes = SectionNotes::default();
        let id = notes
            .append(19, "\n First line\n\nSecond  line\t\n", 0, 0)
            .unwrap();
        assert_eq!(notes.get(id).unwrap().text, "First line\n\nSecond  line");
        assert!(notes.update(id, "\tEdited\n  indented detail\n", 5));
        assert_eq!(notes.get(id).unwrap().text, "Edited\n  indented detail");
    }

    #[test]
    fn rejected_edits_leave_existing_text_and_timestamps_untouched() {
        let mut notes = SectionNotes::default();
        let id = notes.append(0, "Keep this", 12_500, 1_000).unwrap();
        let original = notes.get(id).unwrap().clone();
        assert!(!notes.update(id, " \n\t", 9_000));
        assert!(!notes.update(99, "Missing note", 9_000));
        assert_eq!(notes.get(id), Some(&original));
        assert!(notes.get(99).is_none());
        assert_eq!(notes.notes().len(), 1);
    }

    #[test]
    fn clear_resets_the_local_store_and_new_store_identity_sequence() {
        let mut notes = SectionNotes::default();
        notes.append(0, "Old recording note", 2_000, 10);
        notes.append(19, "Another note", 5_000, 20);
        notes.clear();
        assert!(notes.notes().is_empty());
        assert!(notes.get(1).is_none());
        assert_eq!(notes.append(39, "New recording", 0, 30), Some(1));
        assert_eq!(notes.notes()[0].section_id, 39);
    }

    #[test]
    fn delete_is_recoverable_in_original_order_and_repeated_delete_does_not_duplicate_trash() {
        let mut notes = SectionNotes::for_recording("recording-a");
        let first = notes.append(101, "First", 30_000, 1_000).unwrap();
        let second = notes.append(102, "Second", 50_000, 2_000).unwrap();
        let third = notes.append(103, "Third", 70_000, 3_000).unwrap();
        let original = notes.get(second).unwrap().clone();
        assert!(notes.soft_delete(second));
        assert!(!notes.soft_delete(second));
        assert!(notes.get(second).is_none());
        assert_eq!(notes.trash_len(), 1);
        assert_eq!(notes.latest_deleted_id(), Some(second));
        assert_eq!(
            notes.notes().iter().map(|n| n.id).collect::<Vec<_>>(),
            [first, third]
        );
        assert_eq!(notes.undo_delete(), Some(second));
        assert_eq!(notes.get(second), Some(&original));
        assert_eq!(
            notes.notes().iter().map(|n| n.id).collect::<Vec<_>>(),
            [first, second, third]
        );
        assert_eq!(notes.undo_delete(), None);
        assert!(notes.soft_delete(first));
        assert!(notes.soft_delete(third));
        assert_eq!(notes.undo_delete(), Some(third));
        assert_eq!(notes.undo_delete(), Some(first));
    }

    #[test]
    fn moving_a_note_changes_only_its_section_and_edit_time() {
        let mut notes = SectionNotes::for_recording("recording-a");
        let id = notes
            .append(101, "Keep my timeline position", 280_000, 2_000)
            .unwrap();
        let original = notes.get(id).unwrap().clone();
        assert!(notes.move_note(id, 104, 9_000));
        let moved = notes.get(id).unwrap();
        assert_eq!(moved.recording_id, original.recording_id);
        assert_eq!(moved.id, original.id);
        assert_eq!(moved.text, original.text);
        assert_eq!(moved.media_time_ms, original.media_time_ms);
        assert_eq!(moved.created_at_ms, original.created_at_ms);
        assert_eq!(moved.section_id, 104);
        assert_eq!(moved.updated_at_ms, 9_000);
        assert!(!notes.move_note(999, 104, 10_000));
        assert!(notes.soft_delete(id));
        assert!(!notes.move_note(id, 105, 10_000));
        assert_eq!(notes.undo_delete(), Some(id));
        assert_eq!(notes.get(id).unwrap().section_id, 104);
    }

    #[test]
    fn journal_roundtrip_preserves_scope_trash_and_identity_sequence() {
        let mut notes = SectionNotes::for_recording("recording-a");
        let first = notes
            .append(101, "First\nwith detail", 30_000, 1_000)
            .unwrap();
        let second = notes.append(102, "Second", 50_000, 2_000).unwrap();
        notes.move_note(first, 103, 3_000);
        notes.soft_delete(second);
        let json = notes.snapshot().unwrap();
        let mut recovered = SectionNotes::restore_for("recording-a", &json).unwrap();
        assert_eq!(recovered.recording_id(), "recording-a");
        assert_eq!(recovered.notes(), notes.notes());
        assert_eq!(recovered.trash_len(), 1);
        assert_eq!(recovered.undo_delete(), Some(second));
        assert_eq!(recovered.get(first).unwrap().section_id, 103);
        assert_eq!(recovered.append(104, "Third", 70_000, 4_000), Some(3));
        assert!(SectionNotes::restore_for("recording-b", &json).is_err());
    }

    #[test]
    fn invalid_journals_are_rejected_without_repairing_or_losing_notes() {
        let mut notes = SectionNotes::for_recording("recording-a");
        notes.append(101, "First", 30_000, 1_000);
        notes.append(102, "Second", 50_000, 2_000);
        let original =
            serde_json::from_str::<serde_json::Value>(&notes.snapshot().unwrap()).unwrap();
        let variants: Vec<serde_json::Value> = vec![
            {
                let mut v = original.clone();
                v["version"] = 2.into();
                v
            },
            {
                let mut v = original.clone();
                v["notes"][1]["id"] = 1.into();
                v
            },
            {
                let mut v = original.clone();
                v["notes"][1]["recording_id"] = "recording-b".into();
                v
            },
            {
                let mut v = original.clone();
                v["notes"][0]["text"] = " \n".into();
                v
            },
            {
                let mut v = original.clone();
                v["next_id"] = 2.into();
                v
            },
            {
                let mut v = original.clone();
                v["notes"].as_array_mut().unwrap().reverse();
                v
            },
            {
                let mut v = original.clone();
                v["recording_id"] = "".into();
                v
            },
        ];
        for variant in variants {
            assert!(
                SectionNotes::restore(&variant.to_string()).is_err(),
                "accepted invalid journal: {variant}"
            );
        }
        assert!(SectionNotes::restore("{truncated").is_err());
        assert_eq!(notes.notes().len(), 2);
        assert_eq!(notes.get(1).unwrap().text, "First");
    }

    #[test]
    fn resetting_a_store_clears_recoverable_notes_but_keeps_the_recording_scope() {
        let mut notes = SectionNotes::for_recording("recording-a");
        let id = notes.append(101, "Old", 30_000, 1_000).unwrap();
        notes.soft_delete(id);
        notes.clear();
        assert!(notes.notes().is_empty());
        assert_eq!(notes.trash_len(), 0);
        assert_eq!(notes.undo_delete(), None);
        assert_eq!(notes.recording_id(), "recording-a");
        assert_eq!(notes.append(102, "New", 0, 2_000), Some(1));
    }
}
