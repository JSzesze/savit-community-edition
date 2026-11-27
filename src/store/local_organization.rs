use super::*;
use crate::{
    collections::{Collection, Query, normalize_source_domain, normalize_tag},
    organization::{Catalog, Operation, Written},
};

const MAX_COLLECTIONS: usize = 1_000;
const MAX_ASSIGNED: usize = 1_000;
const MAX_WORKSPACES: usize = 1_000;

impl Store {
    pub(crate) fn write_local_organization(&mut self, operation: &Operation) -> Result<Written> {
        if !self.is_local {
            return Err("This change belongs to another library.".into());
        }
        let _guard = self.guarded()?;
        let mut workspaces = self.load_workspaces_unlocked()?;
        let mut collections = self.load_collections_unlocked()?;
        let mut workspace_id = None;
        let collection_id = match operation {
            Operation::WorkspaceCreate { name, request_id } => {
                let name = organization_name(name)?;
                if !valid_id(request_id) || request_id == LOCAL_WORKSPACE_ID {
                    return Err("This workspace request is invalid.".into());
                }
                if !workspaces
                    .iter()
                    .any(|workspace| workspace.id == *request_id)
                {
                    if workspaces.len() >= MAX_WORKSPACES {
                        return Err("You have reached the workspace limit.".into());
                    }
                    workspaces.push(Workspace {
                        id: request_id.clone(),
                        name,
                        ..Default::default()
                    });
                }
                workspace_id = Some(request_id.clone());
                None
            }
            Operation::WorkspaceRename {
                id,
                name,
                expected_name,
            } => {
                let name = organization_name(name)?;
                let workspace = existing_workspace(&mut workspaces, id)?;
                if workspace.name != name && workspace.name != *expected_name {
                    return Err(
                        "This workspace was renamed elsewhere. Reopen it and try again.".into(),
                    );
                }
                workspace.name = name;
                workspace_id = Some(id.clone());
                None
            }
            Operation::WorkspaceUpdate {
                id,
                name,
                color,
                icon,
                expected_name,
                expected_color,
                expected_icon,
            } => {
                let name = organization_name(name)?;
                let workspace = existing_workspace(&mut workspaces, id)?;
                if workspace.name != name || workspace.color != *color || workspace.icon != *icon {
                    if workspace.name != *expected_name
                        || workspace.color != *expected_color
                        || workspace.icon != *expected_icon
                    {
                        return Err(
                            "This workspace changed elsewhere. Reopen it and try again.".into()
                        );
                    }
                    if color != &workspace.color
                        && color.as_ref().is_some_and(|value| {
                            !matches!(value.len(), 4 | 7)
                                || !value.starts_with('#')
                                || !value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
                        })
                    {
                        return Err("Enter a hex color such as #3B82F6.".into());
                    }
                    if icon != &workspace.icon
                        && icon.as_deref().is_some_and(|value| {
                            !matches!(value, "folder" | "book-open" | "briefcase" | "user")
                        })
                    {
                        return Err("Choose a workspace icon from the editor.".into());
                    }
                    workspace.name = name;
                    workspace.color = color.clone();
                    workspace.icon = icon.clone();
                }
                workspace_id = Some(id.clone());
                None
            }
            Operation::WorkspaceDelete { .. } => {
                return Err("Workspace deletion is unavailable in the local library.".into());
            }
            Operation::CollectionCreate {
                workspace_id,
                name,
                query,
                request_id,
            } => {
                if !workspaces
                    .iter()
                    .any(|workspace| &workspace.id == workspace_id)
                    || !valid_id(request_id)
                {
                    return Err("This collection belongs to another library.".into());
                }
                if let Some(existing) = collections
                    .iter()
                    .find(|collection| collection.id == *request_id)
                {
                    if &existing.workspace_id != workspace_id {
                        return Err("This collection request belongs to another workspace.".into());
                    }
                } else {
                    if collections.len() >= MAX_COLLECTIONS {
                        return Err("You have reached the collection limit.".into());
                    }
                    let query = clean_query(query.clone())?;
                    self.validate_local_assignments(workspace_id, &query, &[])?;
                    collections.push(Collection {
                        id: request_id.clone(),
                        workspace_id: workspace_id.clone(),
                        name: organization_name(name)?,
                        query,
                        updated_at: local::next_document_version(0)?,
                    });
                }
                Some(request_id.clone())
            }
            Operation::CollectionUpdate {
                id,
                name,
                query,
                expected_updated_at,
            } => {
                let collection = existing_collection(&mut collections, id)?;
                check_version(collection, *expected_updated_at)?;
                let mut query = query.clone();
                query.assigned_document_ids = query
                    .assigned_document_ids
                    .or_else(|| collection.query.assigned_document_ids.clone());
                query.assigned_only = query.assigned_only.or(collection.query.assigned_only);
                let query = clean_query(query)?;
                self.validate_local_assignments(
                    &collection.workspace_id,
                    &query,
                    collection
                        .query
                        .assigned_document_ids
                        .as_deref()
                        .unwrap_or_default(),
                )?;
                collection.name = organization_name(name)?;
                collection.query = query;
                collection.updated_at = local::next_document_version(collection.updated_at)?;
                Some(id.clone())
            }
            Operation::CollectionAssign { id, document_ids } => {
                let collection = existing_collection(&mut collections, id)?;
                let previous = collection
                    .query
                    .assigned_document_ids
                    .as_deref()
                    .unwrap_or_default();
                let mut query = collection.query.clone();
                query.assigned_document_ids =
                    Some(previous.iter().chain(document_ids).cloned().collect());
                let query = clean_query(query)?;
                self.validate_local_assignments(&collection.workspace_id, &query, previous)?;
                if collection.query != query {
                    collection.query = query;
                    collection.updated_at = local::next_document_version(collection.updated_at)?;
                }
                Some(id.clone())
            }
            Operation::CollectionDelete {
                id,
                expected_updated_at,
            } => {
                if let Some(index) = collections.iter().position(|c| c.id == *id) {
                    check_version(&collections[index], *expected_updated_at)?;
                    collections.remove(index);
                }
                None
            }
        };
        if workspace_id.is_some() {
            self.save_workspaces_unlocked(&workspaces)?;
        } else {
            self.save_collections_unlocked(&collections)?;
        }
        Ok(Written {
            catalog: Catalog {
                user_id: LOCAL_LIBRARY_USER_ID.into(),
                workspaces,
                collections,
                workspace_errors: Vec::new(),
            },
            workspace_id,
            collection_id,
            documents: None,
        })
    }

