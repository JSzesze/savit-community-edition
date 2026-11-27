//! A committed note belongs to its account, not the currently visible reader.
use super::{Annotation, Write};
use crate::{ApiError, client};
use serde_json::{Value, json};

pub(crate) fn execute(
    mut context: Write,
    user: &str,
    document: &str,
    active: impl Fn() -> bool,
    mut mutate: impl FnMut(&str, &Value) -> Result<client::AnnotationWrite, ApiError>,
) -> (Write, Result<client::AnnotationWrite, ApiError>) {
    let result = (|| {
        let mut send = |path: &str, body: &Value| {
            if !active() {
                return Err(ApiError::Unauthorized);
            }
            let value = mutate(path, body)?;
            if value.user_id != user {
                return Err(ApiError::Unauthorized);
            }
            if value.document_id != document {
                return Err(ApiError::Other(
                    "This document changed. Refresh its notes and try again.".into(),
                ));
            }
            Ok(value)
        };
        let mut value = send(&context.path, &context.body)?;
        if context.path == "create"
            && let Some(save) = context.pending_save.clone()
        {
            let item = value
                .annotation
                .as_ref()
                .ok_or_else(|| ApiError::Other("The highlight was not acknowledged.".into()))?;
            if item.client_id != save.selection.client_id
                || item.source_key != save.selection.source_key
                || item.source_hash != save.selection.source_hash
                || item.anchor.start != save.selection.anchor.start
                || item.anchor.end != save.selection.anchor.end
                || item.anchor.exact != save.selection.anchor.exact
                || item.anchor.recording_section != save.selection.anchor.recording_section
            {
                return Err(ApiError::Other(
                    "The saved highlight does not match this passage.".into(),
                ));
            }
            context.created_annotation = Some(item.clone());
            context.path = "note".into();
            context.draft_for = Some(item.id.clone());
            context.clear_draft = Some(save.text.clone());
            context.body = match item
                .notes
                .iter()
                .find(|note| note.client_id == save.note_client_id)
            {
                Some(note) => {
                    json!({"noteId":note.id,"expectedRevision":note.revision,"text":save.text})
                }
                None => {
                    let mut body = json!({"annotationId":item.id,"clientId":save.note_client_id,"text":save.text});
                    if let Some(time) = save.media_time_ms {
                        body["mediaTimeMs"] = time.into();
                    }
                    if let Some(time) = save.created_at_ms {
                        body["createdAtMs"] = time.into();
                    }
                    body
                }
            };
            value = send(&context.path, &context.body)?;
        }
        // A retried create can return its first receipt, whose text predates a
        // reopened draft. Update that acknowledged note before claiming success.
        if context.path == "note"
            && let Some(sent) = context.clear_draft.as_ref()
        {
            let note = receipt_note(&context, value.annotation.as_ref());
            if let Some(note) = note
                && note.text != *sent
            {
                context.body =
                    json!({"noteId":note.id,"expectedRevision":note.revision,"text":sent});
                value = send("note", &context.body)?;
            }
            if !receipt_note(&context, value.annotation.as_ref())
                .is_some_and(|note| note.text == *sent)
            {
                return Err(ApiError::Other(
                    "The note was not acknowledged. Your draft is still available.".into(),
                ));
            }
        }
        Ok(value)
    })();
    (context, result)
}
fn receipt_note<'a>(
    context: &Write,
    item: Option<&'a Annotation>,
) -> Option<&'a client::AnnotationNote> {
    let id = context.body.get("noteId").and_then(Value::as_str);
    let client = context
        .body
        .get("clientId")
        .and_then(Value::as_str)
        .or_else(|| {
            context
                .pending_save
                .as_ref()
                .map(|save| save.note_client_id.as_str())
        });
    item?
        .notes
        .iter()
        .find(|note| id == Some(note.id.as_str()) || client == Some(note.client_id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::super::{Anchor, PendingNoteSave, SelectionDraft};
    use super::*;
    use std::cell::Cell;
    fn pending() -> Write {
        Write {
            created_annotation: None,
            path: "create".into(),
            editor_generation: 7,
            body: json!({"documentId":"original", "clientId":"highlight-client"}),
            clear_draft: None,
            draft_for: None,
            pending_save: Some(PendingNoteSave {
                media_time_ms: None,
                created_at_ms: None,
                selection: SelectionDraft {
                    anchor: Anchor {
                        start: 0,
                        end: 4,
                        exact: "text".into(),
                        ..Default::default()
                    },
                    source_key: "source".into(),
                    source_hash: "hash".into(),
                    client_id: "highlight-client".into(),
                },
                note_client_id: "note-client".into(),
                text: "Frozen committed thought".into(),
                editor_generation: 7,
            }),
        }
    }
    fn item(write: &Write) -> Annotation {
        let save = write.pending_save.as_ref().unwrap();
        Annotation {
            id: "highlight".into(),
            client_id: save.selection.client_id.clone(),
            source_key: save.selection.source_key.clone(),
            source_hash: save.selection.source_hash.clone(),
            anchor: save.selection.anchor.clone(),
            ..Default::default()
        }
    }
    fn reply(item: Annotation) -> client::AnnotationWrite {
        client::AnnotationWrite {
            previous_annotation: None,
            user_id: "account".into(),
            document_id: "original".into(),
            annotation: Some(item),
            deleted_id: None,
        }
    }
    #[test]
    fn frozen_chain_completes_after_reader_navigation_and_repairs_old_idempotent_note_body() {
        let context = pending();
        let mut annotation = item(&context);
        annotation.anchor.prefix = "server normalized context".into();
        annotation.anchor.suffix = "server normalized suffix".into();
        let calls = Cell::new(0);
        let current_document = Cell::new("original");
        let (context, result) = execute(
            context,
            "account",
            "original",
            || true,
            |path, body| {
                calls.set(calls.get() + 1);
                match calls.get() {
                    1 => {
                        assert_eq!(path, "create");
                        current_document.set("another-document");
                    }
                    2 => {
                        assert_eq!(current_document.get(), "another-document");
                        assert_eq!(body["text"], "Frozen committed thought");
                        annotation.notes.push(client::AnnotationNote {
                            id: "note".into(),
                            client_id: "note-client".into(),
                            text: "Older first receipt".into(),
                            revision: 3,
                            ..Default::default()
                        });
                    }
                    3 => {
                        assert_eq!(body["noteId"], "note");
                        assert_eq!(body["expectedRevision"], 3);
                        annotation.notes[0].text = body["text"].as_str().unwrap().into();
                        annotation.notes[0].revision = 4;
                    }
                    _ => panic!("duplicate write"),
                }
                Ok(reply(annotation.clone()))
            },
        );
        assert!(result.is_ok());
        assert_eq!(calls.get(), 3);
        assert_eq!(context.path, "note");
        assert!(context.created_annotation.is_some());
        assert_eq!(
            result.unwrap().annotation.unwrap().notes[0].text,
            "Frozen committed thought"
        );
    }
    #[test]
    fn account_revocation_stops_followup_but_retains_acknowledged_highlight_for_retry() {
        let context = pending();
        let annotation = item(&context);
        let active = Cell::new(true);
        let calls = Cell::new(0);
        let (context, result) = execute(
            context,
            "account",
            "original",
            || active.get(),
            |_, _| {
                calls.set(calls.get() + 1);
                active.set(false);
                Ok(reply(annotation.clone()))
            },
        );
        assert!(matches!(result, Err(ApiError::Unauthorized)));
        assert_eq!(calls.get(), 1);
        assert_eq!(context.created_annotation.unwrap().id, "highlight");
        assert_eq!(context.path, "note");
    }
    #[test]
    fn failed_note_retains_frozen_text_and_create_receipt_and_wrong_document_never_chains() {
        for wrong_document in [false, true] {
            let context = pending();
            let annotation = item(&context);
            let calls = Cell::new(0);
            let (context, result) = execute(
                context,
                "account",
                "original",
                || true,
                |_, _| {
                    calls.set(calls.get() + 1);
                    if calls.get() > 1 {
                        return Err(ApiError::Network);
                    }
                    let mut value = reply(annotation.clone());
                    if wrong_document {
                        value.document_id = "other".into();
                    }
                    Ok(value)
                },
            );
            assert!(result.is_err());
            assert_eq!(calls.get(), if wrong_document { 1 } else { 2 });
            assert_eq!(context.created_annotation.is_some(), !wrong_document);
            assert_eq!(
                context.pending_save.unwrap().text,
                "Frozen committed thought"
            );
        }
    }
}
