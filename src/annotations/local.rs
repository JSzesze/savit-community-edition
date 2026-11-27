use super::{Request, Write, mutation, write};
use crate::{ApiError, Cache, client};

pub(super) fn execute(
    cache: &Cache,
    request: &Request,
    original: Write,
    active: impl Fn() -> bool,
) -> (Write, Result<client::AnnotationWrite, ApiError>) {
    let saving_passage = original.path == "create";
    let result = cache.access(&active, |store| {
        store.edit_local_annotations(
            &request.document,
            &request.source_key,
            saving_passage,
            |snapshot, source, requests| {
                snapshot.user_id = cache.user.clone();
                let (context, result) = write::execute(
                    original.clone(),
                    &cache.user,
                    &request.document,
                    &active,
                    |path, body| {
                        if path == "create" {
                            requests
                                .register(snapshot, source.unwrap_or_default(), body)
                                .map_err(ApiError::Other)?;
                        }
                        let result = mutation::reply(
                            &snapshot.annotations,
                            &snapshot.user_id,
                            &request.document,
                            path,
                            body,
                        )?;
                        if let Some(item) = &result.annotation {
                            snapshot.annotations.retain(|old| old.id != item.id);
                            snapshot.annotations.push(item.clone());
                        }
                        if let Some(id) = &result.deleted_id {
                            snapshot.annotations.retain(|item| &item.id != id);
                        }
                        Ok(result)
                    },
                );
                result
                    .map(|receipt| (context, receipt))
                    .map_err(|error| error.message())
            },
        )
    });
    match result {
        Ok(Some((context, receipt))) => (context, Ok(receipt)),
        Ok(None) => (
            original,
            Err(ApiError::Other("The local library closed.".into())),
        ),
        Err(error) => (original, Err(error)),
    }
}
