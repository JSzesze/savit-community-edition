use super::*;
use crate::{
    quick_search::{Hit, Query},
    semantic_search::{
        DIMENSIONS, MODEL_REVISION, Passage, PassageAnchor, Vector, section_heading,
    },
};
use rune_kit::search::Fold;
use std::{collections::HashMap, ops::Range};

pub(crate) struct Receipt {
    pub id: String,
    pub title: String,
    pub source_key: String,
    hash: String,
    pub timed: bool,
}

pub(super) fn create(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE semantic_documents (
            id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
            source_key TEXT NOT NULL, source_hash TEXT NOT NULL, title TEXT NOT NULL, model TEXT NOT NULL
         );
         CREATE TABLE semantic_passages (
            id TEXT NOT NULL REFERENCES semantic_documents(id) ON DELETE CASCADE,
            start INTEGER NOT NULL, end INTEGER NOT NULL, timestamp INTEGER,
            text TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY (id, start)
         )",
    ).map_err(|e| e.to_string())
}

impl Store {
    pub(crate) fn semantic_pending(&self) -> Result<Vec<Receipt>> {
        let _guard = self.guarded()?;
        let mut query = self
            .connection
            .prepare(
                "SELECT d.id, d.title, d.source_key, d.source_hash, d.kind FROM documents d
             LEFT JOIN semantic_documents s ON d.id=s.id
             WHERE d.trashed_at IS NULL AND d.source_hash IS NOT NULL
               AND (s.id IS NULL OR s.source_key<>d.source_key OR s.source_hash<>d.source_hash
                    OR s.title<>d.title OR s.model<>?1)
             ORDER BY d.updated_at DESC, d.id",
            )
            .map_err(|e| e.to_string())?;
        query
            .query_map([MODEL_REVISION], |row| {
                let kind: String = row.get(4)?;
                Ok(Receipt {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    source_key: row.get(2)?,
                    hash: row.get(3)?,
                    timed: matches!(
                        kind.as_str(),
                        "audio_recording" | "youtube" | "video" | "podcast"
                    ),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub(crate) fn save_semantic(
        &self,
        receipt: &Receipt,
        passages: Vec<(Passage, Vector)>,
    ) -> Result<bool> {
        let _guard = self.guarded()?;
        let tx = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        let current: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND source_key=?2 AND source_hash=?3 AND title=?4 AND trashed_at IS NULL)",
            params![receipt.id, receipt.source_key, receipt.hash, receipt.title],
            |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if !current {
            return Ok(false);
        }
        tx.execute("DELETE FROM semantic_documents WHERE id=?1", [&receipt.id])
            .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO semantic_documents (id,source_key,source_hash,title,model) VALUES (?1,?2,?3,?4,?5)",
            params![receipt.id, receipt.source_key, receipt.hash, receipt.title, MODEL_REVISION],
        ).map_err(|e| e.to_string())?;
        {
            let mut insert = tx
                .prepare("INSERT INTO semantic_passages VALUES (?1,?2,?3,?4,?5,?6)")
                .map_err(|e| e.to_string())?;
            for (passage, vector) in passages {
                let bytes: Vec<u8> = vector.iter().flat_map(|v| v.to_le_bytes()).collect();
                insert
                    .execute(params![
                        receipt.id,
                        passage.anchor.range.start as i64,
                        passage.anchor.range.end as i64,
                        passage.anchor.timestamp.and_then(|n| i64::try_from(n).ok()),
                        passage.text,
                        bytes
                    ])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub(crate) fn semantic_hits(
        &self,
        query: &Query,
        vector: &Vector,
        workspace: Option<&str>,
    ) -> Result<Vec<Hit>> {
        let _guard = self.guarded()?;
        let mut select = self.connection.prepare(
            "SELECT p.id, p.start, p.end, p.timestamp, p.text, p.vector
             FROM semantic_passages p JOIN semantic_documents s ON s.id=p.id JOIN documents d ON d.id=s.id
             WHERE d.trashed_at IS NULL AND d.source_hash=s.source_hash AND d.source_key=s.source_key
               AND d.title=s.title AND s.model=?1 AND (?2 IS NULL OR d.workspace_id=?2)",
        ).map_err(|e| e.to_string())?;
        let terms = content_terms(query);
        let mut rows = select
            .query(params![MODEL_REVISION, workspace])
            .map_err(|e| e.to_string())?;
        let mut grouped: HashMap<String, Vec<Scored>> = HashMap::new();
        let mut count = 0;
        let mut sum = 0.0;
        let mut squares = 0.0;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let value = row
                .get_ref(5)
                .and_then(|v| v.as_blob().map_err(|_| rusqlite::Error::InvalidQuery))
                .map_err(|e| e.to_string())?;
            if value.len() != DIMENSIONS * 4 {
                continue;
            }
            let cosine = vector
                .iter()
                .zip(value.chunks_exact(4))
                .map(|(q, p)| q * f32::from_le_bytes(p.try_into().expect("four bytes")))
                .sum::<f32>();
            if !cosine.is_finite() {
                continue;
            }
            let text: String = row.get(4).map_err(|e| e.to_string())?;
            let words = if terms.is_empty() {
                0.0
            } else {
                terms
                    .iter()
                    .filter(|term| Fold::default().contains(&text, term))
                    .count() as f32
                    / terms.len() as f32
            };
            let id: String = row.get(0).map_err(|e| e.to_string())?;
            grouped.entry(id).or_default().push(Scored {
                range: row.get::<_, i64>(1).map_err(|e| e.to_string())? as usize
                    ..row.get::<_, i64>(2).map_err(|e| e.to_string())? as usize,
                timestamp: row
                    .get::<_, Option<i64>>(3)
                    .map_err(|e| e.to_string())?
                    .and_then(|n| u64::try_from(n).ok()),
                text,
                cosine,
                words,
            });
            count += 1;
            sum += cosine;
            squares += cosine * cosine;
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let mean = sum / count as f32;
        let spread = (squares / count as f32 - mean * mean)
            .max(0.0)
            .sqrt()
            .max(0.03);
        let mut ranked = Vec::new();
        for (id, group) in grouped {
            let strongest = group
                .iter()
                .map(|p| p.cosine)
                .max_by(f32::total_cmp)
                .unwrap_or(0.0);
            let words = group
                .iter()
                .map(|p| p.words)
                .max_by(f32::total_cmp)
                .unwrap_or(0.0);
            let meaning = (strongest - mean) / spread;
            // Filter only the weakest tail. A narrow workspace may have too
            // few passages to estimate a useful per-query distribution.
            if strongest < 0.40 || (count >= 20 && meaning < 0.75 && words < 0.5) {
                continue;
            }
            let chosen = best_passage(group);
            ranked.push((id, meaning + 1.5 * words * words, chosen));
        }
        ranked.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.truncate(crate::quick_search::LIMIT);
        // Existing indexes already have byte offsets. Read the cached Markdown
        // for the selected untimed results as one batch, without re-embedding.
        let untimed: Vec<_> = ranked
            .iter()
            .filter(|(_, _, p)| p.timestamp.is_none())
            .map(|(id, _, _)| id.as_str())
            .collect();
        let mut sources = HashMap::<String, String>::new();
        if !untimed.is_empty() {
            let placeholders = vec!["?"; untimed.len()].join(",");
            let mut statement = self
                .connection
                .prepare(&format!(
                    "SELECT id, body FROM source_search WHERE id IN ({placeholders})"
                ))
                .map_err(|e| e.to_string())?;
            sources = statement
                .query_map(rusqlite::params_from_iter(untimed), |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<_>>()
                .map_err(|e| e.to_string())?;
        }
        let mut document = self
            .connection
            .prepare(&format!(
                "SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"
            ))
            .map_err(|e| e.to_string())?;
        ranked
            .into_iter()
            .map(|(id, _, passage)| {
                let value = document
                    .query_row([&id], row_document)
                    .map_err(|e| e.to_string())?;
                let heading = sources
                    .get(&id)
                    .and_then(|source| section_heading(source, passage.range.start, &value.title));
                Ok(Hit {
                    document: value,
                    snippet: passage.text,
                    cached: true,
                    passage: Some(PassageAnchor {
                        range: passage.range,
                        timestamp: passage.timestamp,
                        heading,
                    }),
                })
            })
            .collect()
    }
}

fn content_terms(query: &Query) -> Vec<&str> {
    const STOP: &[&str] = &[
        "about", "and", "are", "can", "could", "did", "does", "for", "from", "how", "into", "the",
        "that", "their", "this", "was", "were", "what", "when", "where", "which", "with", "would",
        "you", "your",
    ];
    query
        .terms
        .iter()
        .map(|(term, _)| term.as_str())
        .filter(|term| {
            term.chars().count() >= 3 && !STOP.iter().any(|word| term.eq_ignore_ascii_case(word))
        })
        .collect()
}

struct Scored {
    range: Range<usize>,
    timestamp: Option<u64>,
    text: String,
    cosine: f32,
    words: f32,
}

fn best_passage(mut group: Vec<Scored>) -> Scored {
    group.sort_unstable_by(|a, b| {
        b.cosine
            .total_cmp(&a.cosine)
            .then(a.range.start.cmp(&b.range.start))
    });
    let mut lexical: Vec<_> = (0..group.len()).filter(|&i| group[i].words > 0.0).collect();
    lexical.sort_unstable_by(|&a, &b| group[b].words.total_cmp(&group[a].words).then(a.cmp(&b)));
    let lexical: HashMap<_, _> = lexical
        .into_iter()
        .enumerate()
        .map(|(rank, i)| (i, rank))
        .collect();
    let score = |rank| {
        1.0 / (11 + rank) as f32
            + lexical
                .get(&rank)
                .map_or(0.0, |word_rank| 1.0 / (11 + word_rank) as f32)
    };
    let best = (0..group.len())
        .max_by(|&a, &b| score(a).total_cmp(&score(b)).then(b.cmp(&a)))
        .unwrap_or(0);
    group.swap_remove(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_index_uses_current_receipts_and_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(dir.path(), "https://savit.test", "user").unwrap();
        let mut item = Document {
            id: "doc".into(),
            source_key: "1".into(),
            title: "Article".into(),
            workspace_id: Some("left".into()),
            ..Default::default()
        };
        store.upsert_documents(&[item.clone()]).unwrap();
        let body = "# Article\n\n## Setting matters\n\nThe environment changes behavior.";
        store.save_source("doc", "1", body).unwrap();
        let receipt = store.semantic_pending().unwrap().pop().unwrap();
        let mut vector = [0.0; DIMENSIONS];
        vector[0] = 1.0;
        let passages = || {
            crate::semantic_search::split(body, false)
                .into_iter()
                .map(|p| (p, vector))
                .collect()
        };
        assert!(store.save_semantic(&receipt, passages()).unwrap());
        assert!(store.semantic_pending().unwrap().is_empty());
        let q = Query::parse("how do habits form").unwrap();
        let hits = store.semantic_hits(&q, &vector, Some("left")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0]
                .passage
                .as_ref()
                .and_then(|passage| passage.heading.as_deref()),
            Some("Setting matters")
        );
        assert!(
            store
                .semantic_hits(&q, &vector, Some("right"))
                .unwrap()
                .is_empty()
        );
        item.source_key = "2".into();
        store.upsert_documents(&[item.clone()]).unwrap();
        assert!(store.semantic_hits(&q, &vector, None).unwrap().is_empty());
        assert!(!store.save_semantic(&receipt, passages()).unwrap());
        store.save_source("doc", "2", body).unwrap();
        assert_eq!(store.semantic_pending().unwrap().len(), 1);
    }
}
