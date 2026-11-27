//! Library organization keeps retry identity, drafts and account fences.
use crate::{
    ApiError, Cache, Event, State, client,
    collections::{Collection, Query, normalize_source_domain},
};
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub(crate) enum Editor {
    WorkspaceCreate,
    WorkspaceEdit(client::Workspace),
    WorkspaceDelete(client::Workspace),
    CollectionCreate(String),
    CollectionEdit(Collection),
    CollectionDelete(Collection),
}
#[derive(Default)]
pub(crate) struct Organization {
    pub editor: Option<Editor>,
    pub name: rune::TextEdit,
    pub workspace_color: rune::TextEdit,
    pub workspace_icon: Option<String>,
    pub tags: rune::TextEdit,
    pub website: rune::TextEdit,
    pub types: Vec<String>,
    pub any_tag: bool,
    pub destination: Option<String>,
    pub destination_open: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub request_id: String,
    pub catalog_dirty: bool,
}
#[derive(Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Operation {
    WorkspaceCreate {
        name: String,
        request_id: String,
    },
    WorkspaceRename {
        id: String,
        name: String,
        expected_name: String,
    },
    WorkspaceUpdate {
        id: String,
        name: String,
        color: Option<String>,
        icon: Option<String>,
        expected_name: String,
        expected_color: Option<String>,
        expected_icon: Option<String>,
    },
    WorkspaceDelete {
        id: String,
        destination_id: String,
    },
    CollectionCreate {
        workspace_id: String,
        name: String,
        query: Query,
        request_id: String,
    },
    CollectionUpdate {
        id: String,
        name: String,
        query: Query,
        expected_updated_at: i64,
    },
    CollectionAssign {
        id: String,
        document_ids: Vec<String>,
    },
    CollectionDelete {
        id: String,
        expected_updated_at: i64,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Catalog {
    pub user_id: String,
    pub workspaces: Vec<client::Workspace>,
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub workspace_errors: Vec<WorkspaceError>,
}
#[derive(Deserialize)]
pub(crate) struct WorkspaceError {
    pub id: String,
    pub message: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Written {
    pub catalog: Catalog,
    pub workspace_id: Option<String>,
    pub collection_id: Option<String>,
    #[serde(skip)]
    pub documents: Option<Vec<crate::Document>>,
}
impl Organization {
    pub fn workspace_color(&self) -> Option<&str> {
        let color = self.workspace_color.text.trim();
        (!color.is_empty()).then_some(color)
    }

    pub fn workspace_color_valid(&self, workspace: &client::Workspace) -> bool {
        self.workspace_color() == workspace.color.as_deref()
            || self.workspace_color().is_none_or(|color| {
                matches!(color.len(), 4 | 7)
                    && color.starts_with('#')
                    && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
            })
    }

    pub fn query(&self) -> Query {
        Query {
            types: self.types.clone(),
            tags: self
                .tags
                .text
                .split(',')
                .map(crate::collections::normalize_tag)
                .filter(|v| !v.is_empty())
                .collect(),
            tag_match: if self.any_tag { "any" } else { "all" }.into(),
            source_domain: normalize_source_domain(&self.website.text),
            assigned_document_ids: match &self.editor {
                Some(Editor::CollectionEdit(collection)) => {
                    collection.query.assigned_document_ids.clone()
                }
                _ => None,
            },
            assigned_only: match &self.editor {
                Some(Editor::CollectionEdit(collection)) => collection.query.assigned_only,
                _ => None,
            },
        }
    }
    pub fn can_submit(&self) -> bool {
        if self.busy {
            return false;
        }
        match &self.editor {
            Some(Editor::WorkspaceDelete(_)) => self.destination.is_some(),
            Some(Editor::CollectionDelete(_)) => true,
            Some(Editor::WorkspaceEdit(workspace)) => {
                self.valid_name() && self.workspace_color_valid(workspace)
            }
            Some(Editor::WorkspaceCreate) => self.valid_name(),
            Some(Editor::CollectionCreate(_) | Editor::CollectionEdit(_)) => {
                let query = self.query();
                self.valid_name()
                    && (self.website.text.trim().is_empty() || query.source_domain.is_some())
                    && query.tags.len() <= 20
                    && query
                        .tags
                        .iter()
                        .all(|tag| tag.encode_utf16().count() <= 100)
            }
            None => false,
        }
    }
    fn valid_name(&self) -> bool {
        let name = self.name.text.trim();
        !name.is_empty() && name.encode_utf16().count() <= 80
    }
    fn operation(&self) -> Option<Operation> {
        if !self.can_submit() {
            return None;
        }
        let name = self
            .name
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        Some(match self.editor.as_ref()? {
            Editor::WorkspaceCreate => Operation::WorkspaceCreate {
                name,
                request_id: self.request_id.clone(),
            },
            Editor::WorkspaceEdit(w)
                if self.workspace_color() == w.color.as_deref()
                    && self.workspace_icon == w.icon =>
            {
                Operation::WorkspaceRename {
                    id: w.id.clone(),
                    name,
                    expected_name: w.name.clone(),
                }
            }
            Editor::WorkspaceEdit(w) => Operation::WorkspaceUpdate {
                id: w.id.clone(),
                name,
                color: self.workspace_color().map(str::to_owned),
                icon: self.workspace_icon.clone(),
                expected_name: w.name.clone(),
                expected_color: w.color.clone(),
                expected_icon: w.icon.clone(),
            },
            Editor::WorkspaceDelete(w) => Operation::WorkspaceDelete {
                id: w.id.clone(),
                destination_id: self.destination.clone()?,
            },
            Editor::CollectionCreate(workspace) => Operation::CollectionCreate {
                workspace_id: workspace.clone(),
                name,
                query: self.query(),
                request_id: self.request_id.clone(),
            },
            Editor::CollectionEdit(c) => Operation::CollectionUpdate {
                id: c.id.clone(),
                name,
                query: self.query(),
                expected_updated_at: c.updated_at,
            },
            Editor::CollectionDelete(c) => Operation::CollectionDelete {
                id: c.id.clone(),
                expected_updated_at: c.updated_at,
            },
        })
    }
}
impl State {
    pub(crate) fn edit_organization(&mut self, editor: Editor, tx: &mut Tx) {
        if self.organization.busy || (self.is_local_library() && self.connection.busy) {
            return;
        }
        self.close_menus();
        self.library.workspace_open = false;
        self.close_quick_search();
        let name = match &editor {
            Editor::WorkspaceEdit(w) | Editor::WorkspaceDelete(w) => w.name.clone(),
            Editor::CollectionEdit(c) | Editor::CollectionDelete(c) => c.name.clone(),
            _ => String::new(),
        };
        let query = match &editor {
            Editor::CollectionEdit(c) => c.query.clone(),
            _ => Query::default(),
        };
        let destination = match &editor {
            Editor::WorkspaceDelete(w) => self
                .library
                .workspaces
                .iter()
                .filter(|other| other.id != w.id)
                .min_by_key(|other| !other.is_default)
                .map(|w| w.id.clone()),
            _ => None,
        };
        let dirty = self.organization.catalog_dirty;
        let (workspace_color, workspace_icon) = match &editor {
            Editor::WorkspaceEdit(w) => (w.color.clone().unwrap_or_default(), w.icon.clone()),
            _ => (String::new(), None),
        };
        self.organization = Organization {
            editor: Some(editor),
            name: rune::TextEdit::new(name),
            workspace_color: rune::TextEdit::new(workspace_color),
            workspace_icon,
            tags: rune::TextEdit::new(query.tags.join(", ")),
            website: rune::TextEdit::new(query.source_domain.unwrap_or_default()),
            types: query.types,
            any_tag: query.tag_match == "any",
            destination,
            request_id: format!(
                "desktop-org-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            catalog_dirty: dirty,
            ..Default::default()
        };
        tx.focus("organization-name", false);
        tx.instant();
    }
    pub(crate) fn close_organization(&mut self) {
        if !self.organization.busy {
            self.organization.editor = None;
            self.organization.error = None;
        }
    }
    pub(crate) fn submit_organization(&mut self, tx: &mut Tx) {
        let Some(operation) = self.organization.operation() else {
            return;
        };
        self.write_organization_operation(operation, tx);
    }

    pub(crate) fn write_organization_operation(&mut self, operation: Operation, tx: &mut Tx) {
        if self.organization.busy {
            return;
        }
        if self.demo {
            self.demo_organization(operation, tx);
            return;
        }
        if let Some(cache) = self.local_library.clone() {
            self.organization.busy = true;
            self.organization.error = None;
            let worker = self.worker();
            std::thread::spawn(move || {
                let result = cache.access(&|| worker.active(), |store| store.write_local_organization(&operation));
                match result {
                    Ok(Some(written)) => worker.send(Event::OrganizationWritten(operation, Ok(written))),
                    Ok(None) => {}
                    Err(error) => worker.send(Event::OrganizationWritten(operation, Err(error))),
                }
            });
            tx.instant();
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        self.organization.busy = true;
        self.organization.error = None;
        let worker = self.worker();
        std::thread::spawn(move || {
            let result =
                client::write_organization(&session, &operation).and_then(|mut written| {
                    let cache = Cache::for_session(&session)?;
                    if let Operation::WorkspaceDelete { id, .. } = &operation {
                        let started = Instant::now();
                        while written.catalog.workspaces.iter().any(|w| &w.id == id) {
                            if !worker.active() {
                                return Err(ApiError::Unauthorized);
                            }
                            if started.elapsed() > Duration::from_secs(180) {
                                return Err(ApiError::Other(
                                    "Your sources are still moving. Try again to check progress."
                                        .into(),
                                ));
                            }
                            std::thread::sleep(Duration::from_millis(500));
                            written.catalog = client::organization_catalog(&session)?;
                            if let Some(error) = written
                                .catalog
                                .workspace_errors
                                .iter()
                                .find(|e| &e.id == id)
                            {
                                return Err(ApiError::Other(error.message.clone()));
                            }
                        }
                        // Acknowledge moved versions before older in-flight
                        // snapshots can restore the previous membership.
                        let mut cursor = None;
                        let mut cursors = std::collections::HashSet::new();
                        loop {
                            if !worker.active() {
                                return Err(ApiError::Unauthorized);
                            }
                            let page = client::manifest(&session, cursor.as_deref())?;
                            if session.user.id.as_deref() != Some(&page.user_id) {
                                return Err(ApiError::Unauthorized);
                            }
                            cache.access(&|| worker.active(), |store| {
                                store.merge_documents(&page.documents)
                            })?;
                            if page.is_done {
                                break;
                            }
                            let next = page.cursor.ok_or_else(|| {
                                ApiError::Other(
                                    "Library refresh did not finish. Retry to continue.".into(),
                                )
                            })?;
                            if !cursors.insert(next.clone()) {
                                return Err(ApiError::Other(
                                    "Library refresh repeated a page. Retry to continue.".into(),
                                ));
                            }
                            cursor = Some(next);
                        }
                        written.documents =
                            cache.access(&|| worker.active(), |store| store.load_documents())?;
                    }
                    if session.user.id.as_deref() != Some(&written.catalog.user_id) {
                        return Err(ApiError::Unauthorized);
                    }
                    cache.access(&|| worker.active(), |store| {
                        store.advance_organization_revision()?;
                        store.save_workspaces(&written.catalog.workspaces)?;
                        store.save_collections(&written.catalog.collections)?;
                        Ok(())
                    })?;
                    Ok(written)
                });
            worker.send(Event::OrganizationWritten(operation, result));
        });
    }
    pub(crate) fn organization_written(
        &mut self,
        operation: Operation,
        result: Result<Written, ApiError>,
        tx: &mut Tx,
    ) {
        self.organization.busy = false;
        let gallery_write = self.gallery.grouping.saving();
        match result {
            Err(ApiError::Unauthorized) => self.fail(ApiError::Unauthorized),
            Err(error) => {
                if gallery_write {
                    self.gallery.grouping.write_failed(error.message(), tx);
                } else {
                    self.organization.error = Some(error.message());
                }
                self.sync.next_sync = Instant::now();
            }
            Ok(written) => {
                self.organization.catalog_dirty = !self.is_local_library();
                self.library.workspaces = written.catalog.workspaces;
                self.library.collections = written.catalog.collections;
                if let Some(documents) = written.documents {
                    self.library_received(documents);
                }
                if let Operation::WorkspaceDelete { id, destination_id } = &operation {
                    for d in &mut self.library.documents {
                        if d.workspace_id.as_ref() == Some(id) {
                            d.workspace_id = Some(destination_id.clone());
                        }
                    }
                }
                self.organization.editor = None;
                if gallery_write {
                    self.gallery.grouping.write_saved(written.collection_id, tx);
                    self.sync.next_sync = Instant::now();
                    return;
                }
                if matches!(
                    operation,
                    Operation::WorkspaceRename { .. } | Operation::WorkspaceUpdate { .. }
                ) {
                    tx.focus("workspace-trigger", false);
                } else if let Some(collection) = written.collection_id {
                    self.switch_collection(Some(collection), tx);
                } else if let Some(workspace) = written.workspace_id {
                    self.switch_workspace(Some(workspace), tx);
                } else {
                    self.switch_collection(None, tx);
                }
                self.sync.next_sync = Instant::now();
                tx.instant();
            }
        }
    }
    fn demo_organization(&mut self, operation: Operation, tx: &mut Tx) {
        let mut workspace_id = None;
        let mut collection_id = None;
        match &operation {
            Operation::WorkspaceCreate { name, request_id } => {
                self.library.workspaces.push(client::Workspace {
                    id: request_id.clone(),
                    name: name.clone(),
                    is_default: false,
                    ..Default::default()
                });
                workspace_id = Some(request_id.clone());
            }
            Operation::WorkspaceRename { id, name, .. } => {
                if let Some(w) = self.library.workspaces.iter_mut().find(|w| &w.id == id) {
                    w.name = name.clone();
                }
                workspace_id = Some(id.clone());
            }
            Operation::WorkspaceUpdate {
                id,
                name,
                color,
                icon,
                ..
            } => {
                if let Some(w) = self.library.workspaces.iter_mut().find(|w| &w.id == id) {
                    w.name = name.clone();
                    w.color = color.clone();
                    w.icon = icon.clone();
                }
                workspace_id = Some(id.clone());
            }
            Operation::WorkspaceDelete { id, destination_id } => {
                self.library.workspaces.retain(|w| &w.id != id);
                for c in &mut self.library.collections {
                    if &c.workspace_id == id {
                        c.workspace_id = destination_id.clone();
                    }
                }
                workspace_id = Some(destination_id.clone());
            }
            Operation::CollectionCreate {
                workspace_id: workspace,
                name,
                query,
                request_id,
            } => {
                self.library.collections.push(Collection {
                    id: request_id.clone(),
                    workspace_id: workspace.clone(),
                    name: name.clone(),
                    query: query.clone(),
                    updated_at: 1,
                });
                collection_id = Some(request_id.clone());
            }
            Operation::CollectionUpdate {
                id, name, query, ..
            } => {
                if let Some(c) = self.library.collections.iter_mut().find(|c| &c.id == id) {
                    c.name = name.clone();
                    c.query = query.clone();
                }
                collection_id = Some(id.clone());
            }
            Operation::CollectionAssign { id, document_ids } => {
                if let Some(collection) = self.library.collections.iter_mut().find(|c| &c.id == id)
                {
                    let assigned = collection
                        .query
                        .assigned_document_ids
                        .get_or_insert_with(Vec::new);
                    for document in document_ids {
                        if !assigned.contains(document) {
                            assigned.push(document.clone());
                        }
                    }
                    collection.updated_at += 1;
                    collection_id = Some(id.clone());
                }
            }
            Operation::CollectionDelete { id, .. } => {
                self.library.collections.retain(|c| &c.id != id)
            }
        }
        let catalog = Catalog {
            user_id: "demo".into(),
            workspaces: self.library.workspaces.clone(),
            collections: self.library.collections.clone(),
            workspace_errors: Vec::new(),
        };
        self.organization_written(
            operation,
            Ok(Written {
                catalog,
                workspace_id,
                collection_id,
                documents: None,
            }),
            tx,
        );
    }
}
