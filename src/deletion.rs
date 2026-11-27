//! Recoverable Trash operations. Rows move immediately; acknowledgements persist metadata.
use crate::{ApiError, Document, Event, State, Tx, client, sync::Cache};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const UNDO_TIME: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(crate) struct DeletionState {
    pub pending: HashMap<String, Pending>,
    pub notices: Vec<Notice>,
    pub window_blurred: bool,
}
pub(crate) struct Pending {
    pub before: Document,
    pub trashed: bool,
    pub undo_requested: bool,
}
pub(crate) struct Notice {
    pub id: String,
    pub title: String,
    pub trashed: bool,
    pub error: Option<String>,
    pub hovered: bool,
    pub dismiss_at: Option<Instant>,
    pub time_left: Duration,
}

enum Acknowledged {
    Apply(Document),
    Restore(Document),
}

impl DeletionState {
    fn begin(&mut self, document: Document, trashed: bool) -> Document {
        let id = document.id.clone();
        self.notices.retain(|n| n.id != id);
        self.notices.push(Notice {
            id: id.clone(),
            title: document.title.clone(),
            trashed,
            error: None,
            hovered: false,
            dismiss_at: None,
            time_left: UNDO_TIME,
        });
        if self.notices.len() > 3 {
            self.notices.remove(0);
        }
        self.pending.insert(
            id,
            Pending {
                before: document.clone(),
                trashed,
                undo_requested: false,
            },
        );
        let mut optimistic = document;
        optimistic.trashed_at = trashed.then_some(optimistic.updated_at.max(1));
        optimistic
    }

    fn request_undo(&mut self, id: &str) -> Option<Document> {
        let pending = self.pending.get_mut(id)?;
        if !pending.trashed || pending.undo_requested {
            return None;
        }
        pending.undo_requested = true;
        Some(pending.before.clone())
    }

    fn acknowledge(&mut self, document: Document, now: Instant) -> Option<Acknowledged> {
        let id = document.id.clone();
        let pending = self.pending.remove(&id)?;
        if pending.undo_requested && pending.trashed {
            self.pending.insert(
                id,
                Pending {
                    before: document.clone(),
                    trashed: false,
                    undo_requested: false,
                },
            );
            return Some(Acknowledged::Restore(document));
        }
        if !pending.trashed {
            self.notices.retain(|n| n.id != id);
        } else if let Some(notice) = self.notices.iter_mut().find(|n| n.id == id) {
            notice.dismiss_at = Some(now + UNDO_TIME);
            notice.time_left = UNDO_TIME;
        }
        Some(Acknowledged::Apply(document))
    }

    fn failed(&mut self, id: String, message: String) -> Option<Document> {
        let pending = self.pending.remove(&id)?;
        self.notices.retain(|n| n.id != id);
        self.notices.push(Notice {
            id,
            title: pending.before.title.clone(),
            trashed: pending.trashed,
            error: Some(message),
            hovered: false,
            dismiss_at: None,
            time_left: UNDO_TIME,
        });
        Some(pending.before)
    }
}

impl State {
    pub(crate) fn change_trash(&mut self, id: &str, trashed: bool, tx: &mut Tx) {
        if trashed && self.local_recording_in_progress(id) {
            return;
        }
        if !self.library_available() && !self.demo
            || self.deletion.pending.contains_key(id)
            || self.info.busy.is_some()
        {
            return;
        }
        let Some(document) = self.library.documents.iter().find(|d| d.id == id).cloned() else {
            return;
        };
        if document.trashed_at.is_some() == trashed {
            return;
        }
        self.close_menus();
        let optimistic = self.deletion.begin(document.clone(), trashed);
        self.apply_trash_metadata(optimistic, tx);
        self.send_trash(document, trashed);
    }

