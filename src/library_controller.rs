//! Reconcile the library model with reader and presentation state.
use crate::{Document, State};

impl State {
    pub(crate) fn library_received(&mut self, documents: Vec<Document>) {
        let search_before = self.source_search_metadata_signature();
        let retained_imports = self
            .capture
            .imports
            .values()
            .filter(|import| matches!(import.stage.as_str(), "queued" | "processing" | "cleaning"))
            .map(|import| &import.document);
        let pending = self.deletion.pending.keys().map(String::as_str);
        let changes = self.library.reconcile_documents(
            documents,
            retained_imports,
            pending,
            self.reader.selected.as_deref(),
        );
        self.prune_originals();
        if search_before != self.source_search_metadata_signature() {
            self.invalidate_source_search();
        }
        if self.library.pending_list_focus.as_ref().is_some_and(|id| {
            !self
                .library
                .visible_documents()
                .any(|document| &document.id == id && self.matches_search(document))
        }) {
            self.library.pending_list_focus = None;
        }
        self.refresh_info_title();
        self.gallery.image_style = None;
        let markers = changes.source_markers();
        self.reader
            .source_pending
            .retain(|marker, _| markers.contains(marker));
        self.reader
            .sources
            .retain(|id, (key, _)| changes.contains_source(id, key));
        if changes.selected_changed {
            self.reader.source = None;
        }
        if self.reader.selected.is_some() && !changes.selected_visible {
            self.reader.selected = None;
            self.reader.source = None;
        }
        let first = self.remembered_document().or_else(|| {
            self.library
                .visible_documents()
                .next()
                .map(|document| document.id.clone())
        });
        if self.reader.selected.is_none()
            && let Some(id) = first
        {
            self.restore_selection(id);
        } else {
            self.update_source();
            if changes.selected_changed
                && let Some(id) = self.reader.selected.clone()
            {
                self.select(id);
            }
        }
        self.request_reader_images();
    }
}
