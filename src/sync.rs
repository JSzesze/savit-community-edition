//! Bounded background synchronization. A failed manifest never implies deletion.
use crate::client::{
    self, ApiError, Document, ManifestPage, Presence, Session, Sources, Workspace,
};
use crate::store::Store;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

// Coordinates cache operations with logout. Never held during network work.
static CACHE_ACCESS: Mutex<()> = Mutex::new(());

#[derive(Clone)]
pub struct Cache {
    pub api: String,
    pub user: String,
    pub root: Option<PathBuf>,
}
impl Cache {
    pub(crate) fn local() -> Self {
        Self {
            api: String::new(),
            user: crate::store::LOCAL_LIBRARY_USER_ID.into(),
            root: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn local_at(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            ..Self::local()
        }
    }

    pub fn for_session(session: &Session) -> Result<Self, ApiError> {
        if session.api_base_url.is_empty() {
            return Err(ApiError::Unauthorized);
        }
        let user = session
            .user
            .id
            .clone()
            .filter(|id| !id.is_empty())
            .ok_or(ApiError::Unauthorized)?;
        Ok(Self {
            api: session.api_base_url.clone(),
            user,
            root: None,
        })
    }
    fn open(&self) -> Result<Store, String> {
        // Remote stores require an API origin. A local handle owns its own
        // directory and needs neither an account nor an endpoint.
        if self.is_local() {
            return Store::open_local(self.root.as_deref());
        }
        match &self.root {
            Some(root) => Store::open_at(root, &self.api, &self.user),
            None => Store::open(&self.api, &self.user),
        }
    }
    fn is_local(&self) -> bool {
        self.api.is_empty() && self.user == crate::store::LOCAL_LIBRARY_USER_ID
    }
    pub fn access<T>(
        &self,
        active: &impl Fn() -> bool,
        op: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<Option<T>, ApiError> {
        let _guard = CACHE_ACCESS
            .lock()
            .map_err(|_| ApiError::Other("Local library lock unavailable.".into()))?;
        if !active() {
            return Ok(None);
        }
        let mut store = self.open().map_err(ApiError::Other)?;
        op(&mut store).map(Some).map_err(ApiError::Other)
    }
    pub fn erase(&self) -> Result<(), ApiError> {
        if self.is_local() {
            return Err(ApiError::Other(
                "The library on this Mac is separate from the account cache.".into(),
            ));
        }
        let _guard = CACHE_ACCESS
            .lock()
            .map_err(|_| ApiError::Other("Local library lock unavailable.".into()))?;
        self.open().and_then(Store::erase).map_err(ApiError::Other)
    }
}

pub trait Remote: Sync {
    fn manifest(&self, cursor: Option<&str>) -> Result<ManifestPage, ApiError>;
    fn sources(&self, ids: &[String]) -> Result<Sources, ApiError>;
    fn presence(&self, ids: &[String]) -> Result<Presence, ApiError>;
    fn sidecars(&self, _: &[String]) -> Result<client::Sidecars, ApiError> {
        Err(ApiError::Other(
            "Sidecar synchronization is unavailable.".into(),
        ))
    }
}
pub struct HttpRemote(pub Session);
impl Remote for HttpRemote {
    fn sidecars(&self, ids: &[String]) -> Result<client::Sidecars, ApiError> {
        client::sidecars(&self.0, ids)
    }
    fn manifest(&self, cursor: Option<&str>) -> Result<ManifestPage, ApiError> {
        client::manifest(&self.0, cursor)
    }
    fn sources(&self, ids: &[String]) -> Result<Sources, ApiError> {
        client::sources(&self.0, ids)
    }
    fn presence(&self, ids: &[String]) -> Result<Presence, ApiError> {
        client::presence(&self.0, ids)
    }
}

pub enum Update {
    Originals(Vec<crate::originals::Snapshot>),
    Sidecar(client::Sidecar),
    Documents(Vec<Document>),
    Workspaces(Vec<Workspace>),
    Collections(Vec<crate::collections::Collection>),
    Source {
        id: String,
        key: String,
        content: String,
    },
    Unavailable {
        id: String,
        key: String,
        preview_only: bool,
    },
}

fn has_downloadable_source(key: &str) -> bool {
    !key.starts_with("document:") && !crate::x_bookmark_reader::is_x_bookmark(key)
}
#[derive(Default)]
pub struct Summary {
    pub downloaded: usize,
    pub pending: usize,
}

fn check_account(actual: &str, expected: &str) -> Result<(), ApiError> {
    if actual == expected {
        Ok(())
    } else {
        Err(ApiError::Unauthorized)
    }
}

pub(crate) fn source_results(
    results: impl IntoIterator<Item = Result<usize, ApiError>>,
) -> Result<usize, ApiError> {
    let mut downloaded = 0;
    let mut first_error = None;
    // Every worker has already joined. Never let a network failure hide another
    // in-flight request's known revocation or account mismatch.
    for result in results {
        match result {
            Ok(count) => downloaded += count,
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(error) if first_error.is_none() => first_error = Some(error),
            Err(_) => {}
        }
    }
    first_error.map_or(Ok(downloaded), Err)
}

/// A paginated walk plus explicit absence checks. Metadata commits per page so
/// additions survive an interruption, but deletion waits for a complete walk.
pub fn run(
    remote: &impl Remote,
    cache: &Cache,
    preferred: Option<&str>,
    active: &(impl Fn() -> bool + Sync),
    update: &(impl Fn(Update) + Sync),
) -> Result<Summary, ApiError> {
    if cache.is_local() {
        return Err(ApiError::Other("Sync requires a cloud account library.".into()));
    }
    let organization_revision = cache
        .access(active, |store| store.organization_revision())?
        .unwrap_or_default();
    let mut seen = HashSet::new();
    let mut cursors = HashSet::new();
    let mut cursor = None;
    loop {
        if !active() {
            return Ok(Summary::default());
        }
        let page = remote.manifest(cursor.as_deref())?;
        check_account(&page.user_id, &cache.user)?;
        if page.documents.len() > 80 {
            return Err(ApiError::Other("Unexpected library page size.".into()));
        }
        if let Some(workspaces) = page.workspaces {
            if workspaces.len() > 1000 {
                return Err(ApiError::Other("Unexpected workspace list size.".into()));
            }
            if cache.access(active, |store| {
                if store.organization_revision()? == organization_revision {
                    store.save_workspaces(&workspaces)
                } else {
                    Ok(false)
                }
            })? == Some(true)
            {
                update(Update::Workspaces(workspaces));
            }
        }
        if let Some(collections) = page.collections {
            if collections.len() > 1000 {
                return Err(ApiError::Other("Unexpected collection list size.".into()));
            }
            if cache.access(active, |store| {
                if store.organization_revision()? == organization_revision {
                    store.save_collections(&collections)
                } else {
                    Ok(false)
                }
            })? == Some(true)
            {
                update(Update::Collections(collections));
            }
        }
        for document in &page.documents {
            seen.insert(document.id.clone());
        }
        if let Some(documents) = cache
            .access(active, |store| {
                if store.merge_documents(&page.documents)? {
                    store.load_documents().map(Some)
                } else {
                    Ok(None)
                }
            })?
            .flatten()
        {
            update(Update::Documents(documents));
        }
        if page.is_done {
            break;
        }
        let next = page
            .cursor
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(|| {
                ApiError::Other("Incomplete library response. Your saved files were kept.".into())
            })?;
        if !cursors.insert(next.clone()) {
            return Err(ApiError::Other(
                "Repeated library cursor. Your saved files were kept.".into(),
            ));
        }
        cursor = Some(next);
    }
    // Pagination can race additions/deletions. Never trust absence from the
    // manifest alone: confirm every candidate against the current owner.
    let missing = cache
        .access(active, |store| store.missing_ids(&seen))?
        .unwrap_or_default();
    let mut removed = Vec::new();
    for batch in missing.chunks(100) {
        if !active() {
            return Ok(Summary::default());
        }
        let presence = remote.presence(batch)?;
        check_account(&presence.user_id, &cache.user)?;
        if presence.present_ids.iter().any(|id| !batch.contains(id)) {
            return Err(ApiError::Other(
                "Unexpected library membership response.".into(),
            ));
        }
        let present: HashSet<_> = presence.present_ids.into_iter().collect();
        removed.extend(batch.iter().filter(|id| !present.contains(*id)).cloned());
    }
    if !removed.is_empty()
        && let Some(documents) = cache.access(active, |store| {
            store.remove_confirmed(&removed)?;
            store.load_documents()
        })?
    {
        update(Update::Documents(documents));
    }

    crate::sidecars::sync(remote, cache, preferred, active, update)?;
    let mut pending = cache
        .access(active, |store| store.pending_sources())?
        .unwrap_or_default();
    // A document without a source association cannot have body text yet.
    // Its sourceKey changes when ingestion attaches that source, so there is
    // no reason to poll permanent empty placeholders every minute.
    pending.retain(|document| has_downloadable_source(&document.source_key));
    pending.sort_by_key(|doc| preferred != Some(doc.id.as_str()));
    let queue = Mutex::new(VecDeque::from(pending));
    let stopped = AtomicBool::new(false);
    let results = std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..3 {
            workers.push(scope.spawn(|| -> Result<usize, ApiError> {
                let mut downloaded = 0;
                while active() && !stopped.load(Ordering::Relaxed) {
                    let batch: Vec<_> = {
                        let mut queue = queue.lock().unwrap();
                        (0..4).filter_map(|_| queue.pop_front()).collect()
                    };
                    if batch.is_empty() {
                        break;
                    }
                    let ids = batch.iter().map(|doc| doc.id.clone()).collect::<Vec<_>>();
                    let response = match remote.sources(&ids) {
                        Ok(response) => response,
                        Err(error) => {
                            stopped.store(true, Ordering::Relaxed);
                            return Err(error);
                        }
                    };
                    if let Err(error) = check_account(&response.user_id, &cache.user) {
                        stopped.store(true, Ordering::Relaxed);
                        return Err(error);
                    }
                    if response.sources.len() > batch.len() {
                        return Err(ApiError::Other("Unexpected source batch size.".into()));
                    }
                    let mut delivered = HashSet::new();
                    for source in response.sources {
                        let expected = batch
                            .iter()
                            .find(|doc| doc.id == source.id)
                            .ok_or_else(|| ApiError::Other("Unexpected source document.".into()))?;
                        if !delivered.insert(source.id.clone()) {
                            return Err(ApiError::Other("Duplicate source document.".into()));
                        }
                        if source.source_key != expected.source_key {
                            continue;
                        }
                        if !source.ready {
                            update(Update::Unavailable {
                                id: source.id,
                                key: source.source_key,
                                preview_only: source.preview_only,
                            });
                            continue;
                        }
                        let Some(content) = source.content else {
                            continue;
                        };
                        if cache.access(active, |store| {
                            store.save_source(&source.id, &source.source_key, &content)
                        })? == Some(true)
                        {
                            update(Update::Source {
                                id: source.id,
                                key: source.source_key,
                                content,
                            });
                            downloaded += 1;
                        }
                    }
                }
                Ok(downloaded)
            }));
        }
        workers
            .into_iter()
            .map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    Err(ApiError::Other(
                        "Source sync worker stopped. Retry to continue.".into(),
                    ))
                })
            })
            .collect::<Vec<_>>()
    });
    let downloaded = source_results(results)?;
    let pending = cache
        .access(active, |store| {
            store.pending_sources().map(|docs| {
                docs.into_iter()
                    .filter(|d| has_downloadable_source(&d.source_key))
                    .count()
            })
        })?
        .unwrap_or_default();
    Ok(Summary {
        downloaded,
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Source;
    use std::sync::{Barrier, atomic::AtomicUsize};
    #[test]
    fn older_manifest_cannot_overwrite_an_acknowledged_organization_catalog() {
        struct Racing {
            cache: Cache,
        }
        impl Remote for Racing {
            fn manifest(&self, _: Option<&str>) -> Result<ManifestPage, ApiError> {
                self.cache.access(&|| true, |store| {
                    store.advance_organization_revision()?;
                    store.save_workspaces(&[Workspace {
                        id: "work".into(),
                        name: "Acknowledged name".into(),
                        is_default: true,
                        ..Default::default()
                    }])?;
                    Ok(())
                })?;
                Ok(ManifestPage {
                    user_id: "owner".into(),
                    workspaces: Some(vec![Workspace {
                        id: "work".into(),
                        name: "Stale name".into(),
                        is_default: true,
                        ..Default::default()
                    }]),
                    collections: None,
                    documents: Vec::new(),
                    is_done: true,
                    cursor: None,
                })
            }
            fn sources(&self, _: &[String]) -> Result<Sources, ApiError> {
                panic!("empty library has no source requests")
            }
            fn presence(&self, _: &[String]) -> Result<Presence, ApiError> {
                panic!("empty library has no presence requests")
            }
        }
        let root = tempfile::tempdir().unwrap();
        let cache = Cache {
            api: "https://example.convex.site".into(),
            user: "owner".into(),
            root: Some(root.path().to_owned()),
        };
        let updates = Mutex::new(Vec::new());
        run(
            &Racing {
                cache: cache.clone(),
            },
            &cache,
            None,
            &|| true,
            &|update| updates.lock().unwrap().push(update),
        )
        .unwrap();
        let names = cache
            .access(&|| true, |store| store.load_workspaces())
            .unwrap()
            .unwrap();
        assert_eq!(names[0].name, "Acknowledged name");
        assert!(
            !updates
                .lock()
                .unwrap()
                .iter()
                .any(|update| matches!(update, Update::Workspaces(_)))
        );
    }
    struct Fake {
        fail_page: bool,
        fail_presence: bool,
        preview_only: bool,
        source_calls: AtomicUsize,
    }
    impl Remote for Fake {
        fn manifest(&self, cursor: Option<&str>) -> Result<ManifestPage, ApiError> {
            if self.fail_page && cursor.is_some() {
                return Err(ApiError::Network);
            }
            Ok(ManifestPage {
                collections: None,
                user_id: "owner".into(),
                workspaces: cursor.is_none().then(|| {
                    vec![Workspace {
                        id: "work".into(),
                        name: "Work".into(),
                        is_default: true,
                        ..Default::default()
                    }]
                }),
                documents: if cursor.is_none() {
                    vec![document("new")]
                } else {
                    vec![]
                },
                is_done: !self.fail_page,
                cursor: self.fail_page.then(|| "next".into()),
            })
        }
        fn sources(&self, ids: &[String]) -> Result<Sources, ApiError> {
            self.source_calls.fetch_add(1, Ordering::Relaxed);
            Ok(Sources {
                user_id: "owner".into(),
                sources: ids
                    .iter()
                    .map(|id| Source {
                        id: id.clone(),
                        source_key: "v1".into(),
                        content: Some("# Source\n\nSaved article".into()),
                        ready: !self.preview_only,
                        preview_only: self.preview_only,
                        x_preview: None,
                    })
                    .collect(),
            })
        }
        fn presence(&self, _: &[String]) -> Result<Presence, ApiError> {
            if self.fail_presence {
                Err(ApiError::Network)
            } else {
                Ok(Presence {
                    user_id: "owner".into(),
                    present_ids: vec![],
                })
            }
        }
    }
    fn document(id: &str) -> Document {
        Document {
            id: id.into(),
            title: id.into(),
            source_key: "v1".into(),
            ..Default::default()
        }
    }
    fn cache(root: &std::path::Path) -> Cache {
        Cache {
            api: "https://test.convex.site".into(),
            user: "owner".into(),
            root: Some(root.into()),
        }
    }
    #[test]
    fn interrupted_manifest_or_presence_never_removes_existing_sources() {
        for (fail_page, fail_presence) in [(true, false), (false, true)] {
            let directory = tempfile::tempdir().unwrap();
            let cache = cache(directory.path());
            cache
                .access(&|| true, |store| {
                    store.upsert_documents(&[document("saved")])?;
                    store.save_source("saved", "v1", "keep me")?;
                    Ok(())
                })
                .unwrap();
            let remote = Fake {
                fail_page,
                fail_presence,
                preview_only: false,
                source_calls: AtomicUsize::new(0),
            };
            assert!(run(&remote, &cache, None, &|| true, &|_| {}).is_err());
            assert_eq!(
                cache
                    .access(&|| true, |s| s.read_source("saved"))
                    .unwrap()
                    .flatten()
                    .as_deref(),
                Some("keep me")
            );
        }
    }
    #[test]
    fn repeated_sync_downloads_immutable_sources_once_and_reconciles_confirmed_deletions() {
        let directory = tempfile::tempdir().unwrap();
        let cache = cache(directory.path());
        cache
            .access(&|| true, |s| s.upsert_documents(&[document("removed")]))
            .unwrap();
        let remote = Fake {
            fail_page: false,
            fail_presence: false,
            preview_only: false,
            source_calls: AtomicUsize::new(0),
        };
        let snapshots = AtomicUsize::new(0);
        let workspaces = AtomicUsize::new(0);
        let collect = |update| match update {
            Update::Originals(_) => {}
            Update::Sidecar(_) => {}
            Update::Documents(_) => {
                snapshots.fetch_add(1, Ordering::Relaxed);
            }
            Update::Workspaces(_) => {
                workspaces.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        };
        let first = run(&remote, &cache, Some("new"), &|| true, &collect).unwrap();
        assert_eq!(first.downloaded, 1);
        assert_eq!(snapshots.swap(0, Ordering::Relaxed), 2);
        assert_eq!(workspaces.swap(0, Ordering::Relaxed), 1);
        assert_eq!(
            cache
                .access(&|| true, |s| s.load_workspaces())
                .unwrap()
                .unwrap()[0]
                .name,
            "Work"
        );
        let second = run(&remote, &cache, None, &|| true, &collect).unwrap();
        assert_eq!(second.downloaded, 0);
        assert_eq!(snapshots.load(Ordering::Relaxed), 0);
        assert_eq!(workspaces.load(Ordering::Relaxed), 0);
        assert_eq!(remote.source_calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            cache
                .access(&|| true, |s| s.load_documents())
                .unwrap()
                .unwrap()
                .len(),
            1
        );
    }

    struct Paged {
        pages: Vec<Vec<Document>>,
        fail_at: Option<usize>,
    }
    impl Remote for Paged {
        fn manifest(&self, cursor: Option<&str>) -> Result<ManifestPage, ApiError> {
            let page = cursor
                .map(|value| value.parse::<usize>().unwrap())
                .unwrap_or(0);
            if self.fail_at == Some(page) {
                return Err(ApiError::Network);
            }
            Ok(ManifestPage {
                collections: None,
                user_id: "owner".into(),
                documents: self.pages[page].clone(),
                workspaces: None,
                is_done: page + 1 == self.pages.len(),
                cursor: Some((page + 1).to_string()),
            })
        }
        fn sources(&self, _: &[String]) -> Result<Sources, ApiError> {
            panic!("Placeholder documents do not request source bodies")
        }
        fn presence(&self, ids: &[String]) -> Result<Presence, ApiError> {
            Ok(Presence {
                user_id: "owner".into(),
                present_ids: ids.to_vec(),
            })
        }
    }
    fn placeholder(id: &str) -> Document {
        Document {
            source_key: format!("document:{id}"),
            ..document(id)
        }
    }

    #[test]
    fn multi_page_sync_publishes_only_changed_pages_and_retains_partial_progress_on_failure() {
        for fail_at in [None, Some(2)] {
            let directory = tempfile::tempdir().unwrap();
            let cache = cache(directory.path());
            cache
                .access(&|| true, |store| {
                    store.upsert_documents(&[
                        placeholder("same-first"),
                        placeholder("same-last"),
                        placeholder("kept"),
                    ])
                })
                .unwrap();
            let remote = Paged {
                pages: vec![
                    vec![placeholder("same-first")],
                    vec![placeholder("added")],
                    vec![placeholder("same-last")],
                ],
                fail_at,
            };
            let snapshots = Mutex::new(Vec::new());
            let result = run(&remote, &cache, None, &|| true, &|update| {
                if let Update::Documents(documents) = update {
                    snapshots
                        .lock()
                        .unwrap()
                        .push(documents.into_iter().map(|d| d.id).collect::<HashSet<_>>());
                }
            });
            assert_eq!(result.is_err(), fail_at.is_some());
            let snapshots = snapshots.lock().unwrap();
            assert_eq!(
                snapshots.len(),
                1,
                "unchanged pages and empty removals must not reload the library"
            );
            assert_eq!(
                snapshots[0],
                HashSet::from([
                    "same-first".into(),
                    "same-last".into(),
                    "kept".into(),
                    "added".into()
                ])
            );
            let persisted = cache
                .access(&|| true, |store| store.load_documents())
                .unwrap()
                .unwrap();
            assert_eq!(persisted.len(), 4);
            assert!(persisted.iter().any(|d| d.id == "added"));
        }
    }

    #[test]
    #[ignore = "manual sync scaling diagnostic; no network, credentials, or normal cache"]
    fn manifest_scaling_diagnostic() {
        let directory = tempfile::tempdir().unwrap();
        let cache = cache(directory.path());
        let documents: Vec<_> = (0..1000)
            .map(|i| placeholder(&format!("doc-{i:04}")))
            .collect();
        let mut remote = Paged {
            pages: documents.chunks(80).map(<[Document]>::to_vec).collect(),
            fail_at: None,
        };
        for phase in ["cold", "unchanged", "one-page-edit"] {
            if phase == "one-page-edit" {
                remote.pages[1][0].title = "Updated source title".into();
                remote.pages[1][0].updated_at = 1;
            }
            let snapshots = AtomicUsize::new(0);
            let rows = AtomicUsize::new(0);
            let started = std::time::Instant::now();
            run(&remote, &cache, None, &|| true, &|update| {
                if let Update::Documents(documents) = update {
                    snapshots.fetch_add(1, Ordering::Relaxed);
                    rows.fetch_add(documents.len(), Ordering::Relaxed);
                }
            })
            .unwrap();
            let snapshots = snapshots.load(Ordering::Relaxed);
            eprintln!(
                "{phase}: {} ms, {snapshots} snapshots, {} document rows emitted",
                started.elapsed().as_millis(),
                rows.load(Ordering::Relaxed)
            );
            assert_eq!(
                snapshots,
                match phase {
                    "cold" => remote.pages.len(),
                    "unchanged" => 0,
                    _ => 1,
                }
            );
        }
    }

    #[test]
    fn known_unauthorized_wins_over_network_errors_in_either_join_order() {
        for reversed in [false, true] {
            let mut results = vec![
                Err(ApiError::Network),
                Ok(2),
                Err(ApiError::Unauthorized),
                Err(ApiError::Other("temporary".into())),
            ];
            if reversed {
                results.reverse();
            }
            assert!(matches!(
                source_results(results),
                Err(ApiError::Unauthorized)
            ));
        }
        assert_eq!(source_results([Ok(2), Ok(3)]).ok(), Some(5));
    }

    #[test]
    fn rejected_preview_reports_availability_without_creating_a_markdown_receipt() {
        let directory = tempfile::tempdir().unwrap();
        let cache = cache(directory.path());
        let remote = Fake {
            fail_page: false,
            fail_presence: false,
            preview_only: true,
            source_calls: AtomicUsize::new(0),
        };
        let notices = Mutex::new(Vec::new());
        let summary = run(&remote, &cache, None, &|| true, &|update| {
            if let Update::Unavailable {
                id,
                key,
                preview_only,
            } = update
            {
                notices.lock().unwrap().push((id, key, preview_only));
            }
        })
        .unwrap();
        assert_eq!(summary.downloaded, 0);
        assert_eq!(summary.pending, 1);
        assert_eq!(
            *notices.lock().unwrap(),
            vec![("new".into(), "v1".into(), true)]
        );
        assert!(
            cache
                .access(&|| true, |store| store.read_source("new"))
                .unwrap()
                .flatten()
                .is_none()
        );
    }

    struct MixedFailures {
        started: Barrier,
        calls: AtomicUsize,
        account_mismatch: bool,
    }
    impl Remote for MixedFailures {
        fn manifest(&self, _: Option<&str>) -> Result<ManifestPage, ApiError> {
            Ok(ManifestPage {
                collections: None,
                user_id: "owner".into(),
                workspaces: None,
                documents: (0..12)
                    .map(|i| document(&format!("document-{i:02}")))
                    .collect(),
                is_done: true,
                cursor: None,
            })
        }
        fn sources(&self, _: &[String]) -> Result<Sources, ApiError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            // All three requests must be in flight before any error returns;
            // otherwise stopping after the first Network result could prevent
            // the Unauthorized request from ever running and hide the regression.
            self.started.wait();
            match call {
                0 => Err(ApiError::Network),
                1 if self.account_mismatch => Ok(Sources {
                    user_id: "different-account".into(),
                    sources: vec![],
                }),
                1 => Err(ApiError::Unauthorized),
                _ => Err(ApiError::Other("temporary server failure".into())),
            }
        }
        fn presence(&self, _: &[String]) -> Result<Presence, ApiError> {
            panic!("The empty local store has no deletion candidates")
        }
    }

    #[test]
    fn concurrent_network_error_cannot_mask_revocation_or_account_mismatch() {
        for account_mismatch in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let cache = cache(directory.path());
            let remote = MixedFailures {
                started: Barrier::new(3),
                calls: AtomicUsize::new(0),
                account_mismatch,
            };
            assert!(matches!(
                run(&remote, &cache, None, &|| true, &|_| {}),
                Err(ApiError::Unauthorized)
            ));
            assert_eq!(remote.calls.load(Ordering::SeqCst), 3);
            assert_eq!(
                cache
                    .access(&|| true, |store| store.pending_sources())
                    .unwrap()
                    .unwrap()
                    .len(),
                12
            );
        }
    }
}