    pub(super) fn local_workspace_exists_unlocked(&self, id: &str) -> Result<bool> {
        Ok(self
            .load_workspaces_unlocked()?
            .iter()
            .any(|workspace| workspace.id == id))
    }

    fn validate_local_assignments(
        &self,
        workspace_id: &str,
        query: &Query,
        previous: &[String],
    ) -> Result<()> {
        for id in query
            .assigned_document_ids
            .iter()
            .flatten()
            .filter(|id| !previous.contains(id))
        {
            let exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND workspace_id=?2 AND trashed_at IS NULL)",
                params![id, workspace_id], |row| row.get(0),
            ).map_err(|error| error.to_string())?;
            if !exists {
                return Err("One of these sources is unavailable.".into());
            }
        }
        Ok(())
    }
}

fn existing_workspace<'a>(workspaces: &'a mut [Workspace], id: &str) -> Result<&'a mut Workspace> {
    workspaces
        .iter_mut()
        .find(|workspace| workspace.id == id)
        .ok_or_else(|| "This workspace is no longer available.".into())
}

fn existing_collection<'a>(
    collections: &'a mut [Collection],
    id: &str,
) -> Result<&'a mut Collection> {
    collections
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| "This collection is no longer available.".into())
}

fn check_version(collection: &Collection, expected: i64) -> Result<()> {
    if collection.updated_at == expected {
        Ok(())
    } else {
        Err("This collection changed. Reopen its details and try again.".into())
    }
}

fn organization_name(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.encode_utf16().count() > 80 || name.contains('\0') {
        return Err("Use a name between 1 and 80 characters.".into());
    }
    Ok(name)
}

fn clean_query(mut query: Query) -> Result<Query> {
    let mut seen = HashSet::new();
    query.types.retain(|kind| {
        crate::collections::SOURCE_TYPES
            .iter()
            .any(|(allowed, _)| kind == allowed)
            && seen.insert(kind.clone())
    });
    seen.clear();
    query.tags = query
        .tags
        .iter()
        .map(|name| normalize_tag(name))
        .filter(|tag| !tag.is_empty() && seen.insert(tag.clone()))
        .collect();
    if query.tags.len() > 20
        || query
            .tags
            .iter()
            .any(|tag| tag.encode_utf16().count() > 100 || tag.contains('\0'))
    {
        return Err("Use up to 20 collection tags up to 100 characters each.".into());
    }
    if query.tag_match != "any" {
        query.tag_match = "all".into();
    }
    if let Some(domain) = query.source_domain.as_deref() {
        query.source_domain =
            Some(normalize_source_domain(domain).ok_or("Enter a valid website domain.")?);
    }
    if let Some(ids) = &mut query.assigned_document_ids {
        seen.clear();
        ids.retain(|id| seen.insert(id.clone()));
        if ids.len() > MAX_ASSIGNED || ids.iter().any(|id| !valid_id(id)) {
            return Err("Assign up to 1,000 valid sources to a collection.".into());
        }
    }
    Ok(query)
}
