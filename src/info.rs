//! Property edits are explicit, account guarded, and acknowledged before display.
use crate::{ApiError, Document, Event, State, Tx, client, sync::Cache};

#[derive(Clone, serde::Serialize)]
#[serde(tag = "field", content = "value", rename_all = "lowercase")]
pub(crate) enum Change {
    Title(String),
    Tags(Vec<String>),
    #[serde(rename = "createTag")]
    CreateTag(String),
    Workspace(String),
}

#[derive(Default)]
pub(crate) struct InfoState {
    pub open: bool,
    pub appearance_open: bool,
    pub document: Option<String>,
    pub title_dirty: bool,
    pub title: rune::TextEdit,
    pub title_version: i64,
    pub tag: rune::TextEdit,
    pub tag_open: bool,
    pub tag_active: usize,
    pub tag_loading: bool,
    pub tag_error: Option<String>,
    pub tag_request: u64,
    pub tag_catalog: std::collections::HashMap<String, Vec<String>>,
    clear_tag_query: bool,
    pub workspace_open: bool,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub saved: bool,
    focus_after_save: Option<&'static str>,
}

impl InfoState {
    fn begin_save(&mut self, id: &str, change: &Change) {
        self.clear_tag_query = matches!(change, Change::CreateTag(_));
        self.focus_after_save = Some(match change {
            Change::Title(_) => "info-heading",
            Change::Tags(_) | Change::CreateTag(_) => {
                if self.tag_open {
                    "info-tag-search"
                } else {
                    "info-tag-add"
                }
            }
            Change::Workspace(_) => "info-workspace-trigger",
        });
        self.busy = Some(id.to_owned());
        self.error = None;
        self.saved = false;
        self.workspace_open = false;
    }

    fn acknowledge(
        &mut self,
        document: &Document,
        warning: Option<String>,
    ) -> Option<&'static str> {
        if self.busy.as_deref() == Some(&document.id) {
            self.busy = None;
        }
        if self.document.as_deref() != Some(&document.id) {
            return None;
        }
        self.title = rune::TextEdit::new(&document.title);
        self.title_version = document.updated_at;
        self.title_dirty = false;
        if self.clear_tag_query {
            self.tag = Default::default();
            self.tag_active = 0;
        }
        self.error = warning;
        self.saved = true;
        if self.open {
            self.focus_after_save.take()
        } else {
            None
        }
    }

    fn save_failed(&mut self, id: &str, message: String) -> bool {
        if self.busy.as_deref() == Some(id) {
            self.busy = None;
        }
        if self.document.as_deref() != Some(id) {
            return false;
        }
        self.error = Some(message);
        true
    }

    pub(super) fn begin_tag_request(&mut self, loading: bool) -> u64 {
        self.tag_request = self.tag_request.wrapping_add(1);
        self.tag_error = None;
        self.tag_loading = loading;
        self.tag_request
    }

    fn receive_tags(
        &mut self,
        request: u64,
        workspace: String,
        result: Result<Vec<String>, ApiError>,
    ) -> Result<(), ApiError> {
        if request != self.tag_request {
            return Ok(());
        }
        self.tag_loading = false;
        match result {
            Ok(tags) => {
                self.tag_catalog.insert(workspace, tags);
                self.tag_error = None;
            }
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(_) => self.tag_error = Some("Couldn’t refresh tags. Showing saved tags.".into()),
        }
        Ok(())
    }
}

impl State {
    pub(crate) fn info_tags_received(
        &mut self,
        request: u64,
        workspace: String,
        result: Result<Vec<String>, ApiError>,
    ) {
        if let Err(error) = self.info.receive_tags(request, workspace, result) {
            self.fail(error);
        }
    }

    pub(crate) fn info_failed(&mut self, id: &str, error: ApiError) {
        if matches!(error, ApiError::Unauthorized) {
            self.fail(error);
        } else if self.info.save_failed(id, error.message()) {
            // Sync can deliver a newer title while this request owns the form.
            // Once it finishes, catch up immediately; an unchanged sync need not
            // emit another snapshot. Dirty rename drafts deliberately survive.
            self.refresh_info_title();
            self.sync.next_sync = std::time::Instant::now();
        }
    }

    pub(crate) fn toggle_info(&mut self, tx: &mut Tx) {
        if self.info.open {
            self.info.open = false;
            self.info.tag_open = false;
            self.info.workspace_open = false;
            return;
        }
        let document = self.selected_info_document().cloned();
        self.close_menus();
        self.library.workspace_open = false;
        self.dismiss_unfurl();
        self.info.appearance_open = document.is_none();
        if let Some(document) = document {
            if self.info.document.as_ref() != Some(&document.id) {
                self.info.document = Some(document.id.clone());
                self.info.title = rune::TextEdit::new(&document.title);
                self.info.title_version = document.updated_at;
                self.info.tag = Default::default();
                self.info.title_dirty = false;
                self.info.error = None;
                self.info.saved = false;
            }
            self.refresh_info_title();
        }
        self.info.open = true;
        tx.instant();
    }

