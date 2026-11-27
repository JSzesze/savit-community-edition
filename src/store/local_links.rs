use super::*;
use crate::local_links::{Job, Published};

impl Store {
    pub(crate) fn save_local_link_preview(
        &self,
        id: &str,
        url: &str,
        preview: &crate::unfurl::Preview,
    ) -> Result<Option<Document>> {
        let _lock = self.guarded()?;
        if !self.is_local {
            return Ok(None);
        }
        let title = (!preview.title.is_empty()).then_some(preview.title.as_str());
        let placeholder = crate::local_links::saved_title(url);
        self.connection.query_row(
            &format!("UPDATE documents SET thumbnail_url=coalesce(thumbnail_url, ?1),
                      link_description=coalesce(link_description, ?2),
                      title=CASE WHEN title_edited=0 AND title=?3 THEN coalesce(?4,title) ELSE title END
                      WHERE id=?5 AND source_url=?6 AND source_key LIKE 'document:saved-link:%'
                        AND trashed_at IS NULL
                      RETURNING {DOCUMENT_COLUMNS}"),
            params![preview.image, preview.description, placeholder, title, id, url],
            row_document,
        ).optional().map_err(|error| error.to_string())
    }

    pub(crate) fn local_link_document(&self, id: &str) -> Result<Option<Document>> {
        let _lock = self.guarded()?;
        self.connection
            .query_row(
                &format!(
                    "SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1 AND trashed_at IS NULL"
                ),
                [id],
                row_document,
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn local_link_jobs(&self) -> Result<Vec<Job>> {
        let _lock = self.guarded()?;
        let mut query = self
            .connection
            .prepare(
                "SELECT id, workspace, url, created_at, remote_job, poll_after, error
             FROM local_link_jobs ORDER BY created_at, id",
            )
            .map_err(|error| error.to_string())?;
        query
            .query_map([], |row| {
                Ok(Job {
                    id: row.get(0)?,
                    workspace: row.get(1)?,
                    url: row.get(2)?,
                    created_at: row.get(3)?,
                    remote_job: row.get(4)?,
                    poll_after: row.get(5)?,
                    error: row.get(6)?,
                })
            })
            .map_err(|error| error.to_string())?
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn enqueue_local_link(&self, job: &Job) -> Result<String> {
        let _lock = self.guarded()?;
        if !self.is_local || !valid_id(&job.id) {
            return Err("The local link is invalid.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        if let Some(id) = replay_link(&transaction, &job.id, &job.workspace, &job.url, false)? {
            return Ok(id);
        }
        if !self.local_workspace_exists_unlocked(&job.workspace)? {
            return Err("Choose an available workspace for this link.".into());
        }
        let legacy = transaction
            .query_row(
                &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"),
                [&job.id],
                row_document,
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if let Some(document) = legacy {
            if !document.source_key.starts_with("local-link:")
                || document.trashed_at.is_some()
                || document.source_url.as_deref() != Some(job.url.as_str())
                || document.workspace_id.as_deref() != Some(job.workspace.as_str())
            {
                return Err("This submission was already used for a different link.".into());
            }
            record_link(
                &transaction,
                &job.id,
                &job.id,
                &job.workspace,
                &job.url,
                false,
            )?;
            transaction.commit().map_err(|error| error.to_string())?;
            return Ok(job.id.clone());
        }
        let pending: Option<String> = transaction
            .query_row(
                "SELECT id FROM local_link_jobs WHERE workspace=?1 AND url=?2",
                params![job.workspace, job.url],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if let Some(id) = pending {
            record_link(&transaction, &job.id, &id, &job.workspace, &job.url, false)?;
            transaction.commit().map_err(|error| error.to_string())?;
            return Ok(id);
        }
        let size: i64 = transaction
            .query_row("SELECT count(*) FROM local_link_jobs", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if size >= 64 {
            return Err("The link queue is full. Retry or discard failed imports.".into());
        }
        transaction.execute(
            "INSERT INTO local_link_jobs(id, workspace, url, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![job.id, job.workspace, job.url, job.created_at],
        ).map_err(|error| error.to_string())?;
        if !crate::local_links::is_youtube(&job.url) {
            upsert_document(&transaction, &job.document(true))?;
        }
        record_link(
            &transaction,
            &job.id,
            &job.id,
            &job.workspace,
            &job.url,
            false,
        )?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(job.id.clone())
    }

    pub(crate) fn claim_local_link(&self, job: &Job) -> Result<bool> {
        let _lock = self.guarded()?;
        // A crash after submission and before we get the provider's job ID
        // requires an explicit retry so we don't silently submit a paid job twice.
        self.connection.execute(
            "UPDATE local_link_jobs SET error=?1 WHERE id=?2 AND remote_job IS NULL AND error IS NULL",
            params!["The request was interrupted. Retry to request the content again.", job.id],
        ).map(|changed| changed == 1).map_err(|error| error.to_string())
    }

    pub(crate) fn update_local_link_job(&self, job: &Job) -> Result<()> {
        let _lock = self.guarded()?;
        self.connection
            .execute(
                "UPDATE local_link_jobs SET remote_job=?1, poll_after=?2, error=?3 WHERE id=?4",
                params![job.remote_job, job.poll_after, job.error, job.id],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn retry_local_link(&self, id: &str) -> Result<()> {
        let _lock = self.guarded()?;
        self.connection
            .execute(
                "UPDATE local_link_jobs SET error=NULL, poll_after=0 WHERE id=?1",
                [id],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn discard_local_link(&self, id: &str) -> Result<()> {
        let _lock = self.guarded()?;
        self.connection
            .execute(
                "DELETE FROM local_link_jobs WHERE id=?1 AND error IS NOT NULL",
                [id],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn publish_local_link(&mut self, published: &Published) -> Result<Option<Document>> {
        let _lock = self.guarded()?;
        let mut document = published.document.clone();
        let source = published.source.as_deref();
        let Some(workspace) = document.workspace_id.as_deref() else {
            return Err("The local link is invalid.".into());
        };
        let Some(url) = document.source_url.as_deref() else {
            return Err("The local link is invalid.".into());
        };
        if !self.is_local || !valid_id(&document.id) {
            return Err("The local link is invalid.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let current = transaction
            .query_row(
                &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"),
                [&document.id],
                row_document,
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if let Some(text) = source {
            let pending = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM local_link_jobs WHERE id=?1 AND workspace=?2 AND url=?3)",
                params![document.id, workspace, url], |row| row.get::<_, bool>(0),
            ).map_err(|error| error.to_string())?;
            if !pending {
                return Ok(None);
            }
            if current.as_ref().is_some_and(|doc| doc.trashed_at.is_some()) {
                transaction
                    .execute(
                        "UPDATE local_link_jobs SET error=?2 WHERE id=?1",
                        params![
                            document.id,
                            "Restore this link from Trash to retry extraction."
                        ],
                    )
                    .map_err(|error| error.to_string())?;
                transaction.commit().map_err(|error| error.to_string())?;
                return Ok(None);
            }
            transaction
                .execute("DELETE FROM local_link_jobs WHERE id=?1", [&document.id])
                .map_err(|error| error.to_string())?;
            let deleted = transaction
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1)",
                    [&document.id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(|error| error.to_string())?;
            if deleted {
                transaction.commit().map_err(|error| error.to_string())?;
                return Ok(None);
            }
            document.source_key = format!("local-link:{}:revision:{}", document.id, hash(text));
            if let Some(current) = current {
                if !current.is_saved_link() || current.source_url != document.source_url {
                    return Err("This link already has a different saved source.".into());
                }
                let title_edited = transaction
                    .query_row(
                        "SELECT title_edited FROM documents WHERE id=?1",
                        [&document.id],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(|error| error.to_string())?;
                if title_edited {
                    document.title = current.title;
                }
                document.workspace_id = current.workspace_id;
                document.tags = current.tags;
                document.link_description = current.link_description;
                document.thumbnail_url = document.thumbnail_url.or(current.thumbnail_url);
                document.updated_at = document
                    .updated_at
                    .max(current.updated_at.saturating_add(1));
                // Library notes belong to the item. Passage annotations retain
                // their original source receipt and must never be relabelled.
                transaction
                    .execute(
                        "UPDATE sidecar_sync SET source_key=?1 WHERE id=?2 AND source_key=?3",
                        params![document.source_key, document.id, current.source_key],
                    )
                    .map_err(|error| error.to_string())?;
            }
        } else if replay_link(&transaction, &document.id, workspace, url, true)?.is_some() {
            return Ok(current);
        } else {
            if !self.local_workspace_exists_unlocked(workspace)? {
                return Err("Choose an available workspace for this link.".into());
            }
            let deleted = transaction
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1)",
                    [&document.id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(|error| error.to_string())?;
            if deleted {
                return Err("This saved link was removed.".into());
            }
            if let Some(current) = current {
                if !current.is_saved_link()
                    || current.source_url != document.source_url
                    || current.workspace_id != document.workspace_id
                    || current.trashed_at.is_some()
                {
                    return Err("This submission was already used for a different link.".into());
                }
                record_link(
                    &transaction,
                    &document.id,
                    &document.id,
                    workspace,
                    url,
                    true,
                )?;
                transaction.commit().map_err(|error| error.to_string())?;
                return Ok(Some(current));
            }
            record_link(
                &transaction,
                &document.id,
                &document.id,
                workspace,
                url,
                true,
            )?;
        }
        upsert_document(&transaction, &document)?;
        if let Some(text) = source {
            let path = self.source_path(&document.id, &document.source_key)?;
            private_directory(path.parent().ok_or("Invalid source directory.")?)?;
            write_durable_file(&path, text.as_bytes(), 0o600)?;
            sync_directory(&self.directory.join("documents"))?;
            index_source(
                &transaction,
                &document.id,
                &document.source_key,
                &document.title,
                text,
                &hash(text),
            )?;
        }
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(Some(document))
    }
}

fn record_link(
    connection: &rusqlite::Connection,
    request: &str,
    document: &str,
    workspace: &str,
    url: &str,
    link_only: bool,
) -> Result<()> {
    connection.execute(
        "INSERT INTO local_link_receipts(request_id,document_id,workspace,url,link_only) VALUES(?1,?2,?3,?4,?5)",
        params![request, document, workspace, url, link_only],
    ).map(|_| ()).map_err(|error| error.to_string())
}

fn replay_link(
    connection: &rusqlite::Connection,
    request: &str,
    workspace: &str,
    url: &str,
    link_only: bool,
) -> Result<Option<String>> {
    let receipt: Option<(String, String, String, bool)> = connection.query_row(
        "SELECT document_id,workspace,url,link_only FROM local_link_receipts WHERE request_id=?1",
        [request], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional().map_err(|error| error.to_string())?;
    let Some((document, submitted_workspace, submitted_url, saved)) = receipt else {
        return Ok(None);
    };
    if workspace != submitted_workspace || url != submitted_url || link_only != saved {
        return Err(
            "This submission was already used for a different link, workspace, or action.".into(),
        );
    }
    let present = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND trashed_at IS NULL)
             OR (EXISTS(SELECT 1 FROM local_link_jobs WHERE id=?1)
                 AND NOT EXISTS(SELECT 1 FROM documents WHERE id=?1)
                 AND NOT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1))",
            [&document],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|error| error.to_string())?;
    if !present {
        return Err(
            "This saved link was removed. Restore it from Trash or start a new submission.".into(),
        );
    }
    Ok(Some(document))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        request_id: String,
        url: String,
        workspace: String,
        edited_title: String,
        tags: Vec<String>,
        notes: String,
        extracted_title: String,
        body: String,
        quote: String,
    }

    #[test]
    fn article_replay_preserves_item_edits_and_publishes_one_source_revision() {
        let fixture: Fixture = serde_json::from_str(include_str!(
            "../../fixtures/imports/article-identity-v1.json"
        ))
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_local(Some(root.path())).unwrap();
        store
            .write_local_organization(&crate::organization::Operation::WorkspaceCreate {
                name: "Fieldwork".into(),
                request_id: fixture.workspace.clone(),
            })
            .unwrap();
        let job = Job {
            id: fixture.request_id,
            workspace: LOCAL_WORKSPACE_ID.into(),
            url: fixture.url,
            created_at: 1,
            remote_job: None,
            poll_after: 0,
            error: None,
        };
        let id = store.enqueue_local_link(&job).unwrap();
        let old = store.local_link_document(&id).unwrap().unwrap();
        assert!(old.is_saved_link());
        let mut alias = job.clone();
        alias.id = "second-pending-submission".into();
        assert_eq!(store.enqueue_local_link(&alias).unwrap(), id);
        assert_eq!(store.enqueue_local_link(&job).unwrap(), id);
        assert!(store.claim_local_link(&job).unwrap());
        let edited = store
            .update_local_title(&id, old.updated_at, &fixture.edited_title)
            .unwrap();
        let tagged = store
            .update_local_tags(&id, edited.updated_at, fixture.tags.clone())
            .unwrap();
        let moved = store
            .move_local_document(&id, tagged.updated_at, &fixture.workspace)
            .unwrap();
        store.connection.execute(
            "INSERT INTO sidecar_sync(id,source_key,revision,notes_text) VALUES(?1,?2,'local',?3)",
            params![id, old.source_key, fixture.notes],
        ).unwrap();
        drop(store);

        let mut store = Store::open_local(Some(root.path())).unwrap();
        assert_eq!(store.enqueue_local_link(&job).unwrap(), id);
        store.retry_local_link(&id).unwrap();
        assert!(store.claim_local_link(&job).unwrap());
        let mut document = job.document(false);
        document.title = fixture.extracted_title;
        let result = Published {
            document,
            source: Some(fixture.body.clone()),
        };
        let published = store.publish_local_link(&result).unwrap().unwrap();
        assert_eq!(published.id, id);
        assert_eq!(published.title, fixture.edited_title);
        assert_eq!(published.tags, fixture.tags);
        assert_eq!(published.workspace_id, moved.workspace_id);
        assert_eq!(
            store.read_document_notes(&id).unwrap().unwrap().text,
            fixture.notes
        );
        assert_ne!(published.source_key, old.source_key);
        assert_eq!(store.palette_preview(&id, &old.source_key).unwrap(), None);
        assert!(store.read_local_annotations(&id, &old.source_key).is_err());
        let current = store
            .read_local_annotations(&id, &published.source_key)
            .unwrap();
        assert_eq!(current.source_hash, hash(&fixture.body));
        assert!(current.source_ready);
        let search = store
            .palette_search(
                &crate::quick_search::Query::parse(&fixture.quote).unwrap(),
                Some(&fixture.workspace),
            )
            .unwrap();
        assert_eq!(search.hits.len(), 1);
        assert_eq!(search.hits[0].document.source_key, published.source_key);

        assert_eq!(store.enqueue_local_link(&job).unwrap(), id);
        assert_eq!(store.enqueue_local_link(&alias).unwrap(), id);
        assert!(store.local_link_jobs().unwrap().is_empty());
        assert!(store.publish_local_link(&result).unwrap().is_none());
        let saved_only = Published {
            document: job.document(true),
            source: None,
        };
        assert!(store.publish_local_link(&saved_only).is_err());
        assert_eq!(store.load_documents().unwrap().len(), 1);
        assert_eq!(
            store.read_source_at(&id, &published.source_key).unwrap(),
            Some(fixture.body)
        );
    }
}