    fn send_trash(&self, document: Document, trashed: bool) {
        let worker = self.worker();
        if self.demo {
            let mut updated = document;
            updated.updated_at += 1;
            updated.trashed_at = trashed.then_some(updated.updated_at);
            worker.send(Event::TrashSaved(updated, None));
            return;
        }
        if let Some(cache) = self.local_library.clone() {
            std::thread::spawn(move || {
                let result = cache.access(&|| worker.active(), |store| {
                    store.update_local_trash(&document.id, document.updated_at, trashed)
                });
                match result {
                    Ok(Some(updated)) => {
                        let id = updated.id.clone();
                        worker.send(Event::TrashSaved(updated, None));
                        if !trashed
                            && let Ok(Some(values)) = cache.access(&|| worker.active(), |store| {
                                store.load_originals_for_document(&id)
                            })
                        {
                            worker.send(Event::OriginalSnapshots(values));
                        }
                    }
                    Ok(None) => {}
                    Err(error) => worker.send(Event::TrashFailed(document.id, error)),
                }
            });
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let result = if trashed {
                client::trash_document(&session, &document.id, document.updated_at)
            } else {
                client::restore_document(&session, &document.id, document.updated_at)
            };
            match result {
                Ok(result)
                    if session.user.id.as_ref() == Some(&result.user_id)
                        && result.document.id == document.id =>
                {
                    let warning = Cache::for_session(&session)
                        .and_then(|cache| {
                            cache.access(&|| worker.active(), |store| {
                                store.upsert_documents(std::slice::from_ref(&result.document))
                            })
                        })
                        .err()
                        .map(|_| {
                            "Saved online. The offline copy will update on the next sync."
                                .to_owned()
                        });
                    worker.send(Event::TrashSaved(result.document, warning));
                }
                Ok(_) => worker.send(Event::TrashFailed(document.id, ApiError::Unauthorized)),
                Err(error) => worker.send(Event::TrashFailed(document.id, error)),
            }
        });
    }

    pub(crate) fn undo_trash(&mut self, id: &str, tx: &mut Tx) {
        if self.deletion.pending.contains_key(id) {
            if let Some(before) = self.deletion.request_undo(id) {
                self.apply_trash_metadata(before, tx);
            }
            return;
        }
        self.change_trash(id, false, tx);
    }

    pub(crate) fn trash_saved(&mut self, document: Document, warning: Option<String>, tx: &mut Tx) {
        let Some(outcome) = self.deletion.acknowledge(document, Instant::now()) else {
            return;
        };
        match outcome {
            Acknowledged::Restore(document) => {
                self.send_trash(document, false);
                return;
            }
            Acknowledged::Apply(document) => {
                let document = self.library.resolve_operation(document);
                self.apply_trash_metadata(document, tx);
            }
        }
        self.error = warning;
        self.sync.next_sync = std::time::Instant::now();
    }

    pub(crate) fn trash_failed(&mut self, id: String, error: ApiError, tx: &mut Tx) {
        if matches!(error, ApiError::Unauthorized) {
            self.fail(error);
            return;
        }
        let Some(before) = self.deletion.failed(id, error.message()) else {
            return;
        };
        let before = self.library.resolve_operation(before);
        self.apply_trash_metadata(before, tx);
        self.sync.next_sync = std::time::Instant::now();
    }

    fn apply_trash_metadata(&mut self, document: Document, tx: &mut Tx) {
        let id = document.id.clone();
        let source_changed = self
            .library
            .document(&id)
            .is_some_and(|before| before.source_key != document.source_key);
        let ids = self
            .library
            .visible_documents()
            .filter(|d| self.matches_search(d))
            .map(|d| d.id.clone())
            .collect::<Vec<_>>();
        let neighbor = ids
            .iter()
            .position(|d| d == &id)
            .and_then(|i| {
                ids.get(i + 1)
                    .or_else(|| i.checked_sub(1).and_then(|i| ids.get(i)))
            })
            .cloned();
        self.library.replace_document(document);
        if self.reader.selected.as_ref() == Some(&id)
            && !self.library.visible_documents().any(|d| d.id == id)
        {
            self.reader.selected = None;
            self.reader.source = None;
            if let Some(next) = neighbor.as_ref() {
                self.select(next.clone());
            } else {
                self.reconcile_workspace();
            }
            tx.focus(
                neighbor
                    .map(|id| {
                        format!(
                            "{}-{id}",
                            if self.is_gallery() {
                                "gallery-doc"
                            } else {
                                "doc"
                            }
                        )
                    })
                    .unwrap_or_else(|| "input".into()),
                true,
            );
        }
        // Undo/rollback can bring back the last visible source. Select it now;
        // an unchanged background refresh does not emit another library snapshot.
        if self.reader.selected.is_none() && self.library.visible_documents().next().is_some() {
            self.reconcile_workspace();
        }
        if self.reader.selected.as_ref() == Some(&id) {
            // A deferred newer revision can change source generation or artwork
            // while leaving this document visible in Trash.
            self.update_source();
            if source_changed && self.reader.source.is_none() {
                self.select(id.clone());
            }
            self.request_reader_images();
        }
        if self.info.document.as_ref() == Some(&id) {
            self.info = Default::default();
        }
        self.validate_document_menu();
        self.gallery.image_style = None;
        self.request_list_icons();
        self.search.query.clear();
        tx.animated();
    }

    pub(crate) fn show_trash(&mut self, tx: &mut Tx) {
        self.quick.clear_return();
        self.close_menus();
        self.checkpoint_reading();
        self.library.trash = true;
        self.search = Default::default();
        self.gallery.reading = false;
        self.gallery.clear_document();
        self.gallery.clear_collection();
        self.gallery.scroll.set([0.0; 2]);
        self.library.scroll.set([0.0; 2]);
        self.reader.selected = None;
        self.reader.source = None;
        self.reconcile_workspace();
        self.page = crate::state::Page::Library;
        tx.focus("trash-nav", tx.by_keys());
        tx.instant();
    }

    pub(crate) fn poll_trash_notices(&mut self, now: Instant, tx: &mut Tx) -> bool {
        let count = self.deletion.notices.len();
        let focused = tx.focused().map(str::to_owned);
        let blurred = self.deletion.window_blurred;
        self.deletion.notices.retain_mut(|notice| {
            if notice.error.is_some() || self.deletion.pending.contains_key(&notice.id) {
                return true;
            }
            let focused = focused
                .as_deref()
                .is_some_and(|key| key == format!("trash-undo-{}", notice.id) || key == "close");
            if notice.hovered || focused || blurred {
                if let Some(due) = notice.dismiss_at.take() {
                    notice.time_left = due.saturating_duration_since(now);
                }
                // Focus changes are runtime-owned; a quiet wake observes leaving Undo
                // without rebuilding or redrawing the view while it remains paused.
                tx.wake_after(Duration::from_millis(200));
                return true;
            }
            let due = *notice.dismiss_at.get_or_insert(now + notice.time_left);
            if due <= now {
                return false;
            }
            tx.wake_after(due.saturating_duration_since(now));
            true
        });
        let changed = self.deletion.notices.len() != count;
        if changed {
            tx.animated();
        }
        changed
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn undo_before_ack_uses_acknowledged_version_and_does_not_consume_another_operation() {
        let mut deletion = DeletionState::default();
        let original = Document {
            id: "first".into(),
            updated_at: 10,
            ..Default::default()
        };
        deletion.begin(original.clone(), true);
        deletion.begin(
            Document {
                id: "second".into(),
                ..Default::default()
            },
            true,
        );
        assert_eq!(deletion.request_undo("first").unwrap().updated_at, 10);
        assert!(deletion.request_undo("first").is_none());
        let acknowledged = Document {
            updated_at: 11,
            trashed_at: Some(11),
            ..original
        };
        let Some(Acknowledged::Restore(restore)) =
            deletion.acknowledge(acknowledged, Instant::now())
        else {
            panic!("Undo must schedule a versioned restore");
        };
        assert_eq!(restore.updated_at, 11);
        assert!(!deletion.pending["first"].trashed);
        assert!(deletion.pending["second"].trashed);
        let rollback = deletion
            .failed("first".into(), "restore failed".into())
            .unwrap();
        assert_eq!(rollback.trashed_at, Some(11));
        assert!(
            deletion
                .notices
                .iter()
                .any(|n| n.id == "first" && n.error.is_some() && n.dismiss_at.is_none())
        );
        assert!(deletion.pending.contains_key("second"));
    }

    #[test]
    fn newer_sync_during_pending_trash_wins_on_both_acknowledgement_and_rollback() {
        for failed in [false, true] {
            let mut state = State {
                demo: true,
                ..Default::default()
            };
            let original = Document {
                id: "document".into(),
                title: "Original title".into(),
                updated_at: 10,
                ..Default::default()
            };
            state.library.insert_document(original.clone());
            let optimistic = state.deletion.begin(original.clone(), true);
            state.apply_trash_metadata(optimistic, &mut Tx::default());
            state.library_received(vec![Document {
                title: "Newer synchronized title".into(),
                updated_at: 20,
                // Another client has already restored this newer revision.
                trashed_at: None,
                ..original.clone()
            }]);
            assert!(
                state
                    .library
                    .document("document")
                    .unwrap()
                    .trashed_at
                    .is_some()
            );
            if failed {
                state.trash_failed("document".into(), ApiError::Network, &mut Tx::default());
            } else {
                state.trash_saved(
                    Document {
                        updated_at: 11,
                        trashed_at: Some(11),
                        ..original
                    },
                    None,
                    &mut Tx::default(),
                );
            }
            let current = state.library.document("document").unwrap();
            assert_eq!(current.updated_at, 20);
            assert_eq!(current.title, "Newer synchronized title");
            assert!(current.trashed_at.is_none());
            assert!(state.deletion.pending.is_empty());
            assert_eq!(state.reader.selected.as_deref(), Some("document"));
        }
    }

    #[test]
    fn deferred_source_generation_clears_the_old_body_when_the_document_stays_visible() {
        let mut state = State {
            demo: true,
            ..Default::default()
        };
        state.library.trash = true;
        let original = Document {
            id: "document".into(),
            title: "Source".into(),
            source_key: "old-source".into(),
            updated_at: 10,
            ..Default::default()
        };
        state.library.insert_document(original.clone());
        state
            .reader
            .sources
            .insert("document".into(), ("old-source".into(), "Old body".into()));
        let optimistic = state.deletion.begin(original.clone(), true);
        state.apply_trash_metadata(optimistic, &mut Tx::default());
        assert_eq!(state.reader.source.as_deref(), Some("Old body"));
        state.library_received(vec![Document {
            source_key: "new-source".into(),
            updated_at: 20,
            trashed_at: Some(20),
            ..original.clone()
        }]);
        assert_eq!(state.reader.source.as_deref(), Some("Old body"));
        state.trash_saved(
            Document {
                updated_at: 11,
                trashed_at: Some(11),
                ..original
            },
            None,
            &mut Tx::default(),
        );
        assert_eq!(
            state.library.document("document").unwrap().source_key,
            "new-source"
        );
        assert_eq!(state.reader.selected.as_deref(), Some("document"));
        assert!(state.reader.source.is_none());
        assert!(state.reader.loading_reading);
    }
}