    pub(crate) fn selected_info_document(&self) -> Option<&Document> {
        if self.library.trash {
            return None;
        }
        let id = self.reader.selected.as_ref()?;
        self.library.documents.iter().find(|d| &d.id == id)
    }

    pub(crate) fn info_document(&self) -> Option<&Document> {
        self.info
            .document
            .as_ref()
            .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
    }

    pub(crate) fn refresh_info_title(&mut self) {
        if !self.info.title_dirty
            && self.info.busy.is_none()
            && let Some(document) = self.info_document().cloned()
            && self.info.title_version != document.updated_at
        {
            self.info.title = rune::TextEdit::new(document.title);
            self.info.title_version = document.updated_at;
        }
    }

    pub(crate) fn info_title_changed(&mut self, tx: &mut Tx) {
        self.info.title_dirty = self
            .info_document()
            .is_some_and(|d| self.info.title.text != d.title);
        self.info.error = None;
        self.info.saved = false;
        tx.instant();
    }

    pub(crate) fn cancel_info_title(&mut self, tx: &mut Tx) {
        if let Some(document) = self.info_document().cloned() {
            self.info.title = rune::TextEdit::new(document.title);
            self.info.title_version = document.updated_at;
        }
        self.info.title_dirty = false;
        self.info.error = None;
        tx.focus("info-heading", tx.by_keys());
        tx.instant();
    }

    pub(crate) fn rename_from_info(&mut self, tx: &mut Tx) {
        let title = self.info.title.text.trim().to_owned();
        if title.is_empty() || title.chars().count() > 500 {
            self.info.error = Some("Use a title between 1 and 500 characters.".into());
            return;
        }
        if self.info_document().is_some_and(|d| d.title == title) {
            self.cancel_info_title(tx);
            return;
        }
        self.save_info(Change::Title(title), tx);
    }

