use super::{OptionalExtension, Result, Store, hash, params, read_private};
use crate::client::{AnnotationAnchor, Annotations};

pub(crate) struct HighlightRequests<'a>(&'a rusqlite::Connection);

impl HighlightRequests<'_> {
    pub(crate) fn register(
        &self,
        snapshot: &Annotations,
        source: &str,
        body: &serde_json::Value,
    ) -> Result<()> {
        let stale = || "This passage changed. Select it again to keep your note.".to_owned();
        let conflict = || "This request was already used for a different highlight.".to_owned();
        let client_id = body["clientId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(conflict)?;
        let anchor: AnnotationAnchor =
            serde_json::from_value(body["anchor"].clone()).map_err(|_| stale())?;
        if body["sourceKey"].as_str() != Some(snapshot.source_key.as_str())
            || body["sourceHash"].as_str() != Some(snapshot.source_hash.as_str())
            || anchor.recording_section.is_some()
            || anchor.exact.trim().is_empty()
            || source.get(anchor.start..anchor.end) != Some(anchor.exact.as_str())
        {
            return Err(stale());
        }
        let mut canonical = body.clone();
        canonical.sort_all_objects();
        let fingerprint =
            hash(serde_json::to_string(&canonical).map_err(|error| error.to_string())?);
        let existing = snapshot
            .annotations
            .iter()
            .find(|item| item.client_id == client_id);
        let receipt: Option<(String, String)> = self
            .0
            .query_row(
                "SELECT document_id,fingerprint FROM local_highlight_requests WHERE client_id=?1",
                [client_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if let Some((document, previous)) = receipt {
            if document != snapshot.document_id || previous != fingerprint {
                return Err(conflict());
            }
            return existing
                .map(|_| ())
                .ok_or_else(|| "This highlight was removed.".into());
        }
        // Legacy snapshots did not store request fingerprints. Adopt exact
        // matches to their saved values without creating a second highlight.
        if existing.is_some_and(|item| {
            item.source_key != snapshot.source_key
                || item.source_hash != snapshot.source_hash
                || item.anchor != anchor
                || body["color"].as_str() != Some(item.color.as_str())
        }) {
            return Err(conflict());
        }
        self.0.execute(
            "INSERT INTO local_highlight_requests(client_id,document_id,fingerprint) VALUES(?1,?2,?3)",
            params![client_id,snapshot.document_id,fingerprint],
        ).map(|_| ()).map_err(|error| error.to_string())
    }
}

impl Store {
    pub(crate) fn read_local_annotations(&self, id: &str, key: &str) -> Result<Annotations> {
        let _guard = self.guarded()?;
        self.local_annotations_guarded(id, key)
    }

    pub(crate) fn edit_local_annotations<T>(
        &mut self,
        id: &str,
        key: &str,
        read_passage_source: bool,
        edit: impl FnOnce(&mut Annotations, Option<&str>, HighlightRequests<'_>) -> Result<T>,
    ) -> Result<T> {
        // Hold one library lock across the read, edit, and write, including
        // both highlight and note steps when keeping a new passage note.
        let _guard = self.guarded()?;
        let mut annotations = self.local_annotations_guarded(id, key)?;
        if !annotations.source_ready {
            return Err("The saved source is unavailable.".into());
        }
        let source = if read_passage_source {
            let path = self.source_path(id, key)?;
            let source = read_private(&path).map_err(|_| "The saved source is unavailable.")?;
            if hash(&source) != annotations.source_hash {
                return Err("The saved source changed. Reopen the passage and try again.".into());
            }
            Some(source)
        } else {
            None
        };
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let result = edit(
            &mut annotations,
            source.as_deref(),
            HighlightRequests(&transaction),
        )?;
        if !self.write_annotations_guarded(&annotations)? {
            return Err("This document changed. Reopen it and try again.".into());
        }
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(result)
    }

    fn local_annotations_guarded(&self, id: &str, key: &str) -> Result<Annotations> {
        if !self.is_local {
            return Err("On-device notes require a local library.".into());
        }
        let row: Option<(Option<String>, Option<String>)> = self
            .connection
            .query_row(
                "SELECT d.source_hash,a.metadata FROM documents d
                 LEFT JOIN annotation_cache a ON a.id=d.id AND a.source_key=d.source_key
                 WHERE d.id=?1 AND d.source_key=?2 AND d.trashed_at IS NULL",
                params![id, key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((source_hash, metadata)) = row else {
            return Err("This document changed. Reopen it and try again.".into());
        };
        let mut annotations: Annotations = metadata
            .map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(|_| "Couldn't read the saved passage notes.")?
            .unwrap_or_default();
        annotations.document_id = id.into();
        annotations.source_key = key.into();
        annotations.source_ready = source_hash.is_some();
        annotations.source_hash = source_hash.unwrap_or_default();
        Ok(annotations)
    }
}
