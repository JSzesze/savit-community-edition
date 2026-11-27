//! The local library's document consistency rules, independent of UI effects and I/O.
//! Snapshots may race acknowledged edits, imports, and optimistic Trash changes.
use crate::{
    client::{Document, Workspace},
    library_filter::LibraryFilter,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, atomic::AtomicU64};

#[derive(Default)]
pub(crate) struct LibraryState {
    pub trash: bool,
    pub visible_icons: HashSet<String>,
    pub calendar_day: i64,
    pub documents: Vec<Document>,
    pub workspaces: Vec<Workspace>,
    pub collections: Vec<crate::collections::Collection>,
    pub collection: Option<String>,
    pub filter: Option<LibraryFilter>,
    pub workspace: Option<String>,
    pub workspace_open: bool,
    pub workspace_changed: bool,
    pub workspace_epoch: Arc<AtomicU64>,
    pub workspace_saves: WorkspaceSaves,
    pub scroll: Rc<Cell<[f32; 2]>>,
    pub pending_list_focus: Option<String>,
    deferred_operations: HashMap<String, Document>,
}

#[derive(Default)]
pub(crate) struct WorkspaceSaves(pub Vec<std::thread::JoinHandle<()>>);
impl Drop for WorkspaceSaves {
    fn drop(&mut self) {
        for save in self.0.drain(..) {
            let _ = save.join();
        }
    }
}

/// Facts needed by reader reconciliation after committing a library snapshot.
/// Building the source index once avoids scanning the library for every cached body.
pub(crate) struct Reconciliation {
    pub selected_changed: bool,
    pub selected_visible: bool,
    pub sources: HashMap<String, String>,
}

/// Precomputed counts for a workspace picker; unassigned documents count toward All.
#[derive(Default)]
pub(crate) struct WorkspaceCounts<'a> {
    all: usize,
    by_workspace: HashMap<&'a str, usize>,
}
impl WorkspaceCounts<'_> {
    pub fn count(&self, workspace: Option<&str>) -> usize {
        workspace.map_or(self.all, |id| {
            self.by_workspace.get(id).copied().unwrap_or(0)
        })
    }
}
impl Reconciliation {
    pub fn contains_source(&self, id: &str, key: &str) -> bool {
        self.sources.get(id).is_some_and(|current| current == key)
    }
    pub fn source_markers(&self) -> HashSet<String> {
        self.sources
            .iter()
            .map(|(id, key)| format!("{id}:{key}"))
            .collect()
    }
}

impl LibraryState {
    pub fn clear_documents(&mut self) {
        self.documents.clear();
        self.deferred_operations.clear();
    }

    pub fn document(&self, id: &str) -> Option<&Document> {
        self.documents.iter().find(|document| document.id == id)
    }

    pub fn in_workspace(&self, document: &Document) -> bool {
        self.workspace
            .as_ref()
            .is_none_or(|id| document.workspace_id.as_ref() == Some(id))
    }

    pub fn visible(&self, document: &Document) -> bool {
        document.trashed_at.is_some() == self.trash
            && (self.trash
                || (self.in_workspace(document)
                    && self.filter.is_none_or(|filter| filter.matches(document))
                    && self
                        .active_collection()
                        .is_none_or(|c| c.includes(document))))
    }

    pub fn filter_documents(&self, filter: LibraryFilter) -> impl Iterator<Item = &Document> {
        self.documents
            .iter()
            .filter(move |document| self.matches_filter(filter, document))
    }

    pub(crate) fn filter_counts(&self) -> [usize; LibraryFilter::ALL.len()] {
        let mut counts = [0; LibraryFilter::ALL.len()];
        for document in self.documents.iter().filter(|document| {
            document.trashed_at.is_none() && self.in_workspace(document)
        }) {
            let kind = document.document_type().kind;
            if let Some(index) = LibraryFilter::ALL.iter().position(|filter| filter.matches_kind(kind)) {
                counts[index] += 1;
            }
        }
        counts
    }

    pub fn matches_filter(&self, filter: LibraryFilter, document: &Document) -> bool {
        document.trashed_at.is_none() && self.in_workspace(document) && filter.matches(document)
    }

    pub fn active_folder_id(&self) -> Option<&str> {
        if self.trash {
            return None;
        }
        self.filter.map(|filter| filter.id).or_else(|| {
            self.active_collection()
                .map(|collection| collection.id.as_str())
        })
    }

    pub fn active_collection(&self) -> Option<&crate::collections::Collection> {
        self.collection
            .as_ref()
            .and_then(|id| self.collections.iter().find(|c| &c.id == id))
    }