    pub(crate) fn save_info(&mut self, change: Change, tx: &mut Tx) {
        if self.info.busy.is_some() {
            return;
        }
        let Some(document) = self.info_document().cloned() else {
            return;
        };
        if self.is_local_library() {
            let Some(cache) = self.library_cache() else {
                return;
            };
            self.info.begin_save(&document.id, &change);
            tx.instant();
            let worker = self.worker();
            let expected_updated_at = if matches!(change, Change::Title(_)) {
                self.info.title_version
            } else {
                document.updated_at
            };
            std::thread::spawn(move || {
                match cache.access(&|| worker.active(), |store| match change {
                    Change::Title(title) => store.update_local_title(&document.id, expected_updated_at, &title),
                    Change::Tags(tags) => store.update_local_tags(&document.id, expected_updated_at, tags),
                    Change::CreateTag(tag) => {
                        let mut tags = document.tags;
                        tags.push(tag);
                        store.update_local_tags(&document.id, expected_updated_at, tags)
                    }
                    Change::Workspace(workspace) => store.move_local_document(&document.id, expected_updated_at, &workspace),
                }) {
                    Ok(Some(updated)) => worker.send(Event::InfoSaved(updated, None)),
                    Ok(None) => {}
                    Err(error) => worker.send(Event::InfoFailed(document.id, error)),
                }
            });
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        self.info.begin_save(&document.id, &change);
        tx.instant();
        if self.demo {
            let mut updated = document;
            match change {
                Change::Title(title) => updated.title = title,
                Change::Tags(tags) => updated.tags = tags,
                Change::CreateTag(tag) => updated.tags.push(tag),
                Change::Workspace(workspace) => updated.workspace_id = Some(workspace),
            }
            updated.updated_at += 1;
            self.worker().send(Event::InfoSaved(updated, None));
            return;
        }
        let expected_updated_at = if matches!(change, Change::Title(_)) {
            self.info.title_version
        } else {
            document.updated_at
        };
        let worker = self.worker();
        std::thread::spawn(move || {
            match client::update_document(&session, &document.id, expected_updated_at, &change) {
                Ok(result) if session.user.id.as_ref() == Some(&result.user_id) => {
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
                    worker.send(Event::InfoSaved(result.document, warning));
                }
                Ok(_) => worker.send(Event::InfoFailed(document.id, ApiError::Unauthorized)),
                Err(error) => worker.send(Event::InfoFailed(document.id, error)),
            }
        });
    }

    pub(crate) fn info_saved(&mut self, document: Document, warning: Option<String>, tx: &mut Tx) {
        let id = document.id.clone();
        let previous_workspace = self.library.document(&id).and_then(|doc| doc.workspace_id.clone());
        if let Some(key) = self.info.acknowledge(&document, warning) {
            tx.focus(key, tx.by_keys());
        }
        // Never resurrect a removed document or overwrite newer sync metadata.
        self.library.update_document(document);
        // A newer snapshot may already be in the model while the form was busy.
        // Acknowledging an older response must not leave that older title visible.
        self.refresh_info_title();
        // Moving out of the active workspace chooses a remaining source; All
        // workspaces retains the same reader and its scroll position.
        if self.reader.selected.as_ref() == Some(&id) {
            self.reconcile_workspace();
            self.request_reader_images();
            if self.reader.selected.as_ref() != Some(&id)
                && self.info.document.as_ref() == Some(&id)
            {
                self.info.open = false;
                if self.shell.sources.is_open() && let Some(selected) = self.reader.selected.clone()
                {
                    self.focus_list_document(selected, tx);
                } else {
                    tx.focus("sources-toggle", true);
                }
            }
        }
        self.request_list_icons();
        if previous_workspace.as_ref() != self.library.document(&id).and_then(|doc| doc.workspace_id.as_ref()) {
            self.invalidate_source_search();
        } else {
            self.search.query.clear();
        }
        tx.instant();
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn stale_tag_response_cannot_finish_or_replace_the_current_request() {
        let mut info = InfoState::default();
        let first = info.begin_tag_request(true);
        let current = info.begin_tag_request(true);
        info.receive_tags(first, "old".into(), Ok(vec!["stale".into()]))
            .unwrap();
        assert!(info.tag_loading);
        assert!(info.tag_catalog.is_empty());
        info.receive_tags(current, "current".into(), Ok(vec!["fresh".into()]))
            .unwrap();
        assert!(!info.tag_loading);
        assert_eq!(info.tag_catalog["current"], ["fresh"]);
    }

    #[test]
    fn completion_for_a_previous_document_preserves_the_current_edit_and_pending_save() {
        let mut info = InfoState {
            document: Some("current".into()),
            title: rune::TextEdit::new("unsaved draft"),
            title_dirty: true,
            ..Default::default()
        };
        info.begin_save("current", &Change::Title("unsaved draft".into()));
        assert!(
            info.acknowledge(
                &Document {
                    id: "previous".into(),
                    ..Default::default()
                },
                None
            )
            .is_none()
        );
        assert!(!info.save_failed("previous", "old failure".into()));
        assert_eq!(info.busy.as_deref(), Some("current"));
        assert_eq!(info.title.text, "unsaved draft");
        assert!(info.title_dirty);
        assert!(info.error.is_none());
    }

    fn state_with_pending_info(change: Change) -> State {
        let mut state = State {
            demo: true,
            ..Default::default()
        };
        state.library.insert_document(Document {
            id: "document".into(),
            title: "Original title".into(),
            updated_at: 10,
            ..Default::default()
        });
        state.info.document = Some("document".into());
        state.info.title = rune::TextEdit::new("Original title");
        state.info.title_version = 10;
        if let Change::Title(ref title) = change {
            state.info.title = rune::TextEdit::new(title);
            state.info.title_dirty = true;
        }
        state.info.begin_save("document", &change);
        state
    }

    #[test]
    fn newer_sync_before_older_save_ack_updates_the_form_without_another_snapshot() {
        let mut state = state_with_pending_info(Change::Title("My saved title".into()));
        state.library_received(vec![Document {
            id: "document".into(),
            title: "Newer synchronized title".into(),
            updated_at: 12,
            ..Default::default()
        }]);
        assert_eq!(state.info.title.text, "My saved title");
        state.info_saved(
            Document {
                id: "document".into(),
                title: "My saved title".into(),
                updated_at: 11,
                ..Default::default()
            },
            None,
            &mut Tx::default(),
        );
        assert_eq!(state.info.title.text, "Newer synchronized title");
        assert_eq!(state.info.title_version, 12);
        assert_eq!(
            state.library.document("document").unwrap().title,
            state.info.title.text
        );
        assert!(state.info.busy.is_none());
        assert!(!state.info.title_dirty);
    }

    #[test]
    fn failed_tag_save_releases_deferred_sync_title_but_failed_rename_keeps_its_draft() {
        for change in [
            Change::Tags(vec!["tag".into()]),
            Change::Title("My draft".into()),
        ] {
            let mut state = state_with_pending_info(change);
            state.library_received(vec![Document {
                id: "document".into(),
                title: "Newer synchronized title".into(),
                updated_at: 12,
                ..Default::default()
            }]);
            state.info_failed("document", ApiError::Other("Conflict".into()));
            if state.info.title_dirty {
                assert_eq!(state.info.title.text, "My draft");
                assert_eq!(state.info.title_version, 10);
            } else {
                assert_eq!(state.info.title.text, "Newer synchronized title");
                assert_eq!(state.info.title_version, 12);
            }
            assert_eq!(state.info.error.as_deref(), Some("Conflict"));
            assert!(state.info.busy.is_none());
        }
    }
}
