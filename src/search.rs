//! Scoped, debounced local source queries with index and account generation guards.
use crate::{Cache, Document, Event, State, collections::Query, library_filter::LibraryFilter};
use rune::Tx;
use std::collections::{HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(150);
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scope {
    workspace: Option<String>,
    trash: bool,
    filter: Option<Filter>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Collection(Query),
    Library(LibraryFilter),
}

impl Filter {
    pub(crate) fn matches(&self, document: &Document) -> bool {
        match self {
            Self::Collection(query) => query.matches(document),
            Self::Library(filter) => filter.matches(document),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    query: String,
    scope: Scope,
    generation: u64,
    account_epoch: u64,
}

#[derive(Default)]
pub(crate) struct SearchState {
    pub edit: rune::TextEdit,
    pub hits: Option<HashSet<String>>,
    pub query: String,
    pub due: Option<Instant>,
    generation: u64,
    request: Option<Request>,
}

impl SearchState {
    fn prepare(&mut self, scope: Scope, account_epoch: u64, now: Instant) -> bool {
        let query = self.edit.text.trim().to_owned();
        if query.is_empty() {
            let changed = !self.query.is_empty() || self.request.is_some() || self.hits.is_some();
            self.query.clear();
            self.hits = None;
            self.request = None;
            self.due = None;
            return changed;
        }
        if self.query == query
            && self.request.as_ref().is_some_and(|request| {
                request.scope == scope
                    && request.account_epoch == account_epoch
                    && request.generation == self.generation
            })
        {
            return false;
        }
        let query_changed = self.query != query;
        self.query = query.clone();
        self.hits = None;
        self.generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        self.request = Some(Request {
            query,
            scope,
            generation: self.generation,
            account_epoch,
        });
        // Index updates can arrive continuously during a sync. Coalesce them
        // without postponing an already scheduled refresh indefinitely.
        if query_changed {
            self.due = Some(now + DEBOUNCE);
        } else {
            self.due.get_or_insert(now + DEBOUNCE);
        }
        true
    }

    fn invalidate(&mut self, now: Instant) {
        self.generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        self.request = None;
        self.hits = None;
        if self.edit.text.trim().is_empty() {
            self.due = None;
        } else {
            self.due.get_or_insert(now + DEBOUNCE);
        }
    }

    fn current_hits(&self, scope: &Scope, account_epoch: u64) -> Option<&HashSet<String>> {
        // Hand-authored preview/test fixtures may seed hits without launching I/O.
        // Production results can only populate hits through request acceptance.
        if let Some(request) = &self.request
            && (request.query != self.edit.text.trim()
                || self.query != request.query
                || request.scope != *scope
                || request.account_epoch != account_epoch
                || request.generation != self.generation)
        {
            return None;
        }
        self.hits.as_ref()
    }
}

impl State {
    fn search_scope(&self) -> Scope {
        Scope {
            // Trash is an account-wide destination, matching visible_documents.
            workspace: (!self.library.trash)
                .then(|| self.library.workspace.clone())
                .flatten(),
            trash: self.library.trash,
            filter: if self.library.trash {
                None
            } else {
                self.library.filter.map(Filter::Library).or_else(|| {
                    self.library
                        .active_collection()
                        .map(|collection| Filter::Collection(collection.query.clone()))
                })
            },
        }
    }

    pub(crate) fn source_search_metadata_signature(&self) -> u64 {
        let mut signature = DefaultHasher::new();
        for document in &self.library.documents {
            document.id.hash(&mut signature);
            document.title.hash(&mut signature);
            document.source_key.hash(&mut signature);
            document.workspace_id.hash(&mut signature);
            document.kind.hash(&mut signature);
            document.source_kind.hash(&mut signature);
            document.source_url.hash(&mut signature);
            document.tags.hash(&mut signature);
            document.trashed_at.hash(&mut signature);
        }
        signature.finish()
    }

    pub(crate) fn source_search_document_signature(&self, id: &str) -> u64 {
        let mut signature = DefaultHasher::new();
        self.library
            .document(id)
            .map(|document| {
                (
                    &document.title,
                    &document.source_key,
                    &document.workspace_id,
                    &document.kind,
                    &document.source_url,
                    &document.tags,
                    document.trashed_at,
                )
            })
            .hash(&mut signature);
        signature.finish()
    }

    pub(crate) fn invalidate_source_search(&mut self) {
        self.search.invalidate(Instant::now());
        self.schedule_semantic_index();
        self.refresh_quick_search();
    }

    pub(crate) fn poll_search(&mut self, tx: &mut Tx) {
        if !self.library_available() || self.demo {
            return;
        }
        let Some(request) = self.due_source_search(tx) else {
            return;
        };
        if let Some(cache) = self.library_cache() {
            self.launch_source_search(cache, request);
        }
    }

    fn due_source_search(&mut self, tx: &mut Tx) -> Option<Request> {
        let now = Instant::now();
        if self
            .search
            .prepare(self.search_scope(), self.epoch.load(Ordering::SeqCst), now)
        {
            self.library.pending_list_focus = None;
            self.menu_signature.clear();
        }
        let due = self.search.due?;
        if now < due {
            tx.wake_after(due.saturating_duration_since(now));
            return None;
        }
        self.search.due = None;
        self.search.request.clone()
    }

    fn launch_source_search(&self, cache: Cache, request: Request) {
        let worker = self.worker();
        std::thread::spawn(move || {
            if let Ok(Some(ids)) = cache.access(&|| worker.active(), |store| {
                store.search_source_in_scope(
                    &request.query,
                    request.scope.workspace.as_deref(),
                    request.scope.trash,
                    1000,
                    request.scope.filter.as_ref(),
                )
            }) {
                worker.send(Event::SearchResults(request, ids));
            }
        });
    }

    #[cfg(test)]
    fn poll_source_search(&mut self, cache: Cache, tx: &mut Tx) {
        if let Some(request) = self.due_source_search(tx) {
            self.launch_source_search(cache, request);
        }
    }

    pub(crate) fn search_results(&mut self, request: Request, ids: Vec<String>) {
        if self.search.request.as_ref() == Some(&request)
            && request.generation == self.search.generation
            && request.query == self.search.edit.text.trim()
            && request.query == self.search.query
            && request.scope == self.search_scope()
            && request.account_epoch == self.epoch.load(Ordering::SeqCst)
        {
            self.search.hits = Some(ids.into_iter().collect());
        }
    }

    pub(crate) fn matches_search(&self, document: &Document) -> bool {
        matches(
            document,
            &self.search.edit.text.trim().to_lowercase(),
            self.search
                .current_hits(&self.search_scope(), self.epoch.load(Ordering::SeqCst)),
        )
    }

    /// Read the live edit value, including changes made before the next poll.
    /// Normalize it once for the whole list rather than allocating for every row.
    pub(crate) fn matching_documents(&self) -> impl Iterator<Item = &Document> {
        let query = self.search.edit.text.trim().to_lowercase();
        let scope = self.search_scope();
        let hits = self
            .search
            .current_hits(&scope, self.epoch.load(Ordering::SeqCst));
        self.library
            .visible_documents()
            .filter(move |document| matches(document, &query, hits))
    }
}

fn matches(document: &Document, query: &str, hits: Option<&HashSet<String>>) -> bool {
    query.is_empty()
        || document.title.to_lowercase().contains(query)
        || hits.is_some_and(|ids| ids.contains(&document.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(state: &mut State, query: &str) -> Request {
        state.search.edit = rune::TextEdit::new(query);
        state.search.prepare(
            state.search_scope(),
            state.epoch.load(Ordering::SeqCst),
            Instant::now(),
        );
        state.search.request.clone().unwrap()
    }

    #[test]
    fn title_matching_uses_live_input_and_old_source_results_cannot_replace_current_hits() {
        let mut state = State::default();
        for (id, title) in [("alpha", "Alpha"), ("beta", "Beta")] {
            state.library.insert_document(Document {
                id: id.into(),
                title: title.into(),
                ..Default::default()
            });
        }
        let stale = prepare(&mut state, "Alpha");
        state.search.edit = rune::TextEdit::new("  bEtA  ");
        assert_eq!(
            state
                .matching_documents()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["beta"]
        );
        state.search_results(stale, vec!["alpha".into()]);
        assert!(state.search.hits.is_none());
        let current = prepare(&mut state, "bEtA");
        state.search_results(current, vec!["alpha".into()]);
        assert_eq!(
            state
                .matching_documents()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta"]
        );
    }

    #[test]
    fn source_results_require_current_scope_generation_and_account_even_after_state_reset() {
        let mut state = State::default();
        state.library.workspace = Some("personal".into());
        let personal = prepare(&mut state, "needle");
        state.library.workspace = Some("work".into());
        let work = prepare(&mut state, "needle");
        state.search_results(personal, vec!["old-workspace".into()]);
        assert!(state.search.hits.is_none());
        state.library.trash = true;
        let trash = prepare(&mut state, "needle");
        state.search_results(work, vec!["normal-library".into()]);
        assert!(state.search.hits.is_none());
        state.invalidate_source_search();
        state.search_results(trash, vec!["old-index".into()]);
        assert!(state.search.hits.is_none());
        let before_reset = prepare(&mut state, "needle");
        state.search = SearchState::default();
        let current = prepare(&mut state, "needle");
        assert_ne!(before_reset.generation, current.generation);
        state.search_results(before_reset, vec!["old-request".into()]);
        assert!(state.search.hits.is_none());
        state.epoch.fetch_add(1, Ordering::SeqCst);
        state.search_results(current, vec!["old-account".into()]);
        assert!(state.search.hits.is_none());
    }

    fn finish_search(state: &mut State, cache: &Cache) {
        state.search.due = Some(Instant::now());
        state.poll_source_search(cache.clone(), &mut Tx::default());
        // A new query receives its normal debounce once; advance only its due
        // timestamp, keeping this integration test independent of wall-clock waits.
        if state.search.due.is_some() {
            state.search.due = Some(Instant::now());
            state.poll_source_search(cache.clone(), &mut Tx::default());
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while state.search.hits.is_none() {
            crate::poll(state, 0.0, &mut Tx::default());
            assert!(
                Instant::now() < deadline,
                "source search worker did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn unchanged_query_refreshes_after_new_body_and_source_revision_invalidation() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache {
            api: "https://test.convex.site".into(),
            user: "preview".into(),
            root: Some(root.path().into()),
        };
        let mut state = State::default();
        crate::library_scene(&mut state);
        let document = Document {
            id: "file".into(),
            title: "Paper file".into(),
            source_key: "notes:file:1".into(),
            workspace_id: Some("personal".into()),
            updated_at: 1,
            ..Default::default()
        };
        state.library.documents = vec![document.clone()];
        state.reader = Default::default();
        state.reading = Default::default();
        cache
            .access(&|| true, |store| {
                store.upsert_documents(std::slice::from_ref(&document))?;
                store.save_source("file", &document.source_key, "The first body")?;
                Ok(())
            })
            .unwrap();
        state.search.edit = rune::TextEdit::new("quartz");
        finish_search(&mut state, &cache);
        assert!(state.matching_documents().next().is_none());

        cache
            .access(&|| true, |store| {
                store.save_source("file", &document.source_key, "Newly indexed quartz text")?;
                Ok(())
            })
            .unwrap();
        state.source_received(
            "file".into(),
            document.source_key.clone(),
            "Newly indexed quartz text".into(),
            &mut Tx::default(),
        );
        assert!(state.search.hits.is_none());
        assert!(
            state.search.due.is_some(),
            "same query is rescheduled when new content arrives"
        );
        finish_search(&mut state, &cache);
        assert_eq!(
            state
                .matching_documents()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["file"]
        );
        assert_eq!(state.search.edit.text, "quartz");

        // Processing progress with unchanged searchable metadata must not
        // discard an already accepted result and relaunch the same query.
        let accepted = state.search.request.clone();
        state
            .worker()
            .send(Event::LinkProgress(crate::client::LinkStatus {
                user_id: "preview".into(),
                document: Document {
                    updated_at: 2,
                    ..document.clone()
                },
                stage: "processing".into(),
                error: None,
            }));
        crate::poll(&mut state, 0.0, &mut Tx::default());
        assert_eq!(state.search.request, accepted);
        assert!(state.search.hits.as_ref().unwrap().contains("file"));

        let revised = Document {
            source_key: "notes:file:2".into(),
            updated_at: 3,
            ..document
        };
        cache
            .access(&|| true, |store| {
                store.upsert_documents(std::slice::from_ref(&revised))
            })
            .unwrap();
        state.library_received(vec![revised]);
        assert!(
            state.search.hits.is_none(),
            "old revision's hits are removed immediately"
        );
        finish_search(&mut state, &cache);
        assert!(state.matching_documents().next().is_none());
        assert_eq!(state.search.edit.text, "quartz");
    }
}