    pub fn scoped_collections(&self) -> Vec<&crate::collections::Collection> {
        let mut collections: Vec<_> = self
            .collections
            .iter()
            .filter(|c| {
                self.workspace
                    .as_ref()
                    .is_none_or(|id| id == &c.workspace_id)
            })
            .collect();
        collections.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id.as_str()));
        collections
    }

    pub fn scope(&self) -> String {
        let workspace = crate::reading::scope(self.workspace.as_deref());
        if !self.trash
            && let Some(filter) = self.filter
        {
            return format!("{workspace}/filter:{}", filter.id);
        }
        self.collection
            .as_ref()
            .filter(|_| !self.trash)
            .map_or(workspace.clone(), |id| {
                format!("{workspace}/collection:{id}")
            })
    }

    pub fn visible_documents(&self) -> impl Iterator<Item = &Document> {
        self.documents
            .iter()
            .filter(|document| self.visible(document))
    }

    pub fn workspace_counts(&self) -> WorkspaceCounts<'_> {
        let mut counts = WorkspaceCounts::default();
        for document in self.documents.iter().filter(|d| d.trashed_at.is_none()) {
            counts.all += 1;
            if let Some(workspace) = document.workspace_id.as_deref() {
                *counts.by_workspace.entry(workspace).or_default() += 1;
            }
        }
        counts
    }

    /// A complete local snapshot is authoritative for membership, except for
    /// explicit in-flight imports and optimistic operations awaiting a reply.
    /// An older snapshot may never overwrite an acknowledged newer version.
    pub fn reconcile_documents<'a>(
        &mut self,
        snapshot: Vec<Document>,
        retained_imports: impl IntoIterator<Item = &'a Document>,
        pending_ids: impl IntoIterator<Item = &'a str>,
        selected: Option<&str>,
    ) -> Reconciliation {
        let old_selected = selected.and_then(|id| self.document(id)).map(presentation);
        let pending: HashSet<_> = pending_ids.into_iter().collect();
        self.deferred_operations
            .retain(|id, _| pending.contains(id.as_str()));
        let existing: HashMap<_, _> = self
            .documents
            .iter()
            .map(|document| (document.id.as_str(), document))
            .collect();
        let mut documents: HashMap<String, Document> = HashMap::with_capacity(snapshot.len());
        for mut document in snapshot {
            if pending.contains(document.id.as_str()) {
                let deferred = self
                    .deferred_operations
                    .entry(document.id.clone())
                    .or_insert_with(|| document.clone());
                if deferred.updated_at < document.updated_at {
                    *deferred = document.clone();
                }
            }
            if let Some(current) = existing.get(document.id.as_str())
                && (pending.contains(document.id.as_str())
                    || current.updated_at > document.updated_at)
            {
                document = (*current).clone();
            }
            match documents.entry(document.id.clone()) {
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    if entry.get().updated_at <= document.updated_at {
                        entry.insert(document);
                    }
                }
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(document);
                }
            }
        }
        for import in retained_imports {
            documents.entry(import.id.clone()).or_insert_with(|| {
                existing
                    .get(import.id.as_str())
                    .filter(|current| {
                        pending.contains(import.id.as_str())
                            || current.updated_at > import.updated_at
                    })
                    .map_or_else(|| import.clone(), |current| (*current).clone())
            });
        }
        for id in pending {
            if let Some(current) = existing.get(id) {
                documents
                    .entry(id.to_owned())
                    .or_insert_with(|| (*current).clone());
            }
        }
        self.documents = documents.into_values().collect();
        self.sort_documents();
        let next_selected = selected.and_then(|id| self.document(id));
        Reconciliation {
            selected_changed: old_selected != next_selected.map(presentation),
            selected_visible: next_selected.is_some_and(|document| self.visible(document)),
            sources: self
                .documents
                .iter()
                .map(|document| (document.id.clone(), document.source_key.clone()))
                .collect(),
        }
    }

    /// New captures may add membership; an older reply must not replace newer metadata.
    pub fn insert_document(&mut self, document: Document) {
        if let Some(current) = self.documents.iter_mut().find(|d| d.id == document.id) {
            if current.updated_at <= document.updated_at {
                *current = document;
            }
        } else {
            self.documents.push(document);
        }
        self.sort_documents();
    }

    /// A metadata acknowledgement cannot resurrect a document removed by sync.
    pub fn update_document(&mut self, mut document: Document) -> bool {
        if let Some(current) = self.documents.iter_mut().find(|d| d.id == document.id)
            && current.updated_at <= document.updated_at
        {
            let order_changed = current.created_at != document.created_at;
            preserve_local_link_cover(current, &mut document);
            *current = document;
            if order_changed {
                self.sort_documents();
            }
            true
        } else {
            false
        }
    }

    /// Optimistic edits and rollback intentionally retain the server version.
    pub fn replace_document(&mut self, mut document: Document) -> bool {
        if let Some(current) = self.documents.iter_mut().find(|d| d.id == document.id) {
            let order_changed = current.created_at != document.created_at;
            preserve_local_link_cover(current, &mut document);
            *current = document;
            if order_changed {
                self.sort_documents();
            }
            true
        } else {
            false
        }
    }

    /// Finish one optimistic operation using the latest server metadata observed
    /// while it was pending. A later unchanged sync need not resend that snapshot.
    /// Intermediate Undo acknowledgements leave this deferred version in place.
    pub fn resolve_operation(&mut self, document: Document) -> Document {
        match self.deferred_operations.remove(&document.id) {
            Some(deferred) if deferred.updated_at > document.updated_at => deferred,
            _ => document,
        }
    }

    fn sort_documents(&mut self) {
        self.documents
            .sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    }
}

