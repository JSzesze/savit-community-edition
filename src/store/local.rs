//! On-device import and metadata mutations shared by desktop library views.
use super::*;

impl Store {
    pub(super) fn repair_local_source(
        &self, id: &str, key: &str, title: &str, path: &Path,
    ) -> Result<Option<String>> {
        let Some(digest) = key.strip_prefix("local:") else { return Ok(None); };
        let Some(content) = self.read_verified_local_text(id, digest)? else { return Ok(None); };
        let directory = path.parent().ok_or("Invalid source directory.")?;
        private_directory(directory)?;
        write_durable_file(path, content.as_bytes(), 0o600)?;
        sync_directory(&self.directory.join("documents"))?;
        let transaction = self.connection.unchecked_transaction().map_err(|error| error.to_string())?;
        index_source(&transaction, id, key, title, &content, digest)?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(Some(content))
    }

    pub(crate) fn commit_local_import(
        &mut self,
        document: &Document,
        content: &str,
        pending: &file_imports::Pending,
        bytes: &[u8],
        preview: Option<&[u8]>,
    ) -> Result<Document> {
        let _guard = self.guarded()?;
        let source_kind = crate::file_imports::local_source_kind(&pending.mime_type);
        if !self.is_local
            || !valid_id(&document.id)
            || document.id != pending.id
            || document.workspace_id.as_deref() != Some(pending.workspace.as_str())
            || !self.local_workspace_exists_unlocked(&pending.workspace)?
            || document.source_key != format!("local:{}", pending.sha256)
            || document.sidecar_revision.is_empty()
            || document.trashed_at.is_some()
            || source_kind.is_none()
            || (matches!(source_kind, Some("image" | "pdf" | "word" | "slides"))
                && document.source_kind.as_deref() != source_kind)
            || bytes.is_empty()
            || bytes.len() > file_imports::MAX_BYTES
            || bytes.len() as u64 != pending.file_size
            || preview.is_some_and(|preview| source_kind != Some("slides")
                || preview.is_empty() || preview.len() > file_imports::MAX_BYTES)
            || (matches!(source_kind, Some("text" | "markdown")) && content.as_bytes() != bytes)
            || (matches!(source_kind, Some("pdf" | "word" | "slides"))
                && pending.extracted_text.as_deref() != Some(content))
            || pending.pdf_reading.as_ref().is_some_and(|pdf|
                source_kind != Some("pdf") || !pdf.supported()
                    || pdf.page_starts.last().is_some_and(|entry| entry.start >= content.encode_utf16().count()))
            || content.len() > file_imports::MAX_BYTES
            || content.contains('\0')
            || hash(bytes) != pending.sha256
        {
            return Err("The local import is invalid or changed while importing.".into());
        }
        let original = crate::client::OriginalFile {
            document_id: document.id.clone(),
            id: pending.id.clone(),
            version: pending.sha256.clone(),
            file_name: pending.file_name.clone(),
            mime_type: pending.mime_type.clone(),
            size: Some(pending.file_size),
            sha256: Some(pending.sha256.clone()),
        };
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let existing = transaction
            .query_row(
                &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"),
                [&document.id],
                row_document,
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if let Some(existing) = existing {
            let matches: bool = transaction
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM original_files WHERE id=?1 AND metadata=?2)",
                    params![
                        document.id,
                        serde_json::to_string(&original).map_err(|error| error.to_string())?
                    ],
                    |row| row.get(0),
                )
                .map_err(|error| error.to_string())?;
            if existing.source_key == document.source_key && matches {
                // The original receipt can outlive an acknowledged commit.
                // Preserve edits that were saved before its cleanup retried.
                return Ok(existing);
            }
            return Err("This file import ID is already in use.".into());
        }
        let removed: bool = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1)",
                [&document.id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if removed {
            return Err("This file was already removed from the library.".into());
        }

        // Publish the files first, while the import receipt still owns retry.
        // SQLite exposes the document, original receipt, and index together.
        let path = self.source_path(&document.id, &document.source_key)?;
        let directory = path.parent().ok_or("Invalid source directory.")?;
        private_directory(directory)?;
        write_durable_file(&path, content.as_bytes(), 0o600)?;
        sync_directory(&self.directory.join("documents"))?;
        let modified = self.write_local_original(&original, bytes)?;
        if let Some(preview) = preview {
            self.write_slides_preview(&original, preview)?;
        }

        upsert_document(&transaction, document)?;
        index_source(
            &transaction,
            &document.id,
            &document.source_key,
            &document.title,
            content,
            &hash(content),
        )?;
        let pdf_reading = pending.pdf_reading.as_ref().map(serde_json::to_string)
            .transpose().map_err(|error| error.to_string())?;
        transaction.execute(
            "INSERT INTO sidecar_sync(id,source_key,revision,notes_text,has_original,pdf_reading) VALUES(?1,?2,?3,'',1,?4)",
            params![document.id,document.source_key,document.sidecar_revision,pdf_reading],
        ).map_err(|error| error.to_string())?;
        originals::save_metadata(&transaction, &document.id, Some(&original))?;
        transaction.execute(
            "UPDATE original_files SET pinned=1,cached_hash=?1,bytes=?2,modified_at=?3 WHERE id=?4",
            params![pending.sha256,pending.file_size as i64,modified,document.id],
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(document.clone())
    }

    pub(crate) fn update_local_title(
        &mut self,
        id: &str,
        expected_updated_at: i64,
        title: &str,
    ) -> Result<Document> {
        let _guard = self.guarded()?;
        let title = title.trim();
        if !self.is_local || !valid_id(id) || title.is_empty() || title.chars().count() > 500 {
            return Err("Enter a title between 1 and 500 characters.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let mut document = editable_local_document(&transaction, id, expected_updated_at)?;
        if document.title == title {
            transaction.execute("UPDATE documents SET title_edited=1 WHERE id=?1", [id])
                .map_err(|error| error.to_string())?;
            transaction.commit().map_err(|error| error.to_string())?;
            return Ok(document);
        }
        document.updated_at = next_document_version(document.updated_at)?;
        document.title = title.into();
        transaction
            .execute(
                "UPDATE documents SET title=?1,updated_at=?2,title_edited=1 WHERE id=?3",
                params![title, document.updated_at, id],
            )
            .map_err(|error| error.to_string())?;
        transaction
            .execute(
                "UPDATE source_search SET title=?1 WHERE id=?2",
                params![title, id],
            )
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(document)
    }

    pub(crate) fn move_local_document(
        &mut self,
        id: &str,
        expected_updated_at: i64,
        workspace: &str,
    ) -> Result<Document> {
        let _guard = self.guarded()?;
        if !self.is_local || !valid_id(id) || !self.local_workspace_exists_unlocked(workspace)? {
            return Err("Choose an available workspace in this library.".into());
        }
        let transaction = self.connection.unchecked_transaction().map_err(|error| error.to_string())?;
        let mut document = editable_local_document(&transaction, id, expected_updated_at)?;
        if document.workspace_id.as_deref() == Some(workspace) {
            return Ok(document);
        }
        document.updated_at = next_document_version(document.updated_at)?;
        document.workspace_id = Some(workspace.into());
        transaction.execute(
            "UPDATE documents SET workspace_id=?1, updated_at=?2 WHERE id=?3",
            params![workspace, document.updated_at, id],
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(document)
    }

    pub(crate) fn update_local_tags(
        &mut self,
        id: &str,
        expected_updated_at: i64,
        tags: Vec<String>,
    ) -> Result<Document> {
        let _guard = self.guarded()?;
        if !self.is_local || !valid_id(id) {
            return Err("This document is unavailable.".into());
        }
        let mut seen = std::collections::HashSet::new();
        let tags: Vec<_> = tags.iter()
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|name| !name.is_empty() && seen.insert(name.to_lowercase()))
            .collect();
        if tags.len() > 50 || tags.iter().any(|name| name.chars().count() > 80 || name.contains('\0')) {
            return Err("Use up to 50 tags of 80 characters or fewer.".into());
        }
        let transaction = self.connection.unchecked_transaction().map_err(|error| error.to_string())?;
        let mut document = editable_local_document(&transaction, id, expected_updated_at)?;
        if document.tags == tags {
            return Ok(document);
        }
        document.updated_at = next_document_version(document.updated_at)?;
        document.tags = tags;
        let json = serde_json::to_string(&document.tags).map_err(|error| error.to_string())?;
        transaction.execute(
            "UPDATE documents SET tags=?1, updated_at=?2 WHERE id=?3",
            params![json, document.updated_at, id],
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(document)
    }

    pub(crate) fn update_local_trash(
        &mut self,
        id: &str,
        expected_updated_at: i64,
        trashed: bool,
    ) -> Result<Document> {
        let _guard = self.guarded()?;
        if !self.is_local || !valid_id(id) {
            return Err("This document is unavailable.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let mut document = transaction
            .query_row(
                &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"),
                [id],
                row_document,
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or("This document is unavailable.")?;
        if document.updated_at != expected_updated_at {
            return Err("The document changed. Reopen the library and try again.".into());
        }
        if document.trashed_at.is_some() == trashed {
            return Ok(document);
        }
        document.updated_at = next_document_version(document.updated_at)?;
        document.trashed_at = trashed.then_some(document.updated_at);
        transaction
            .execute(
                "UPDATE documents SET trashed_at=?1,updated_at=?2 WHERE id=?3",
                params![document.trashed_at, document.updated_at, id],
            )
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(document)
    }
}

fn editable_local_document(
    transaction: &rusqlite::Transaction<'_>, id: &str, expected_updated_at: i64,
) -> Result<Document> {
    let document = transaction
        .query_row(
            &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1 AND trashed_at IS NULL"),
            [id],
            row_document,
        ).optional().map_err(|error| error.to_string())?
        .ok_or("This document is unavailable.")?;
    if document.updated_at != expected_updated_at {
        return Err("The document changed. Reopen its details and try again.".into());
    }
    Ok(document)
}

pub(super) fn next_document_version(updated_at: i64) -> Result<i64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis() as i64;
    Ok(now.max(updated_at.checked_add(1).ok_or("Invalid document version.")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::Cache;

    const TEXT: &str = "# Savit\n\nCardinal hummingbird.";

    fn saved_import() -> (Document, file_imports::Pending) {
        let digest = hash(TEXT);
        let pending = file_imports::Pending {
            id: "local-import-receipt".into(),
            workspace: LOCAL_WORKSPACE_ID.into(),
            file_name: "savit.md".into(),
            mime_type: "text/markdown".into(),
            file_size: TEXT.len() as u64,
            sha256: digest.clone(),
            analyze_image_locally: false,
            image_analysis: None,
            extracted_text: None,
            pdf_reading: None,
            uploaded: false,
            error: None,
        };
        let document = Document {
            id: pending.id.clone(),
            title: "Savit".into(),
            kind: "text_document".into(),
            source_key: format!("local:{digest}"),
            sidecar_revision: "local".into(),
            workspace_id: Some(pending.workspace.clone()),
            ..Default::default()
        };
        (document, pending)
    }

    #[test]
    fn damaged_local_reader_copy_recovers_from_the_verified_original() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().into());
        let (document, pending) = saved_import();
        cache.access(&|| true, |store| {
            store.commit_local_import(&document, TEXT, &pending, TEXT.as_bytes(), None)?;
            let path = store.source_path(&document.id, &document.source_key)?;
            fs::write(&path, "corrupt").map_err(|error| error.to_string())?;
            assert_eq!(store.read_source(&document.id)?.as_deref(), Some(TEXT));

            let original = store.load_originals()?[0].local_path.clone().unwrap();
            let moved = original.with_extension("moved");
            fs::rename(&original, &moved).unwrap();
            fs::write(&original, "x".repeat(TEXT.len())).unwrap();
            fs::remove_file(&path).unwrap();
            assert_eq!(store.read_source(&document.id)?, None);
            assert!(store.search_source("Cardinal", Some(LOCAL_WORKSPACE_ID), false, 10)?.is_empty());

            fs::rename(&moved, &original).unwrap();
            assert_eq!(store.read_source(&document.id)?.as_deref(), Some(TEXT));
            assert_eq!(store.search_source("Cardinal", Some(LOCAL_WORKSPACE_ID), false, 10)?, [document.id]);
            assert_eq!(fs::read_to_string(&original).unwrap(), TEXT);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn local_import_commit_survives_restart_and_preserves_later_edits_on_retry() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().into());
        let (document, pending) = saved_import();
        cache
            .access(&|| true, |store| {
                store.stage_import(&pending, TEXT.as_bytes())?;
                store.commit_local_import(&document, TEXT, &pending, TEXT.as_bytes(), None)?;
                let renamed =
                    store.update_local_title(&document.id, document.updated_at, "Field notes")?;
                assert!(
                    store
                        .update_local_title(&document.id, document.updated_at, "Stale title")
                        .is_err()
                );
                assert!(renamed.updated_at > document.updated_at);
                Ok(())
            })
            .unwrap();

        let cloud = Store::open_at(directory.path(), "https://test.convex.site", "local").unwrap();
        assert!(cloud.load_documents().unwrap().is_empty());
        cloud.erase().unwrap();
        assert!(cache.erase().is_err());
        cache
            .access(&|| true, |store| {
                let workspace = store.load_workspaces()?;
                assert_eq!(workspace[0].id, LOCAL_WORKSPACE_ID);
                assert_eq!(workspace[0].name, "On This Mac");
                assert_eq!(store.pending_imports()?[0].id, pending.id);
                let replay =
                    store.commit_local_import(&document, TEXT, &pending, TEXT.as_bytes(), None)?;
                assert_eq!(replay.title, "Field notes");
                store.finish_import(&pending.id)?;
                assert_eq!(store.load_documents()?.len(), 1);
                assert_eq!(store.read_source(&document.id)?.as_deref(), Some(TEXT));
                for query in ["Cardinal hummingbird", "Field notes"] {
                    assert_eq!(
                        store.search_source(query, Some(LOCAL_WORKSPACE_ID), false, 16)?,
                        [document.id.clone()],
                    );
                }
                let originals = store.load_originals()?;
                assert!(originals[0].pinned);
                let path = originals[0].local_path.as_ref().unwrap();
                assert_eq!(fs::read(path).unwrap(), TEXT.as_bytes());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn partial_local_import_can_retry_without_exposing_an_incomplete_document() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open_local(Some(directory.path())).unwrap();
        let (document, receipt) = saved_import();
        store.stage_import(&receipt, TEXT.as_bytes()).unwrap();

        store
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER interrupt_import BEFORE INSERT ON original_files
                 BEGIN SELECT RAISE(ABORT, 'interrupted import'); END;",
            )
            .unwrap();
        assert!(
            store
                .commit_local_import(&document, TEXT, &receipt, TEXT.as_bytes(), None)
                .is_err()
        );
        assert!(store.load_documents().unwrap().is_empty());
        assert!(
            store
                .search_source("hummingbird", None, false, 16)
                .unwrap()
                .is_empty()
        );
        assert_eq!(store.import_bytes(&receipt).unwrap(), TEXT.as_bytes());

        store
            .connection
            .execute_batch("DROP TRIGGER interrupt_import")
            .unwrap();
        store
            .commit_local_import(&document, TEXT, &receipt, TEXT.as_bytes(), None)
            .unwrap();
        store.finish_import(&receipt.id).unwrap();
        assert_eq!(store.load_originals().unwrap().len(), 1);
        assert_eq!(
            store.read_source(&document.id).unwrap().as_deref(),
            Some(TEXT)
        );
    }
}
