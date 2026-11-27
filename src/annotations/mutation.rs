//! Passage edits shared by the on-device library and in-memory preview scenes.
use super::{Annotation, next_id};
use crate::{ApiError, client};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn reply(
    items: &[Annotation],
    user: &str,
    document: &str,
    path: &str,
    body: &Value,
) -> Result<client::AnnotationWrite, ApiError> {
    let field = |name: &str| {
        body.get(name)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| ApiError::Other(format!("Missing {name} for this passage edit.")))
    };
    let unavailable = || ApiError::Other("This passage or note is no longer available.".into());
    let mut reply = client::AnnotationWrite {
        previous_annotation: None,
        user_id: user.into(),
        document_id: document.into(),
        annotation: None,
        deleted_id: None,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64;
    match path {
        "create" => {
            let client_id = field("clientId")?;
            reply.annotation = Some(
                if let Some(existing) = items.iter().find(|a| a.client_id == client_id) {
                    existing.clone()
                } else {
                    Annotation {
                        id: next_id("saved-highlight"),
                        client_id,
                        source_key: field("sourceKey")?,
                        source_hash: field("sourceHash")?,
                        anchor: serde_json::from_value(
                            body.get("anchor").cloned().ok_or_else(unavailable)?,
                        )
                        .map_err(|_| unavailable())?,
                        color: field("color")?,
                        revision: 1,
                        created_at: now,
                        updated_at: now,
                        notes: Vec::new(),
                    }
                },
            );
        }
        "update" | "delete" => {
            let id = field("annotationId")?;
            let mut item = items
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .ok_or_else(unavailable)?;
            if body.get("expectedRevision").and_then(|v| v.as_u64()) != Some(item.revision) {
                return Err(ApiError::Other(
                    "Refresh this highlight before changing it.".into(),
                ));
            }
            if path == "delete" {
                reply.deleted_id = Some(id);
            } else {
                item.color = field("color")?;
                item.revision += 1;
                item.updated_at = now;
                reply.annotation = Some(item);
            }
        }
        "note" | "note/delete" => {
            let note_id = body.get("noteId").and_then(|v| v.as_str());
            let mut item = if let Some(id) = note_id {
                items
                    .iter()
                    .find(|a| a.notes.iter().any(|n| n.id == id))
                    .cloned()
            } else {
                let id = field("annotationId")?;
                items.iter().find(|a| a.id == id).cloned()
            }
            .ok_or_else(unavailable)?;
            if let Some(id) = note_id {
                let note = item
                    .notes
                    .iter_mut()
                    .find(|n| n.id == id)
                    .ok_or_else(unavailable)?;
                if body.get("expectedRevision").and_then(|v| v.as_u64()) != Some(note.revision) {
                    return Err(ApiError::Other(
                        "Refresh this note before changing it.".into(),
                    ));
                }
                if path == "note/delete" {
                    item.notes.retain(|n| n.id != id);
                } else {
                    note.text = field("text")?;
                    note.revision += 1;
                    note.updated_at = now;
                }
            } else {
                let client_id = field("clientId")?;
                if !item.notes.iter().any(|n| n.client_id == client_id) {
                    item.notes.push(client::AnnotationNote {
                        id: next_id("saved-note"),
                        client_id,
                        text: field("text")?,
                        revision: 1,
                        created_at: now,
                        updated_at: now,
                        media_time_ms: None,
                    });
                }
            }
            item.updated_at = now;
            reply.annotation = Some(item);
        }
        _ => {
            return Err(ApiError::Other("Unsupported passage edit.".into()));
        }
    }
    Ok(reply)
}
