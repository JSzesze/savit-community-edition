//! Ranked retrieval over the existing, versioned local source index.
use super::*;
use crate::quick_search::{Hit, LIMIT, Query, Results};
use std::collections::HashMap;

impl Store {
    pub(crate) fn palette_search(&self, query: &Query, workspace: Option<&str>) -> Result<Results> {
        let _guard = self.guarded()?;
        let mut metadata = self.connection.prepare(&format!("SELECT {DOCUMENT_COLUMNS}, source_hash IS NOT NULL AS cached FROM documents WHERE trashed_at IS NULL AND (?1 IS NULL OR workspace_id=?1)")).map_err(|e| e.to_string())?;
        let documents = metadata
            .query_map(params![workspace], |r| {
                Ok((row_document(r)?, r.get::<_, bool>("cached")?))
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        let mut results = Results {
            total: documents.len(),
            cached: documents.iter().filter(|(_, saved)| *saved).count(),
            hits: Vec::new(),
        };
        let mut candidates: HashMap<String, (Hit, f64)> = documents
            .iter()
            .filter(|(doc, _)| query.matches(&doc.title))
            .map(|(doc, cached)| {
                (
                    doc.id.clone(),
                    (
                        Hit {
                            document: doc.clone(),
                            snippet: String::new(),
                            passage: None,
                            cached: *cached,
                        },
                        0.0,
                    ),
                )
            })
            .collect();
        if !query.terms.is_empty() {
            let mut statement = self.connection.prepare("SELECT source_search.id, snippet(source_search, 2, '', '', '…', 36), bm25(source_search, 0.0, 6.0, 1.0) FROM source_search JOIN documents d ON d.id=source_search.id WHERE source_search MATCH ?1 AND d.trashed_at IS NULL AND d.source_hash IS NOT NULL AND (?2 IS NULL OR d.workspace_id=?2) ORDER BY bm25(source_search, 0.0, 6.0, 1.0), d.updated_at DESC, d.id LIMIT ?3").map_err(|e| e.to_string())?;
            let rows = statement
                .query_map(params![query.fts(), workspace, LIMIT as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, f64>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let by_id: HashMap<_, _> = documents
                .iter()
                .map(|(doc, _)| (doc.id.as_str(), doc))
                .collect();
            for row in rows {
                let (id, snippet, score) = row.map_err(|e| e.to_string())?;
                if let Some(doc) = by_id.get(id.as_str()) {
                    candidates.insert(
                        id,
                        (
                            Hit {
                                document: (*doc).clone(),
                                snippet: snippet.replace(['\n', '\r'], " "),
                                passage: None,
                                cached: true,
                            },
                            score,
                        ),
                    );
                }
            }
        }
        let mut ranked: Vec<_> = candidates.into_values().collect();
        ranked.sort_by(|(a, score_a), (b, score_b)| {
            query
                .title_rank(&a.document.title)
                .cmp(&query.title_rank(&b.document.title))
                .then(score_a.total_cmp(score_b))
                .then(b.document.updated_at.cmp(&a.document.updated_at))
                .then(a.document.id.cmp(&b.document.id))
        });
        results.hits = ranked.into_iter().take(LIMIT).map(|(hit, _)| hit).collect();
        Ok(results)
    }

    pub(crate) fn palette_preview(&self, id: &str, source_key: &str) -> Result<Option<String>> {
        let _guard = self.guarded()?;
        let available = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND source_key=?2 AND trashed_at IS NULL)",
            params![id, source_key], |row| row.get::<_, bool>(0),
        ).map_err(|error| error.to_string())?;
        if !available {
            return Ok(None);
        }
        self.read_source_guarded(id, Some(source_key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc(id: &str, title: &str, workspace: &str) -> Document {
        Document {
            id: id.into(),
            title: title.into(),
            source_key: "v1".into(),
            workspace_id: Some(workspace.into()),
            ..Default::default()
        }
    }
    fn ids(results: &Results) -> Vec<&str> {
        results
            .hits
            .iter()
            .map(|h| h.document.id.as_str())
            .collect()
    }

    #[test]
    fn search_palette_ranks_titles_and_finds_unordered_prefixes_and_quoted_passages() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), "https://test.convex.site", "search").unwrap();
        store
            .upsert_documents(&[
                doc("title", "Budget review", "a"),
                doc("body", "Quarterly packet", "a"),
                doc("phrase", "Minutes", "a"),
            ])
            .unwrap();
        store
            .save_source(
                "body",
                "v1",
                "The budget needs a careful annual review before approval.",
            )
            .unwrap();
        store
            .save_source(
                "phrase",
                "v1",
                "We completed the budget review and approved the report.",
            )
            .unwrap();
        let results = store
            .palette_search(&Query::parse("budget rev").unwrap(), Some("a"))
            .unwrap();
        assert_eq!(
            results.hits[0].document.id, "title",
            "uncached title matches remain searchable and rank first"
        );
        assert_eq!(results.hits.len(), 3);
        assert!(
            results
                .hits
                .iter()
                .any(|h| h.document.id == "body" && h.snippet.contains("annual review"))
        );
        assert_eq!((results.cached, results.total), (2, 3));
        let results = store
            .palette_search(&Query::parse("\"budget review\"").unwrap(), None)
            .unwrap();
        assert!(ids(&results).contains(&"title"));
        assert!(ids(&results).contains(&"phrase"));
        assert!(!ids(&results).contains(&"body"));
        let literal = store
            .palette_search(&Query::parse("budget OR review").unwrap(), None)
            .unwrap();
        assert!(
            literal.hits.is_empty(),
            "FTS operators are literal terms, never executable query syntax"
        );
    }

    #[test]
    fn search_palette_scopes_before_limit_excludes_trash_and_invalidates_changed_sources() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(root.path(), "https://test.convex.site", "search").unwrap();
        let mut docs: Vec<_> = (0..60)
            .map(|i| doc(&format!("other-{i}"), "Other", "b"))
            .collect();
        docs.push(doc("wanted", "Wanted", "a"));
        let mut trash = doc("trash", "Trash", "a");
        trash.trashed_at = Some(1);
        docs.push(trash);
        store.upsert_documents(&docs).unwrap();
        for doc in &docs {
            store
                .save_source(&doc.id, "v1", "A distinctive nebula passage")
                .unwrap();
        }
        let results = store
            .palette_search(&Query::parse("nebula").unwrap(), Some("a"))
            .unwrap();
        assert_eq!(ids(&results), vec!["wanted"]);
        assert!(
            store
                .palette_preview("wanted", "wrong-version")
                .unwrap()
                .is_none()
        );
        assert!(store.palette_preview("trash", "v1").unwrap().is_none());
        let mut changed = doc("wanted", "Wanted", "a");
        changed.source_key = "v2".into();
        changed.updated_at = 2;
        store.upsert_documents(&[changed]).unwrap();
        assert!(
            store
                .palette_search(&Query::parse("nebula").unwrap(), Some("a"))
                .unwrap()
                .hits
                .is_empty()
        );
        assert!(store.palette_preview("wanted", "v1").unwrap().is_none());
        assert_eq!(
            store
                .palette_search(&Query::default(), None)
                .unwrap()
                .hits
                .len(),
            LIMIT
        );
    }
}
