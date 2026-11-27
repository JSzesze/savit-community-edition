//! Revision-selected sidecar seeding. The reader never starts this network work.
use crate::{
    ApiError, Cache, State, client,
    sync::{Remote, Update},
};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) fn sync(
    remote: &impl Remote,
    cache: &Cache,
    preferred: Option<&str>,
    active: &(impl Fn() -> bool + Sync),
    update: &(impl Fn(Update) + Sync),
) -> Result<usize, ApiError> {
    let mut pending = cache
        .access(active, |s| s.pending_sidecars())?
        .unwrap_or_default();
    pending.sort_by_key(|d| preferred != Some(d.id.as_str()));
    let queue = Mutex::new(VecDeque::from(pending));
    let stopped = AtomicBool::new(false);
    let results = std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..2 {
            workers.push(scope.spawn(|| -> Result<usize, ApiError> {
                let mut saved = 0;
                while active() && !stopped.load(Ordering::Relaxed) {
                    let batch: Vec<_> = {
                        let mut q = queue.lock().unwrap();
                        (0..2).filter_map(|_| q.pop_front()).collect()
                    };
                    if batch.is_empty() {
                        break;
                    }
                    let ids: Vec<_> = batch.iter().map(|d| d.id.clone()).collect();
                    let result = (|| {
                        let response = remote.sidecars(&ids)?;
                        if response.user_id != cache.user {
                            return Err(ApiError::Unauthorized);
                        }
                        if response.documents.len() > batch.len() {
                            return Err(ApiError::Other("Unexpected sidecar batch size.".into()));
                        }
                        let mut seen = HashSet::new();
                        for value in response.documents {
                            if value.annotations.user_id != cache.user {
                                return Err(ApiError::Unauthorized);
                            }
                            if !ids.contains(&value.id) || !seen.insert(value.id.clone()) {
                                return Err(ApiError::Other("Unexpected sidecar document.".into()));
                            }
                            if let Some(Some(originals)) = cache.access(active, |s| {
                                if s.save_sidecar(&value)? {
                                    s.load_originals().map(Some)
                                } else {
                                    Ok(None)
                                }
                            })? {
                                update(Update::Sidecar(value));
                                update(Update::Originals(originals));
                                saved += 1;
                            }
                        }
                        Ok(())
                    })();
                    if let Err(error) = result {
                        stopped.store(true, Ordering::Relaxed);
                        return Err(error);
                    }
                }
                Ok(saved)
            }));
        }
        workers
            .into_iter()
            .map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    Err(ApiError::Other(
                        "Sidecar sync stopped. Retry to continue.".into(),
                    ))
                })
            })
            .collect::<Vec<_>>()
    });
    crate::sync::source_results(results)
}

