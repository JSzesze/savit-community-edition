//! Durable drafts and pending writes for the shared annotation-note model.
//! This journals the existing annotation executor; it owns no transport or timer.
use super::{Store, valid_id};
use crate::{
    ApiError,
    annotations::{self, Write},
    client::{self, Annotation, AnnotationAnchor, AnnotationNote, Annotations, Session},
    sync::Cache,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct AnnotationDraft {
    pub text: String,
    pub annotation_client_id: String,
    pub note_id: Option<String>,
    pub note_client_id: String,
    pub anchor: AnnotationAnchor,
    pub media_time_ms: Option<u64>,
    pub created_at_ms: u64,
    pub expected_revision: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct QueuedAnnotationWrite {
    pub id: String,
    pub write: Write,
    #[serde(default)]
    pub last_error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TrashedAnnotationNote {
    pub annotation_id: String,
    pub note: AnnotationNote,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct AnnotationJournal {
    /// Local CAS generation, independent of server annotation revisions.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub items: Vec<Annotation>,
    #[serde(default)]
    pub drafts: BTreeMap<String, AnnotationDraft>,
    #[serde(default)]
    pub pending: Vec<QueuedAnnotationWrite>,
    #[serde(default)]
    pub trashed: Vec<TrashedAnnotationNote>,
}
impl AnnotationJournal {
    pub fn enqueue(&mut self, id: String, write: Write) {
        if !self.pending.iter().any(|entry| entry.id == id) {
            self.pending.push(QueuedAnnotationWrite {
                id,
                write,
                last_error: None,
            });
        }
    }
    /// Replace optimistic identities by server identities, matching client IDs.
    /// Other pending local notes survive an earlier note's acknowledgment.
    pub fn upsert_receipt(&mut self, value: Annotation) {
        let index = self.items.iter().position(|item| {
            item.id == value.id || (!item.client_id.is_empty() && item.client_id == value.client_id)
        });
        if index.is_some_and(|i| {
            self.items[i].revision > value.revision && !self.items[i].id.starts_with("local:")
        }) {
            return;
        }
        // A retried move may return only its destination. Remove acknowledged
        // note identities from other anchors so a retry cannot duplicate a note.
        for item in &mut self.items {
            if item.id != value.id && item.client_id != value.client_id {
                item.notes.retain(|note| {
                    !value.notes.iter().any(|saved| {
                        saved.id == note.id
                            || (!saved.client_id.is_empty() && saved.client_id == note.client_id)
                    })
                });
            }
        }
        if let Some(index) = index {
            let mut value = value;
            for note in &self.items[index].notes {
                if note.id.starts_with("local:")
                    && !value
                        .notes
                        .iter()
                        .any(|saved| saved.id == note.id || saved.client_id == note.client_id)
                {
                    value.notes.push(note.clone());
                }
            }
            self.items[index] = value;
        } else {
            self.items.push(value);
        }
        // A receipt for an earlier operation can include a note whose later
        // local edit/deletion is still queued. Keep that local intent visible.
        for operation in &self.pending {
            let write = &operation.write;
            let Some(id) = write.body.get("noteId").and_then(serde_json::Value::as_str) else {
                continue;
            };
            if write.path == "note/delete" {
                for item in &mut self.items {
                    item.notes.retain(|note| note.id != id);
                }
            } else if write.path == "note" {
                if let Some(text) = write.body.get("text").and_then(serde_json::Value::as_str) {
                    for item in &mut self.items {
                        if let Some(note) = item.notes.iter_mut().find(|note| note.id == id) {
                            note.text = text.into();
                        }
                    }
                }
            }
        }
    }
    fn pending_for(&self, item: &Annotation) -> bool {
        self.pending.iter().any(|entry| {
            let write = &entry.write;
            write
                .pending_save
                .as_ref()
                .is_some_and(|save| save.selection.client_id == item.client_id)
                || write.created_annotation.as_ref().is_some_and(|created| {
                    created.id == item.id || created.client_id == item.client_id
                })
                || write
                    .body
                    .get("annotationId")
                    .and_then(serde_json::Value::as_str)
                    == Some(item.id.as_str())
                || write
                    .body
                    .get("noteId")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|id| {
                        item.notes.iter().any(|note| note.id == id)
                            || self
                                .trashed
                                .iter()
                                .any(|trash| trash.annotation_id == item.id && trash.note.id == id)
                    })
        })
    }
    /// Merge a refreshed shared sidecar without replacing pending local changes
    /// or unfinished editor drafts. Newer receipts win over an older read.
    pub fn merge_remote(&mut self, remote: &Annotations) {
        let preserve: Vec<_> = self
            .items
            .iter()
            .filter(|item| self.pending_for(item))
            .cloned()
            .collect();
        let mut merged = Vec::new();
        for remote in &remote.annotations {
            if let Some(local) = self
                .items
                .iter()
                .find(|item| item.id == remote.id || item.client_id == remote.client_id)
            {
                if self.pending_for(local) || local.revision > remote.revision {
                    merged.push(local.clone());
                    continue;
                }
            }
            merged.push(remote.clone());
        }
        for local in preserve {
            if !merged
                .iter()
                .any(|item| item.id == local.id || item.client_id == local.client_id)
            {
                merged.push(local);
            }
        }
        self.items = merged;
    }
    fn validate(&self) -> Result<(), String> {
        if self.pending.len() > 500
            || self.drafts.len() > 500
            || self.items.len() > 500
            || self.trashed.len() > 500
        {
            return Err("This document has too many local note operations.".into());
        }
        let mut ids = HashSet::new();
        for op in &self.pending {
            if op.id.is_empty()
                || op.id.len() > 256
                || !ids.insert(&op.id)
                || !matches!(
                    op.write.path.as_str(),
                    "create"
                        | "note"
                        | "note/delete"
                        | "note/move"
                        | "note/restore"
                        | "update"
                        | "delete"
                        | "restore"
                )
            {
                return Err("Invalid pending annotation operation.".into());
            }
        }
        Ok(())
    }
}
impl Store {
    pub(crate) fn read_annotation_journal(
        &self,
        document: &str,
    ) -> Result<AnnotationJournal, String> {
        let _guard = self.guarded()?;
        if !valid_id(document) {
            return Err("Invalid note document identity.".into());
        }
        let row: Option<(i64, String)> = self
            .connection
            .query_row(
                "SELECT revision,metadata FROM annotation_journal WHERE document_id=?1",
                [document],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let mut journal = match row {
            None => AnnotationJournal::default(),
            Some((revision, json)) => {
                if json.len() > MAX_BYTES {
                    return Err("The local note journal exceeds the supported size.".into());
                }
                let mut journal: AnnotationJournal = serde_json::from_str(&json).map_err(|_| {
                    "The local note journal is damaged; it was retained for recovery.".to_string()
                })?;
                journal.revision =
                    u64::try_from(revision).map_err(|_| "Invalid local note generation.")?;
                journal.validate()?;
                journal
            }
        };
        // Sidecar imports are the same shared entities, including when a journal
        // already exists. Pending local work/drafts survive an offline refresh.
        let cached: Option<String> = self.connection.query_row("SELECT a.metadata FROM annotation_cache a JOIN documents d ON a.id=d.id AND a.source_key=d.source_key WHERE a.id=?1 AND d.trashed_at IS NULL", [document], |row|row.get(0)).optional().map_err(|e|e.to_string())?;
        if let Some(cached) = cached
            .filter(|json| json.len() <= MAX_BYTES)
            .and_then(|json| serde_json::from_str::<Annotations>(&json).ok())
            .filter(|value| value.document_id == document)
        {
            journal.merge_remote(&cached);
        }
        Ok(journal)
    }
    /// Atomically commit local display state, drafts and its corresponding writes.
    /// A stale checkpoint fails instead of overwriting a newer editor generation.
    pub(crate) fn save_annotation_journal(
        &mut self,
        document: &str,
        journal: &mut AnnotationJournal,
    ) -> Result<(), String> {
        let _guard = self.guarded()?;
        if !valid_id(document) {
            return Err("Invalid note document identity.".into());
        }
        journal.validate()?;
        let deleted: bool = self
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1)",
                [document],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if deleted {
            return Err("This document was deleted. Its notes cannot be saved.".into());
        }
        let next = journal
            .revision
            .checked_add(1)
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or("The local note generation is invalid.")?;
        let metadata = serde_json::to_string(journal).map_err(|e| e.to_string())?;
        if metadata.len() > MAX_BYTES {
            return Err("The local note journal exceeds the supported size.".into());
        }
        let changed = if journal.revision == 0 {
            self.connection.execute("INSERT INTO annotation_journal(document_id,revision,metadata) VALUES(?1,?2,?3) ON CONFLICT(document_id) DO NOTHING", params![document,next as i64,metadata]).map_err(|e|e.to_string())?
        } else {
            self.connection.execute("UPDATE annotation_journal SET revision=?2,metadata=?3 WHERE document_id=?1 AND revision=?4", params![document,next as i64,metadata,journal.revision as i64]).map_err(|e|e.to_string())?
        };
        if changed != 1 {
            return Err("The local notes changed. Reload them before saving.".into());
        }
        journal.revision = next;
        Ok(())
    }
    /// Apply UI changes to the latest durable generation. A receipt may arrive
    /// between keystrokes; only differences from the UI's last persisted baseline
    /// are applied, so completed writes and newer server identities stay intact.
    pub(crate) fn save_annotation_journal_changes(
        &mut self,
        document: &str,
        base: &AnnotationJournal,
        local: &mut AnnotationJournal,
    ) -> Result<(), String> {
        for _ in 0..3 {
            let mut latest = self.read_annotation_journal(document)?;
            for key in base.drafts.keys().chain(local.drafts.keys()) {
                if base.drafts.get(key) == local.drafts.get(key) {
                    continue;
                }
                match local.drafts.get(key) {
                    Some(draft) => {
                        latest.drafts.insert(key.clone(), draft.clone());
                    }
                    None => {
                        latest.drafts.remove(key);
                    }
                }
            }
            for operation in &local.pending {
                if !base.pending.iter().any(|old| old.id == operation.id)
                    && !latest
                        .pending
                        .iter()
                        .any(|current| current.id == operation.id)
                {
                    latest.pending.push(operation.clone());
                }
            }
            for desired in &local.items {
                let previous = base
                    .items
                    .iter()
                    .find(|item| item.id == desired.id || item.client_id == desired.client_id);
                if previous == Some(desired) {
                    continue;
                }
                let Some(index) = latest
                    .items
                    .iter()
                    .position(|item| item.id == desired.id || item.client_id == desired.client_id)
                else {
                    latest.items.push(desired.clone());
                    continue;
                };
                let current = &mut latest.items[index];
                for note in &desired.notes {
                    let old = previous.and_then(|item| {
                        item.notes
                            .iter()
                            .find(|old| old.id == note.id || old.client_id == note.client_id)
                    });
                    if old == Some(note) {
                        continue;
                    }
                    if let Some(saved) = current
                        .notes
                        .iter_mut()
                        .find(|saved| saved.id == note.id || saved.client_id == note.client_id)
                    {
                        // Preserve identities/revisions learned by the worker.
                        saved.text = note.text.clone();
                        saved.updated_at = saved.updated_at.max(note.updated_at);
                    } else {
                        current.notes.push(note.clone());
                    }
                }
                if let Some(previous) = previous {
                    for removed in &previous.notes {
                        if !desired.notes.iter().any(|note| {
                            note.id == removed.id || note.client_id == removed.client_id
                        }) {
                            current.notes.retain(|note| {
                                note.id != removed.id && note.client_id != removed.client_id
                            });
                        }
                    }
                }
            }
            for trash in &local.trashed {
                if !base.trashed.iter().any(|old| old.note.id == trash.note.id)
                    && !latest
                        .trashed
                        .iter()
                        .any(|old| old.note.id == trash.note.id)
                {
                    latest.trashed.push(trash.clone());
                }
            }
            for removed in &base.trashed {
                if !local
                    .trashed
                    .iter()
                    .any(|trash| trash.note.id == removed.note.id)
                {
                    latest
                        .trashed
                        .retain(|trash| trash.note.id != removed.note.id);
                }
            }
            match self.save_annotation_journal(document, &mut latest) {
                Ok(()) => {
                    *local = latest;
                    return Ok(());
                }
                Err(error) if error == "The local notes changed. Reload them before saving." => {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        Err("The local notes changed. Your draft is still available; try saving again.".into())
    }
    fn cache_annotation_receipt(
        &mut self,
        document: &str,
        user: &str,
        receipt: &client::AnnotationWrite,
    ) -> Result<(), String> {
        let shared = self.read_annotations(document)?;
        let mut shared = match shared {
            Some(shared) => shared,
            None => {
                let source: Option<String> = {
                    let _guard = self.guarded()?;
                    self.connection
                        .query_row(
                            "SELECT source_key FROM documents WHERE id=?1 AND trashed_at IS NULL",
                            [document],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?
                };
                let Some(source_key) = source else {
                    return Ok(());
                };
                Annotations {
                    user_id: user.into(),
                    document_id: document.into(),
                    source_key,
                    ..Default::default()
                }
            }
        };
        let mut entities = AnnotationJournal {
            items: shared.annotations,
            ..Default::default()
        };
        if let Some(previous) = &receipt.previous_annotation {
            entities.upsert_receipt(previous.clone());
        }
        if let Some(annotation) = &receipt.annotation {
            entities.upsert_receipt(annotation.clone());
        }
        if let Some(deleted) = &receipt.deleted_id {
            entities
                .items
                .retain(|annotation| &annotation.id != deleted);
        }
        shared.annotations = entities.items;
        self.save_annotations_receipt(&shared)?;
        Ok(())
    }
    pub(crate) fn pending_annotation_documents(&self) -> Result<Vec<String>, String> {
        let _guard = self.guarded()?;
        let mut query = self.connection.prepare("SELECT document_id FROM annotation_journal WHERE json_valid(metadata) AND json_array_length(metadata,'$.pending')>0 AND NOT EXISTS(SELECT 1 FROM documents d WHERE d.id=document_id AND d.trashed_at IS NOT NULL) ORDER BY document_id LIMIT 1000").map_err(|e|e.to_string())?;
        query
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

/// Flush queued operations through the normal annotation executor. Each receipt
/// is journaled before continuing; relaunch and failed create->note followups use
/// the same stable client IDs. Cache locks are never held during network calls.
pub(crate) fn flush(
    cache: &Cache,
    session: &Session,
    document: &str,
    active: impl Fn() -> bool,
) -> Result<AnnotationJournal, ApiError> {
    if session.user.id.as_deref() != Some(cache.user.as_str()) || session.api_base_url != cache.api
    {
        return Err(ApiError::Unauthorized);
    }
    flush_with(cache, document, &active, |path, body| {
        client::annotation_write(session, path, body)
    })
}
fn flush_with(
    cache: &Cache,
    document: &str,
    active: &impl Fn() -> bool,
    mut mutate: impl FnMut(&str, &serde_json::Value) -> Result<client::AnnotationWrite, ApiError>,
) -> Result<AnnotationJournal, ApiError> {
    for _ in 0..500 {
        let journal = cache
            .access(active, |store| store.read_annotation_journal(document))?
            .ok_or(ApiError::Unauthorized)?;
        let Some(op) = journal.pending.first().cloned() else {
            return Ok(journal);
        };
        let mut prepared = op.write;
        let resolved = if let Some(client_id) = prepared
            .body
            .get("annotationClientId")
            .and_then(serde_json::Value::as_str)
        {
            journal
                .items
                .iter()
                .find(|item| item.client_id == client_id && !item.id.starts_with("local:"))
                .map(|item| item.id.clone())
                .ok_or_else(|| {
                    ApiError::Other(
                        "The destination section is waiting to sync. Your note was retained."
                            .into(),
                    )
                })
                .map(|id| {
                    if let Some(body) = prepared.body.as_object_mut() {
                        body.remove("annotationClientId");
                        body.insert("annotationId".into(), id.into());
                    }
                })
        } else {
            Ok(())
        };
        let (write, result) = match resolved {
            Ok(()) => {
                annotations::write::execute(prepared, &cache.user, document, active, &mut mutate)
            }
            Err(error) => (prepared, Err(error)),
        };
        let failure = result.as_ref().err().map(ApiError::message);
        let mut processed = false;
        let latest = cache
            .access(active, |store| {
                let mut latest = store.read_annotation_journal(document)?;
                if let Some(index) = latest.pending.iter().position(|queued| queued.id == op.id) {
                    processed = true;
                    if let Some(created) = &write.created_annotation {
                        latest.upsert_receipt(created.clone());
                    }
                    match &result {
                        Ok(receipt) => {
                            store.cache_annotation_receipt(document, &cache.user, receipt)?;
                            latest.pending.remove(index);
                            if let Some(item) = &receipt.previous_annotation {
                                latest.upsert_receipt(item.clone());
                            }
                            if let Some(item) = &receipt.annotation {
                                latest.upsert_receipt(item.clone());
                            }
                            if let Some(id) = &receipt.deleted_id {
                                latest.items.retain(|item| &item.id != id);
                            }
                        }
                        Err(_) => {
                            latest.pending[index].write = write.clone();
                            latest.pending[index].last_error = failure.clone();
                        }
                    }
                    store.save_annotation_journal(document, &mut latest)?;
                }
                Ok(latest)
            })?
            .ok_or(ApiError::Unauthorized)?;
        if processed && let Err(error) = result {
            return Err(error);
        }
        if latest.pending.is_empty() {
            return Ok(latest);
        }
    }
    Err(ApiError::Other(
        "More note changes are waiting to sync.".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        annotations::{PendingNoteSave, SelectionDraft},
        client::RecordingSectionAnchor,
    };
    use serde_json::json;
    const API: &str = "https://notes.convex.site";
    fn anchor() -> AnnotationAnchor {
        AnnotationAnchor {
            recording_section: Some(RecordingSectionAnchor {
                section_id: "section-1".into(),
                start_ms: 1000,
                end_ms: 9000,
            }),
            ..Default::default()
        }
    }
    fn operation() -> Write {
        Write {
            created_annotation: None,
            path: "create".into(),
            pending_save: Some(PendingNoteSave {
                selection: SelectionDraft {
                    anchor: anchor(),
                    source_key: "recording:recording1".into(),
                    source_hash: "recording".into(),
                    client_id: "section-client".into(),
                },
                note_client_id: "note-client".into(),
                text: "Keep this decision".into(),
                media_time_ms: Some(4500),
                created_at_ms: Some(123456),
                editor_generation: 1,
            }),
            editor_generation: 1,
            body: json!({"documentId":"recording1","clientId":"section-client","sourceKey":"recording:recording1","sourceHash":"recording","anchor":anchor(),"color":"blue"}),
            clear_draft: None,
            draft_for: None,
        }
    }
    fn annotation() -> Annotation {
        Annotation {
            id: "server-section".into(),
            client_id: "section-client".into(),
            source_key: "recording:recording1".into(),
            source_hash: "recording".into(),
            anchor: anchor(),
            revision: 1,
            ..Default::default()
        }
    }
    fn reply(item: Annotation) -> client::AnnotationWrite {
        client::AnnotationWrite {
            user_id: "owner".into(),
            document_id: "recording1".into(),
            annotation: Some(item),
            previous_annotation: None,
            deleted_id: None,
        }
    }
    fn cache(root: &std::path::Path) -> Cache {
        Cache {
            api: API.into(),
            user: "owner".into(),
            root: Some(root.into()),
        }
    }
    #[test]
    fn notes_drafts_trash_and_pending_writes_survive_relaunch_without_a_manifest_row() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), API, "owner").unwrap();
        let mut journal = AnnotationJournal::default();
        journal.drafts.insert(
            "section-1".into(),
            AnnotationDraft {
                text: "Unfinished thought".into(),
                anchor: anchor(),
                media_time_ms: Some(4300),
                created_at_ms: 123000,
                ..Default::default()
            },
        );
        journal.items.push(annotation());
        journal.trashed.push(TrashedAnnotationNote {
            annotation_id: "server-section".into(),
            note: AnnotationNote {
                id: "trashed-note".into(),
                revision: 2,
                media_time_ms: Some(2000),
                ..Default::default()
            },
        });
        journal.enqueue("operation-1".into(), operation());
        store
            .save_annotation_journal("recording1", &mut journal)
            .unwrap();
        drop(store);
        let reopened = Store::open_at(root.path(), API, "owner").unwrap();
        let recovered = reopened.read_annotation_journal("recording1").unwrap();
        assert_eq!(recovered.drafts["section-1"].text, "Unfinished thought");
        assert_eq!(recovered.drafts["section-1"].media_time_ms, Some(4300));
        assert_eq!(recovered.trashed[0].note.id, "trashed-note");
        assert_eq!(
            recovered.pending[0]
                .write
                .pending_save
                .as_ref()
                .unwrap()
                .created_at_ms,
            Some(123456)
        );
        assert_eq!(
            reopened.pending_annotation_documents().unwrap(),
            vec!["recording1"]
        );
        let other = Store::open_at(root.path(), API, "another-owner").unwrap();
        assert!(
            other
                .read_annotation_journal("recording1")
                .unwrap()
                .pending
                .is_empty()
        );
    }
    #[test]
    fn stale_editor_checkpoint_and_erased_account_cannot_replace_newer_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), API, "owner").unwrap();
        let mut original = AnnotationJournal::default();
        let mut stale = original.clone();
        store
            .save_annotation_journal("recording1", &mut original)
            .unwrap();
        assert!(
            store
                .save_annotation_journal("recording1", &mut stale)
                .is_err()
        );
        stale = original.clone();
        original.drafts.insert(
            "section-1".into(),
            AnnotationDraft {
                text: "Newer draft".into(),
                ..Default::default()
            },
        );
        store
            .save_annotation_journal("recording1", &mut original)
            .unwrap();
        assert!(
            store
                .save_annotation_journal("recording1", &mut stale)
                .is_err()
        );
        assert_eq!(
            store.read_annotation_journal("recording1").unwrap().drafts["section-1"].text,
            "Newer draft"
        );
        Store::open_at(root.path(), API, "owner")
            .unwrap()
            .erase()
            .unwrap();
        let _reopened = Store::open_at(root.path(), API, "owner").unwrap();
        assert!(
            store
                .save_annotation_journal("recording1", &mut original)
                .is_err()
        );
    }
    #[test]
    fn failed_create_note_chain_recovers_from_acknowledged_section_without_duplicate_create() {
        let root = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        cache
            .access(&|| true, |store| {
                let mut journal = AnnotationJournal::default();
                journal.enqueue("operation-1".into(), operation());
                store.save_annotation_journal("recording1", &mut journal)
            })
            .unwrap();
        let mut calls = Vec::new();
        let failed = flush_with(&cache, "recording1", &|| true, |path, body| {
            calls.push(path.to_string());
            if path == "create" {
                Ok(reply(annotation()))
            } else {
                assert_eq!(body["mediaTimeMs"], 4500);
                assert_eq!(body["createdAtMs"], 123456);
                Err(ApiError::Network)
            }
        });
        assert!(matches!(failed, Err(ApiError::Network)));
        assert_eq!(calls, vec!["create", "note"]);
        let recovered = cache
            .access(&|| true, |store| {
                store.read_annotation_journal("recording1")
            })
            .unwrap()
            .unwrap();
        assert_eq!(recovered.pending[0].write.path, "note");
        assert_eq!(recovered.items[0].id, "server-section");
        assert!(recovered.pending[0].last_error.is_some());
        let mut seen = 0;
        let done = flush_with(&cache, "recording1", &|| true, |path, body| {
            seen += 1;
            assert_eq!(path, "note");
            assert_eq!(body["clientId"], "note-client");
            let mut item = annotation();
            item.revision = 2;
            item.notes.push(AnnotationNote {
                id: "server-note".into(),
                client_id: "note-client".into(),
                text: "Keep this decision".into(),
                revision: 1,
                media_time_ms: Some(4500),
                created_at: 123456.0,
                ..Default::default()
            });
            Ok(reply(item))
        })
        .unwrap();
        assert_eq!(seen, 1);
        assert!(done.pending.is_empty());
        assert_eq!(done.items[0].notes[0].created_at, 123456.0);
        assert_eq!(done.items[0].notes[0].media_time_ms, Some(4500));
    }
    #[test]
    fn refreshed_sidecar_and_receipt_preserve_newer_draft_and_pending_optimistic_note() {
        let mut journal = AnnotationJournal::default();
        let mut local = annotation();
        local.id = "local:section-client".into();
        local.notes.push(AnnotationNote {
            id: "local:note-client".into(),
            client_id: "note-client".into(),
            text: "Pending thought".into(),
            ..Default::default()
        });
        journal.items.push(local);
        journal.drafts.insert(
            "section-1".into(),
            AnnotationDraft {
                text: "Still editing".into(),
                ..Default::default()
            },
        );
        journal.enqueue("operation-1".into(), operation());
        let remote = Annotations {
            annotations: vec![annotation()],
            ..Default::default()
        };
        journal.merge_remote(&remote);
        assert_eq!(journal.items[0].notes[0].text, "Pending thought");
        journal.upsert_receipt(annotation());
        assert_eq!(journal.items[0].id, "server-section");
        assert_eq!(journal.items[0].notes[0].id, "local:note-client");
        assert_eq!(journal.drafts["section-1"].text, "Still editing");
        let mut acknowledged = annotation();
        acknowledged.revision = 2;
        acknowledged.notes.push(AnnotationNote {
            id: "server-note".into(),
            client_id: "note-client".into(),
            text: "Pending thought".into(),
            ..Default::default()
        });
        journal.upsert_receipt(acknowledged);
        assert_eq!(journal.items[0].notes.len(), 1);
        assert_eq!(journal.items[0].notes[0].id, "server-note");
    }
    #[test]
    fn late_keystroke_rebases_on_receipt_without_resurrecting_acknowledged_operation() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), API, "owner").unwrap();
        let mut baseline = AnnotationJournal::default();
        let mut optimistic = annotation();
        optimistic.id = "local:section-client".into();
        baseline.items.push(optimistic);
        baseline.enqueue("operation-1".into(), operation());
        baseline.drafts.insert(
            "section-1".into(),
            AnnotationDraft {
                text: "Original draft".into(),
                ..Default::default()
            },
        );
        store
            .save_annotation_journal("recording1", &mut baseline)
            .unwrap();
        // Background receipt commits while the UI still has the old revision.
        let mut acknowledged = baseline.clone();
        acknowledged.pending.clear();
        acknowledged.upsert_receipt(annotation());
        store
            .save_annotation_journal("recording1", &mut acknowledged)
            .unwrap();
        let mut ui = baseline.clone();
        ui.drafts.get_mut("section-1").unwrap().text = "Newest keystroke".into();
        ui.enqueue("operation-2".into(), operation());
        store
            .save_annotation_journal_changes("recording1", &baseline, &mut ui)
            .unwrap();
        assert_eq!(ui.items[0].id, "server-section");
        assert_eq!(ui.drafts["section-1"].text, "Newest keystroke");
        assert_eq!(ui.pending.len(), 1);
        assert_eq!(ui.pending[0].id, "operation-2");
        let saved = store.read_annotation_journal("recording1").unwrap();
        assert_eq!(saved.drafts["section-1"].text, "Newest keystroke");
    }
    #[test]
    fn retried_move_receipt_removes_note_from_original_anchor_without_previous_annotation() {
        let mut journal = AnnotationJournal::default();
        let note = AnnotationNote {
            id: "server-note".into(),
            client_id: "note-client".into(),
            ..Default::default()
        };
        let mut source = annotation();
        source.notes.push(note.clone());
        journal.items.push(source);
        let mut target = annotation();
        target.id = "target-section".into();
        target.client_id = "target-client".into();
        target.notes.push(note);
        journal.upsert_receipt(target);
        assert!(journal.items[0].notes.is_empty());
        assert_eq!(journal.items[1].notes.len(), 1);
    }
    #[test]
    fn confirmed_document_deletion_removes_journal_and_blocks_late_writer() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), API, "owner").unwrap();
        let mut journal = AnnotationJournal::default();
        journal.enqueue("op".into(), operation());
        store
            .save_annotation_journal("recording1", &mut journal)
            .unwrap();
        store.remove_confirmed(&["recording1".into()]).unwrap();
        assert!(store.pending_annotation_documents().unwrap().is_empty());
        assert!(
            store
                .save_annotation_journal("recording1", &mut AnnotationJournal::default())
                .is_err()
        );
    }
    #[test]
    fn destination_create_then_move_resolves_client_identity_before_sending() {
        let root = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        let note = AnnotationNote {
            id: "server-note".into(),
            client_id: "note-client".into(),
            revision: 1,
            ..Default::default()
        };
        let mut source = annotation();
        source.notes.push(note.clone());
        let mut destination = annotation();
        destination.id = "local:destination".into();
        destination.client_id = "destination-client".into();
        cache.access(&||true,|store|{
            let mut journal=AnnotationJournal::default();journal.items=vec![source,destination.clone()];
            let mut create=operation();create.pending_save=None;create.body=json!({"documentId":"recording1","clientId":"destination-client"});
            journal.enqueue("create-destination".into(),create);
            let mut movement=operation();movement.pending_save=None;movement.path="note/move".into();movement.body=json!({"noteId":"server-note","expectedRevision":1,"annotationClientId":"destination-client"});
            journal.enqueue("move".into(),movement);
            store.save_annotation_journal("recording1",&mut journal)
        }).unwrap();
        let done = flush_with(&cache, "recording1", &|| true, |path, body| {
            let mut target = destination.clone();
            target.id = "server-destination".into();
            target.revision = 1;
            if path == "note/move" {
                assert!(body.get("annotationClientId").is_none());
                assert_eq!(body["annotationId"], "server-destination");
                target.notes.push(note.clone());
                target.revision = 2;
            } else {
                assert_eq!(path, "create");
            }
            Ok(reply(target))
        })
        .unwrap();
        assert!(done.pending.is_empty());
        assert!(done.items[0].notes.is_empty());
        assert_eq!(done.items[1].id, "server-destination");
        assert_eq!(done.items[1].notes[0].id, "server-note");
    }
    #[test]
    fn multiple_offline_notes_share_one_section_and_keep_each_note_identity() {
        let root = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        let first = operation();
        let mut second = operation();
        second.pending_save.as_mut().unwrap().note_client_id = "note-client-2".into();
        second.pending_save.as_mut().unwrap().text = "Second thought".into();
        cache
            .access(&|| true, |store| {
                let mut journal = AnnotationJournal::default();
                journal.enqueue("first".into(), first);
                journal.enqueue("second".into(), second);
                store.save_annotation_journal("recording1", &mut journal)
            })
            .unwrap();
        let mut server = annotation();
        let done = flush_with(&cache, "recording1", &|| true, |path, body| {
            if path == "note" {
                let client = body["clientId"].as_str().unwrap();
                if !server.notes.iter().any(|note| note.client_id == client) {
                    server.notes.push(AnnotationNote {
                        id: format!("server-{client}"),
                        client_id: client.into(),
                        text: body["text"].as_str().unwrap().into(),
                        revision: 1,
                        ..Default::default()
                    });
                    server.revision += 1;
                }
            } else {
                assert_eq!(path, "create");
            }
            Ok(reply(server.clone()))
        })
        .unwrap();
        assert!(done.pending.is_empty());
        assert_eq!(done.items.len(), 1);
        assert_eq!(done.items[0].notes.len(), 2);
        assert_eq!(done.items[0].notes[1].text, "Second thought");
    }
    #[test]
    fn earlier_receipt_keeps_later_pending_edit_or_trash_visible() {
        let mut journal = AnnotationJournal::default();
        let mut saved = annotation();
        saved.notes.push(AnnotationNote {
            id: "saved-note".into(),
            client_id: "client".into(),
            text: "Older server text".into(),
            revision: 1,
            ..Default::default()
        });
        let mut edit = operation();
        edit.path = "note".into();
        edit.pending_save = None;
        edit.body = json!({"noteId":"saved-note","expectedRevision":1,"text":"Newest local edit"});
        journal.enqueue("edit".into(), edit);
        journal.upsert_receipt(saved.clone());
        assert_eq!(journal.items[0].notes[0].text, "Newest local edit");
        journal.pending.clear();
        let mut trash = operation();
        trash.path = "note/delete".into();
        trash.pending_save = None;
        trash.body = json!({"noteId":"saved-note","expectedRevision":1});
        journal.enqueue("trash".into(), trash);
        journal.upsert_receipt(saved);
        assert!(journal.items[0].notes.is_empty());
    }
    #[test]
    fn shared_cache_bootstraps_offline_and_receipts_keep_passage_notes_and_survive_stale_read() {
        let root = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        cache
            .access(&|| true, |store| {
                store.upsert_documents(&[crate::client::Document {
                    id: "recording1".into(),
                    kind: "audio_recording".into(),
                    source_key: "source1".into(),
                    updated_at: 100,
                    ..Default::default()
                }])?;
                let passage = Annotation {
                    id: "passage1".into(),
                    client_id: "passage-client".into(),
                    revision: 1,
                    ..Default::default()
                };
                store.save_annotations(&Annotations {
                    document_id: "recording1".into(),
                    user_id: "owner".into(),
                    source_key: "source1".into(),
                    annotations: vec![passage],
                    ..Default::default()
                })?;
                let mut journal = store.read_annotation_journal("recording1")?;
                assert_eq!(journal.items[0].id, "passage1");
                journal.enqueue("write".into(), operation());
                store.save_annotation_journal("recording1", &mut journal)
            })
            .unwrap();
        flush_with(&cache, "recording1", &|| true, |path, _| {
            let mut saved = annotation();
            saved.updated_at = 500.0;
            if path == "note" {
                saved.revision = 2;
                saved.notes.push(AnnotationNote {
                    id: "server-note".into(),
                    client_id: "note-client".into(),
                    text: "Keep this decision".into(),
                    ..Default::default()
                });
            }
            Ok(reply(saved))
        })
        .unwrap();
        cache
            .access(&|| true, |store| {
                let shared = store.read_annotations("recording1")?.unwrap();
                assert_eq!(shared.source_key, "source1");
                assert_eq!(shared.annotations.len(), 2);
                assert!(shared.annotations.iter().any(|item| item.id == "passage1"));
                assert_eq!(
                    shared
                        .annotations
                        .iter()
                        .find(|item| item.id == "server-section")
                        .unwrap()
                        .notes[0]
                        .id,
                    "server-note"
                );
                let mut stale = shared.clone();
                stale.annotations.retain(|item| item.id == "passage1");
                store.save_annotations(&stale)?;
                assert_eq!(
                    store
                        .read_annotations("recording1")?
                        .unwrap()
                        .annotations
                        .len(),
                    2
                );
                let mut imported = shared.clone();
                let section = imported
                    .annotations
                    .iter_mut()
                    .find(|item| item.id == "server-section")
                    .unwrap();
                section.revision = 3;
                section.notes[0].text = "Edited on another device".into();
                store.save_annotations(&imported)?;
                let reopened = store.read_annotation_journal("recording1")?;
                assert_eq!(
                    reopened
                        .items
                        .iter()
                        .find(|item| item.id == "server-section")
                        .unwrap()
                        .notes[0]
                        .text,
                    "Edited on another device"
                );
                Ok(())
            })
            .unwrap();
    }
}