fn preserve_local_link_cover(current: &Document, document: &mut Document) {
    // Local artwork only fills an empty cover. A metadata edit or Trash
    // acknowledgement can include a snapshot from before that enrichment.
    if document.sidecar_revision == "local"
        && document.is_saved_link() && current.source_key == document.source_key
        && current.source_url == document.source_url
    {
        if document.thumbnail_url.is_none() {
            document.thumbnail_url.clone_from(&current.thumbnail_url);
        }
        if document.link_description.is_none() {
            document.link_description.clone_from(&current.link_description);
        }
    }
}

fn presentation(document: &Document) -> (String, Option<String>) {
    (document.source_key.clone(), document.thumbnail_url.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(id: &str, version: i64) -> Document {
        Document {
            id: id.into(),
            title: format!("Version {version}"),
            updated_at: version,
            created_at: 1,
            source_key: format!("source:{version}"),
            workspace_id: Some("personal".into()),
            ..Default::default()
        }
    }

    #[test]
    fn snapshots_keep_newer_edits_and_pending_trash_without_hiding_real_removals() {
        let mut trashed = document("pending", 2);
        trashed.trashed_at = Some(2);
        let mut library = LibraryState {
            documents: vec![document("edited", 3), trashed, document("removed", 1)],
            ..Default::default()
        };
        let result = library.reconcile_documents(
            vec![document("edited", 1), document("pending", 9)],
            [],
            ["pending"],
            Some("pending"),
        );
        assert_eq!(library.document("edited").unwrap().updated_at, 3);
        assert_eq!(library.document("pending").unwrap().trashed_at, Some(2));
        assert!(library.document("removed").is_none());
        assert!(!result.selected_changed);
        assert!(!result.selected_visible);
        assert!(result.contains_source("edited", "source:3"));
        assert!(!result.contains_source("edited", "source:1"));
    }

    #[test]
    fn imports_and_pending_operations_survive_missing_snapshot_rows_only_while_retained() {
        let import = document("import", 1);
        let mut library = LibraryState {
            documents: vec![document("pending", 2)],
            ..Default::default()
        };
        library.reconcile_documents(vec![], [&import], ["pending"], None);
        assert!(library.document("import").is_some());
        assert!(library.document("pending").is_some());
        library.reconcile_documents(vec![], [], [], Some("import"));
        assert!(library.documents.is_empty());
    }

    #[test]
    fn source_and_cover_changes_are_reported_without_treating_title_edits_as_reflow() {
        let mut library = LibraryState::default();
        library.insert_document(document("selected", 1));
        let mut edited = document("selected", 1);
        edited.title = "Renamed".into();
        edited.updated_at = 2;
        let change = library.reconcile_documents(vec![edited.clone()], [], [], Some("selected"));
        assert!(!change.selected_changed);
        assert!(change.selected_visible);
        edited.thumbnail_url = Some("https://example.com/cover.png".into());
        let change = library.reconcile_documents(vec![edited.clone()], [], [], Some("selected"));
        assert!(change.selected_changed);
        edited.source_key = "source:next".into();
        let change = library.reconcile_documents(vec![edited], [], [], Some("selected"));
        assert!(change.selected_changed);
        assert!(change.source_markers().contains("selected:source:next"));
        let change = library.reconcile_documents(vec![], [], [], Some("selected"));
        assert!(change.selected_changed);
        assert!(!change.selected_visible);
    }

    #[test]
    fn writes_are_ordered_version_aware_and_distinguish_insert_update_and_rollback() {
        let mut library = LibraryState::default();
        library.insert_document(document("b", 3));
        library.insert_document(document("a", 1));
        let mut newest = document("newest", 1);
        newest.created_at = 2;
        library.insert_document(newest);
        library.insert_document(document("b", 1));
        assert_eq!(library.document("b").unwrap().updated_at, 3);
        assert!(!library.update_document(document("missing", 5)));
        assert!(!library.update_document(document("b", 2)));
        assert!(library.update_document(document("b", 4)));
        assert!(library.replace_document(document("b", 1)));
        assert_eq!(library.document("b").unwrap().updated_at, 1);
        assert_eq!(
            library
                .documents
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["newest", "a", "b"]
        );

        // Existing presentation order stays stable for metadata/optimistic edits,
        // including fixtures or legacy snapshots with tied creation timestamps.
        library.documents = ["one", "two", "three", "four"]
            .map(|id| document(id, 1))
            .to_vec();
        assert!(library.update_document(document("two", 2)));
        let mut optimistic = document("two", 2);
        optimistic.trashed_at = Some(2);
        assert!(library.replace_document(optimistic.clone()));
        assert_eq!(
            library
                .documents
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["one", "two", "three", "four"]
        );
        optimistic.created_at = 3;
        assert!(library.replace_document(optimistic));
        assert_eq!(library.documents[0].id, "two");
    }

    #[test]
    fn workspace_filtering_and_account_trash_share_one_membership_rule() {
        let mut personal = document("personal", 1);
        let mut other = document("other", 1);
        other.workspace_id = Some("work".into());
        personal.trashed_at = Some(1);
        let mut library = LibraryState {
            documents: vec![personal, other],
            workspace: Some("personal".into()),
            ..Default::default()
        };
        assert_eq!(library.visible_documents().count(), 0);
        library.workspace = None;
        assert_eq!(library.visible_documents().next().unwrap().id, "other");
        library.workspace = Some("work".into());
        library.trash = true;
        assert_eq!(library.visible_documents().next().unwrap().id, "personal");
    }

    #[test]
    fn workspace_counts_include_unassigned_documents_only_in_all_and_exclude_trash() {
        let mut unassigned = document("unassigned", 1);
        unassigned.workspace_id = None;
        let mut trashed = document("trashed", 1);
        trashed.trashed_at = Some(1);
        let library = LibraryState {
            documents: vec![document("personal", 1), unassigned, trashed],
            ..Default::default()
        };
        let counts = library.workspace_counts();
        assert_eq!(counts.count(None), 2);
        assert_eq!(counts.count(Some("personal")), 1);
        assert_eq!(counts.count(Some("missing")), 0);
    }

    #[test]
    fn pending_operations_resolve_to_newest_server_metadata_after_ack_or_rollback() {
        for completion_version in [1, 3, 7] {
            let mut optimistic = document("pending", 1);
            optimistic.trashed_at = Some(1);
            let mut library = LibraryState::default();
            library.insert_document(optimistic);
            library.reconcile_documents(vec![document("pending", 5)], [], ["pending"], None);
            // Later, older pages must not replace the newest deferred metadata.
            library.reconcile_documents(vec![document("pending", 4)], [], ["pending"], None);
            assert_eq!(library.document("pending").unwrap().updated_at, 1);
            assert_eq!(library.document("pending").unwrap().trashed_at, Some(1));
            let resolved = library.resolve_operation(document("pending", completion_version));
            assert_eq!(resolved.updated_at, completion_version.max(5));
            assert!(library.deferred_operations.is_empty());
        }
    }

    #[test]
    fn deferred_metadata_survives_missing_pending_rows_and_clears_with_operation_or_account() {
        let mut library = LibraryState::default();
        library.insert_document(document("pending", 1));
        library.reconcile_documents(vec![document("pending", 5)], [], ["pending"], None);
        library.reconcile_documents(vec![], [], ["pending"], None);
        assert_eq!(
            library.resolve_operation(document("pending", 2)).updated_at,
            5
        );
        library.reconcile_documents(vec![document("pending", 7)], [], ["pending"], None);
        library.reconcile_documents(vec![document("pending", 7)], [], [], None);
        assert!(library.deferred_operations.is_empty());
        library.reconcile_documents(vec![document("pending", 9)], [], ["pending"], None);
        library.clear_documents();
        assert!(library.documents.is_empty());
        assert!(library.deferred_operations.is_empty());
    }
}