impl State {
    pub(crate) fn sidecar_received(&mut self, value: client::Sidecar, tx: &mut rune::Tx) {
        if !self
            .library
            .documents
            .iter()
            .any(|d| d.id == value.id && d.source_key == value.source_key && d.trashed_at.is_none())
        {
            return;
        }
        if value.original.is_none() {
            self.forget_original(&value.id);
        }
        self.document_notes_sidecar(&value);
        let book = crate::book_outline::Presentation {
            sections: value.book_outline,
            cover_start: value.book_cover_start,
            pdf: value.pdf_reading,
        };
        self.book_outline_received(value.id, value.source_key, book, tx);
        self.ai_sidecar(value.ai, tx);
        self.annotation_sidecar(value.annotations, tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Document,
        client::{
            AiDocument, Annotation, AnnotationNote, Annotations, ManifestPage, Presence, Sidecar,
            Sidecars, Sources,
        },
        sync,
    };
    use std::sync::atomic::AtomicUsize;

    struct Fake {
        documents: Vec<Document>,
        calls: AtomicUsize,
        owner: &'static str,
        fail: bool,
        stale: bool,
    }
    impl Remote for Fake {
        fn manifest(&self, _: Option<&str>) -> Result<ManifestPage, ApiError> {
            Ok(ManifestPage {
                collections: None,
                user_id: "owner".into(),
                documents: self.documents.clone(),
                workspaces: None,
                is_done: true,
                cursor: None,
            })
        }
        fn sources(&self, _: &[String]) -> Result<Sources, ApiError> {
            panic!("Already saved source bytes must not be fetched again")
        }
        fn presence(&self, ids: &[String]) -> Result<Presence, ApiError> {
            Ok(Presence {
                user_id: "owner".into(),
                present_ids: ids.to_vec(),
            })
        }
        fn sidecars(&self, ids: &[String]) -> Result<Sidecars, ApiError> {
            assert!(ids.len() <= 2);
            self.calls.fetch_add(1, Ordering::Relaxed);
            if self.fail {
                return Err(ApiError::Network);
            }
            let documents = ids
                .iter()
                .map(|id| {
                    let mut value = bundle(self.documents.iter().find(|d| &d.id == id).unwrap());
                    if self.stale {
                        value.revision = "obsolete".into();
                    }
                    value
                })
                .collect();
            Ok(Sidecars {
                user_id: self.owner.into(),
                documents,
            })
        }
    }
    fn doc(id: &str) -> Document {
        Document {
            id: id.into(),
            title: id.into(),
            kind: "text_document".into(),
            source_key: "source-v1".into(),
            sidecar_revision: "r1".into(),
            ..Default::default()
        }
    }
    fn bundle(d: &Document) -> Sidecar {
        Sidecar {
            id: d.id.clone(),
            source_key: d.source_key.clone(),
            revision: d.sidecar_revision.clone(),
            original: None,
            book_outline: Vec::new(),
            book_cover_start: None,
            pdf_reading: None,
            notes_html: None,
            notes_text: if d.sidecar_revision == "r2" {
                String::new()
            } else {
                "Document-level personal notes".into()
            },
            ai: AiDocument {
                id: d.id.clone(),
                source_key: d.source_key.clone(),
                summary: Some(format!("Saved summary {}", d.sidecar_revision)),
                summary_status: "ready".into(),
                can_summarize: true,
                cleaned_transcript_included: Some(true),
                cleaned_transcript: Some("An offline cleaned transcript".into()),
                has_cleaned_transcript: Some(true),
                ..Default::default()
            },
            annotations: Annotations {
                user_id: "owner".into(),
                document_id: d.id.clone(),
                source_key: d.source_key.clone(),
                source_hash: "raw-hash".into(),
                source_ready: true,
                annotations: if d.sidecar_revision == "r2" {
                    vec![]
                } else {
                    vec![Annotation {
                        id: "highlight".into(),
                        notes: vec![AnnotationNote {
                            text: "Attached personal note".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }]
                },
                ..Default::default()
            },
        }
    }
    fn fixture() -> (tempfile::TempDir, Cache, Fake) {
        let temp = tempfile::tempdir().unwrap();
        let cache = Cache {
            api: "https://test.convex.site".into(),
            user: "owner".into(),
            root: Some(temp.path().into()),
        };
        let remote = Fake {
            documents: vec![doc("one"), doc("two"), doc("three")],
            calls: AtomicUsize::new(0),
            owner: "owner",
            fail: false,
            stale: false,
        };
        cache
            .access(&|| true, |s| {
                s.upsert_documents(&remote.documents)?;
                for d in &remote.documents {
                    s.save_source(&d.id, &d.source_key, "Immutable published source")?;
                }
                Ok(())
            })
            .unwrap();
        (temp, cache, remote)
    }

    #[test]
    fn full_seed_survives_reopen_and_only_changed_revisions_download_again() {
        let (_temp, cache, mut remote) = fixture();
        let delivered = AtomicUsize::new(0);
        sync::run(&remote, &cache, Some("one"), &|| true, &|v| {
            if matches!(v, Update::Sidecar(_)) {
                delivered.fetch_add(1, Ordering::Relaxed);
            }
        })
        .unwrap();
        assert_eq!(remote.calls.load(Ordering::Relaxed), 2);
        assert_eq!(delivered.load(Ordering::Relaxed), 3);
        cache
            .access(&|| true, |s| {
                assert!(s.pending_sidecars()?.is_empty());
                assert_eq!(
                    s.read_ai("three")?.unwrap().cleaned_transcript.as_deref(),
                    Some("An offline cleaned transcript")
                );
                assert_eq!(
                    s.read_annotations("two")?.unwrap().annotations[0].notes[0].text,
                    "Attached personal note"
                );
                Ok(())
            })
            .unwrap();
        sync::run(&remote, &cache, None, &|| true, &|_| {}).unwrap();
        assert_eq!(
            remote.calls.load(Ordering::Relaxed),
            2,
            "No unchanged body requests after reopening SQLite"
        );
        remote.documents[1].sidecar_revision = "r2".into();
        sync::run(&remote, &cache, None, &|| true, &|_| {}).unwrap();
        assert_eq!(remote.calls.load(Ordering::Relaxed), 3);
        cache
            .access(&|| true, |s| {
                assert_eq!(
                    s.read_ai("two")?.unwrap().summary.as_deref(),
                    Some("Saved summary r2")
                );
                assert!(
                    s.read_annotations("two")?.unwrap().annotations.is_empty(),
                    "Deletion replaces the local snapshot"
                );
                assert_eq!(
                    s.read_source("two")?.as_deref(),
                    Some("Immutable published source")
                );
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn interrupted_and_wrong_account_sidecar_sync_preserve_acknowledged_content() {
        let (_temp, cache, mut remote) = fixture();
        sync(&remote, &cache, None, &|| true, &|_| {}).unwrap();
        remote.documents[0].sidecar_revision = "r2".into();
        cache
            .access(&|| true, |s| s.upsert_documents(&remote.documents))
            .unwrap();
        remote.fail = true;
        assert!(matches!(
            sync(&remote, &cache, None, &|| true, &|_| {}),
            Err(ApiError::Network)
        ));
        remote.fail = false;
        remote.owner = "other-account";
        assert!(matches!(
            sync(&remote, &cache, None, &|| true, &|_| {}),
            Err(ApiError::Unauthorized)
        ));
        cache
            .access(&|| true, |s| {
                assert_eq!(
                    s.read_ai("one")?.unwrap().summary.as_deref(),
                    Some("Saved summary r1")
                );
                assert_eq!(s.pending_sidecars()?.len(), 1);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn stale_generation_and_cancelled_workers_never_publish_a_fresh_receipt() {
        let (_temp, cache, mut remote) = fixture();
        remote.stale = true;
        let published = AtomicUsize::new(0);
        assert_eq!(
            sync(&remote, &cache, None, &|| true, &|_| {
                published.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap(),
            0
        );
        assert_eq!(published.load(Ordering::Relaxed), 0);
        cache
            .access(&|| true, |s| {
                assert_eq!(s.pending_sidecars()?.len(), 3);
                assert!(s.read_ai("one")?.is_none());
                Ok(())
            })
            .unwrap();
        let calls = remote.calls.load(Ordering::Relaxed);
        sync(&remote, &cache, None, &|| false, &|_| {
            panic!("Cancelled work must not publish")
        })
        .unwrap();
        assert_eq!(remote.calls.load(Ordering::Relaxed), calls);
    }

    #[test]
    fn seeded_content_is_ready_and_idle_reader_polling_starts_no_network_work() {
        let (_temp, cache, remote) = fixture();
        sync(&remote, &cache, None, &|| true, &|_| {}).unwrap();
        let mut s = State::default();
        crate::library_scene(&mut s);
        s.library.documents = remote.documents;
        s.reader.selected = None;
        for d in s.library.documents.clone() {
            s.insert_source(d.id, d.source_key, "Immutable published source".into());
        }
        s.select("one".into());
        let value = cache
            .access(&|| true, |store| {
                Ok((
                    store.read_ai("one")?.unwrap(),
                    store.read_annotations("one")?.unwrap(),
                ))
            })
            .unwrap()
            .unwrap();
        s.ai_sidecar(value.0, &mut rune::Tx::default());
        s.annotation_sidecar(value.1, &mut rune::Tx::default());
        s.demo = false;
        assert!(s.ai.loaded && s.annotations.loaded);
        for _ in 0..20 {
            assert!(!s.poll_ai(&mut rune::Tx::default()));
            assert!(!s.poll_annotations(&mut rune::Tx::default()));
            assert!(
                s.receiver.try_recv().is_err(),
                "Idle reading must not schedule a request"
            );
        }
        assert_eq!(s.ai.summary.as_deref(), Some("Saved summary r1"));
        assert_eq!(
            s.annotations.items[0].notes[0].text,
            "Attached personal note"
        );
    }
}
