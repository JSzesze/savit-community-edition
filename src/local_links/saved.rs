//! Metadata-only previews for retained URLs.
use crate::{Cache, Document, unfurl};

pub(super) fn enrich(cache: &Cache, id: &str, url: &str, active: &impl Fn() -> bool) -> Option<Document> {
    let preview = unfurl::fetch(url)?;
    cache.access(active, |store| store.save_local_link_preview(id, url, &preview))
        .ok().flatten().flatten()
}
