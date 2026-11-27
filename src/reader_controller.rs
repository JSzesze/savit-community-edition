//! Reader selection, source generations and reading continuity.
use crate::{
    ApiError, Event, State, Update, assets, client, image_store, reader_settings, reading,
    related_links, state::Page, ui,
};
use rune::Tx;
use std::time::{Duration, Instant};

impl State {
    /// Document metadata chooses recording components; navigation and capture
    /// never select a separate document reader.
    pub(crate) fn recording_document_selected(&self) -> bool {
        self.reader.selected.as_deref()
            .and_then(|id| self.library.document(id))
            .is_some_and(|doc| doc.document_type().has_recording_view())
    }

    pub(crate) fn recording_document_visible(&self) -> bool {
        self.page == Page::Library && !self.is_gallery() && self.recording_document_selected()
    }

    /// One scroll host belongs to the document, regardless of its active content.
    pub(crate) fn selected_reader_key(&self) -> String {
        self.reader
            .selected
            .as_ref()
            .map(|id| format!("source-scroll-{id}"))
            .unwrap_or_else(|| "source-reader".into())
    }

    pub(crate) fn open_transcript(&mut self, tx: &mut Tx) {
        self.reader.transcript_open = true;
        self.ai.show_cleaned = false;
        if let Some(id) = self.reader.selected.clone() {
            self.select(id);
        }
        self.restore_reading(tx);
        tx.instant();
    }
    pub(crate) fn set_reader_settings(
        &mut self,
        settings: reader_settings::ReaderSettings,
        tx: &mut Tx,
    ) {
        if settings == self.appearance.reader {
            return;
        }
        tx.instant();
        if self.reader.source.as_ref().is_some_and(|s| !s.is_empty()) {
            let max = self.reader.max_scroll.get()[1];
            self.reader.reflow_fraction = Some(if max > 0.0 {
                (self.reader.scroll.get()[1] / max).clamp(0.0, 1.0)
            } else {
                0.0
            });
        }
        self.appearance.set_reader(settings);
    }
    pub(crate) fn retry_source(&mut self, tx: &mut Tx) {
        let Some(id) = self.reader.selected.clone() else {
            return;
        };
        if let Some(document) = self.library.documents.iter().find(|d| d.id == id) {
            if crate::x_bookmark_reader::is_x_bookmark(&document.source_key) {
                self.reader.x_previews.retry(&id);
                tx.wake_after(Duration::ZERO);
                return;
            }
            self.reader
                .source_pending
                .remove(&format!("{}:{}", id, document.source_key));
        }
        self.reader.error = None;
        self.reader.source = None;
        self.select(id);
        self.restore_reading(tx);
        tx.instant();
    }
    pub(crate) fn insert_source(&mut self, id: String, key: String, content: String) {
        if self.reader.selected.as_ref() == Some(&id)
            && self
                .reader
                .sources
                .get(&id)
                .is_none_or(|(old_key, old)| old_key != &key || old != &content)
        {
            self.reader.related_for = None;
        }
        self.reader.source_order.retain(|cached| cached != &id);
        self.reader.source_order.push_back(id.clone());
        self.reader.sources.insert(id, (key, content));
        let mut bytes: usize = self
            .reader
            .sources
            .values()
            .map(|(_, body)| body.len())
            .sum();
        while bytes > 32 * 1024 * 1024 && self.reader.source_order.len() > 1 {
            let Some(evicted) = self.reader.source_order.pop_front() else {
                break;
            };
            if self.reader.selected.as_ref() == Some(&evicted) {
                self.reader.source_order.push_back(evicted);
                continue;
            }
            if let Some((_, body)) = self.reader.sources.remove(&evicted) {
                bytes -= body.len();
            }
        }
    }
    pub(crate) fn update_source(&mut self) {
        self.reader.source_mapping = None;
        self.reader.book_anchors.clear();
        let Some(document) = self
            .reader
            .selected
            .as_ref()
            .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
        else {
            self.reader.source = None;
            return;
        };
        if document.is_transcript() && (!self.reader.transcript_open || self.ai.show_cleaned) {
            self.reader.source = None;
            self.reader.loading_reading = false;
            return;
        }
        if let Some((_, raw)) = self
            .reader
            .sources
            .get(&document.id)
            .filter(|(key, _)| key == &document.source_key)
        {
            let generation = (document.id.clone(), document.source_key.clone());
            if self.reader.related_for.as_ref() != Some(&generation) {
                self.reader.related = related_links::extract(raw, document.source_url.as_deref());
                self.reader.related_for = Some(generation);
                self.reader.related_preview = None;
                self.reader.related_visible.clear();
                self.reader.related_limit = 40;
                self.reader.related_collapsed = false;
            }
            let mut prepared = ui::prepare_source_mapped(
                raw,
                &document.title,
                document
                    .cover_source_url
                    .as_deref()
                    .or(document.thumbnail_url.as_deref())
                    .filter(|url| ui::http_host(url).is_some()),
            );
            if let Some((id, key, book)) = &self.reader.book_outline
                && id == &document.id && key == &document.source_key
            {
                if let Some(start) = book.cover_start.filter(|start| *start > 0)
                    && let Some(offset) = crate::book_outline::utf16_to_byte(raw, start)
                    && self.image_snapshot(&assets::book_cover_key(id, key)).dimensions.is_some()
                {
                    prepared.hide_source_prefix(offset);
                }
                self.reader.book_anchors = crate::book_outline::prepare(raw, &mut prepared, &book.sections);
            }
            self.reader.source = Some(prepared.text.clone());
            self.reader.source_mapping = Some(prepared);
            self.reader.loading_reading = false;
            self.reader.fetching_source = false;
            self.reader.error = None;
            self.reader.source_order.retain(|id| id != &document.id);
            self.reader.source_order.push_back(document.id.clone());
        } else if self
            .reader
            .source_pending
            .contains_key(&format!("{}:{}", document.id, document.source_key))
        {
            self.reader.source = Some(String::new());
            self.reader.loading_reading = false;
            self.reader.fetching_source = false;
        } else {
            self.reader.source = None;
            self.reader.loading_reading = self.reader.error.is_none();
        }
    }
    pub(crate) fn checkpoint_reading(&mut self) {
        if self.ai.show_cleaned && self.ai.view == crate::ai::AiView::Source {
            return;
        }
        if !self.recording_document_selected()
            && self.ai.view == crate::ai::AiView::Source
            && self
                .library
                .documents
                .iter()
                .any(|d| Some(&d.id) == self.reader.selected.as_ref() && d.is_transcript())
            && !self.reader.transcript_open
        {
            return;
        }
        if self.library.trash
            || self.reading.pending.is_some()
            || self.reader.reflow_fraction.is_some()
            || !self.library_available()
            || self.reader.selected.is_none()
            || self
                .reader
                .selected
                .as_ref()
                .is_some_and(|id| !self.library.visible_documents().any(|d| &d.id == id))
        {
            return;
        }
        let key = self.library.scope();
        let position = reading::Position {
            document: self.reader.selected.clone(),
            source_key: self
                .reader
                .selected
                .as_ref()
                .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
                .map(|d| d.source_key.clone())
                .unwrap_or_default(),
            reader: self.reader.scroll.get(),
            list: self
                .reading
                .pending_list
                .unwrap_or_else(|| self.library.scroll.get()),
        };
        if self.reading.positions.get(&key) != Some(&position) {
            self.reading.positions.insert(key.clone(), position.clone());
            if let Some(writer) = &self.reading.writer {
                writer.save(key, position);
            }
        }
    }
    pub(crate) fn restore_reading(&mut self, tx: &mut Tx) {
        if self.page != Page::Library {
            return;
        }
        let Some(position) = self.reading.pending.as_ref() else {
            return;
        };
        let x_ready = self.reader.selected.as_deref()
            .and_then(|id| self.library.document(id))
            .is_some_and(|document| self.reader.x_previews.get(document).is_some());
        if (self.reader.source.is_some()
            || x_ready
            || self.ai.summary.is_some()
            || self.recording_document_selected())
            && position.document == self.reader.selected
        {
            if let Some(id) = &self.reader.selected {
                self.reader.scroll.set(position.reader);
                tx.scroll_to_instant(
                    format!("source-scroll-{id}"),
                    position.reader[0],
                    position.reader[1],
                );
            }
            self.reading.pending = None;
        }
    }
    pub(crate) fn select(&mut self, id: String) {
        if !self.library.visible_documents().any(|d| d.id == id) {
            return;
        }
        self.meeting_select(&id);
        self.menu_signature.clear();
        if self.reader.selected.as_ref() == Some(&id) && self.reader.source.is_some() {
            // Metadata can supply a cover after the immutable body is cached.
            // request_reader_images deduplicates unchanged media through its marker.
            self.request_reader_images();
            return;
        }
        if self.reader.selected.as_ref() != Some(&id) {
            self.park_youtube();
            self.library.pending_list_focus = None;
            self.close_menus();
            self.dismiss_unfurl();
            self.checkpoint_reading();
            self.reader.scroll.set([0.0; 2]);
            self.reader.related_preview = None;
            self.reader.related_visible.clear();
            self.reader.transcript_open = false;
            self.reader.search_passage = None;
        }
        self.reader.selected = Some(id.clone());
        self.ai_selection_changed();
        self.annotation_selection_changed();
        let scope = self.library.scope();
        let source_key = self
            .library
            .documents
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.source_key.clone())
            .unwrap_or_default();
        let mut position = self
            .reading
            .positions
            .get(&scope)
            .cloned()
            .unwrap_or_default();
        if position.document.as_ref() != Some(&id) || position.source_key != source_key {
            position.reader = [0.0; 2];
        }
        position.document = Some(id.clone());
        position.source_key = source_key.clone();
        let local_gallery = self.is_local_library() && self.is_gallery();
        if !local_gallery || self.library.document(&id).is_some_and(|doc| doc.source_kind.as_deref() == Some("pdf")) {
            self.load_book_outline(&id, &source_key);
        }
        position.list = self
            .reading
            .pending_list
            .unwrap_or_else(|| self.library.scroll.get());
        if self.reading.positions.get(&scope) != Some(&position) {
            self.reading
                .positions
                .insert(scope.clone(), position.clone());
            if let Some(writer) = &self.reading.writer {
                writer.save(scope, position.clone());
            }
        }
        self.reading.pending = Some(position);
        self.reader.source = None;
        self.reader.error = None;
        self.reader.fetching_source = false;
        self.reader.reflow_fraction = None;
        self.reader.max_scroll.set([0.0; 2]);
        self.reader.loading_reading = true;
        self.error = None;
        if self.is_local_library()
            && self.library.document(&id).is_some_and(|doc| doc.kind == "youtube" && !doc.is_saved_link())
        {
            self.reader.transcript_open = true;
        }
        self.update_source();
        self.request_reader_images();
        if self
            .library
            .documents
            .iter()
            .any(|d| d.id == id && d.is_transcript())
            && !self.reader.transcript_open
        {
            if !self.recording_document_selected() {
                self.reading.pending = None;
            }
            return;
        }
        if self.demo || local_gallery {
            return;
        }
        if self.reader.source.is_some() {
            return;
        }
        let Some(cache) = self.library_cache() else {
            return;
        };
        let session = self.connection.session.clone();
        let Some(document) = self.library.documents.iter().find(|d| d.id == id).cloned() else {
            return;
        };
        if document.is_saved_link() || crate::x_bookmark_reader::is_x_bookmark(&document.source_key) {
            self.reader.loading_reading = false;
            return;
        }
        let request_marker = format!("{}:{}", document.id, document.source_key);
        if !self.reader.source_requests.insert(request_marker) {
            return;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), ApiError> {
                let cached = cache
                    .access(&|| worker.active(), |s| s.read_source_at(&id, &document.source_key))?
                    .flatten();
                if let Some(content) = cached {
                    worker.send(Event::Update(Update::Source {
                        id,
                        key: document.source_key.clone(),
                        content,
                    }));
                    return Ok(());
                }
                if !worker.active() {
                    return Ok(());
                }
                let Some(session) = session else {
                    return Err(ApiError::Other("The local source file is missing or damaged.".into()));
                };
                worker.send(Event::SourceDownloading(
                    id.clone(),
                    document.source_key.clone(),
                ));
                let batch = client::sources(&session, std::slice::from_ref(&id))?;
                if batch.user_id != cache.user {
                    return Err(ApiError::Unauthorized);
                }
                for source in batch.sources {
                    if source.id != id || source.source_key != document.source_key {
                        continue;
                    }
                    if !source.ready {
                        worker.send(Event::Update(Update::Unavailable {
                            id,
                            key: source.source_key,
                            preview_only: source.preview_only,
                        }));
                        return Ok(());
                    }
                    if let Some(content) = source.content
                        && cache.access(&|| worker.active(), |s| {
                            s.save_source(&id, &source.source_key, &content)
                        })? == Some(true)
                    {
                        worker.send(Event::Update(Update::Source {
                            id,
                            key: source.source_key,
                            content,
                        }));
                        return Ok(());
                    }
                }
                worker.send(Event::Update(Update::Unavailable {
                    id,
                    key: document.source_key.clone(),
                    preview_only: false,
                }));
                Ok(())
            })();
            if let Err(error) = result {
                worker.send(Event::SourceFailed(document.id, document.source_key, error));
            }
        });
    }
    pub(crate) fn request_reader_images(&mut self) {
        self.request_local_link_artwork();
        self.ensure_image_store();
        let Some(store) = &self.images else {
            return;
        };
        if self.is_gallery() {
            store.clear_requests(image_store::Consumer::Reader);
            return;
        }
        // Retain the visible covers for the reverse transition while the Gallery reader is open.
        if self.gallery.document_origin.is_none() {
            store.clear_requests(image_store::Consumer::Gallery);
        }
        let mut urls = self
            .reader
            .selected
            .as_ref()
            .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
            .map(|document| {
                let raw = self
                    .reader
                    .sources
                    .get(&document.id)
                    .filter(|_| {
                        !document.is_transcript()
                            || (self.reader.transcript_open && !self.ai.show_cleaned)
                    })
                    .filter(|(key, _)| key == &document.source_key)
                    .map(|(_, raw)| raw.as_str())
                    .unwrap_or("");
                let mut urls = assets::requested_urls(document, raw);
                if let Some(key) = self.imported_image_key(document) {
                    urls.insert(0, key);
                }
                if let Some(avatar) = self.x_card_avatar(document) {
                    urls.insert(0, avatar);
                }
                urls
            })
            .unwrap_or_default();
        if let Some(preview) = self.reader.selected.as_deref()
            .and_then(|id| self.library.document(id))
            .and_then(|document| self.reader.x_previews.get(document))
        {
            let presentation = &preview.post.presentation;
            if let Some(cover) = presentation.cover() {
                urls.push(assets::x_image_key(&cover.url));
            }
            urls.extend(presentation.images.iter().skip(1).map(|image| assets::x_image_key(&image.url)));
        }
        if !self.library.trash && self.shell.sources.is_open() {
            urls.extend(self.reader.x_previews.list_visible.iter()
                .filter_map(|id| self.library.document(id))
                .filter_map(|document| self.reader.x_previews.get(document))
                .filter_map(|preview| preview.post.presentation.cover())
                .take(8)
                .map(|image| assets::x_image_key(&image.url)));
        }
        if self.annotations.open && let Some(notes) = &self.annotations.document_notes {
            urls.extend(notes.images.iter().filter(|url| ui::http_host(url).is_some()).cloned());
        }
        if let Some(key) = self.book_cover_image_key() {
            urls.insert(0, key);
        }
        store.set_requests(
            image_store::Consumer::Reader,
            urls.into_iter().map(image_store::Key::original),
        );
        self.update_source();
    }
    pub(crate) fn original_url(&self) -> Option<&str> {
        self.reader
            .selected
            .as_ref()
            .and_then(|id| self.library.documents.iter().find(|d| &d.id == id))
            .and_then(|d| d.source_url.as_deref())
            .filter(|url| ui::http_host(url).is_some())
    }
}

impl State {
    pub(crate) fn book_cover_image_key(&self) -> Option<String> {
        let (id, key, book) = self.reader.book_outline.as_ref()?;
        let document = self.library.document(self.reader.selected.as_deref()?)?;
        (book.cover_start.is_some() && *id == document.id && *key == document.source_key)
            .then(|| assets::book_cover_key(id, key))
    }

    fn load_book_outline(&mut self, id: &str, key: &str) {
        if self.book_outline_is_current(id, key) {
            return;
        }
        self.reader.book_outline = None;
        let Some(cache) = self.library_cache() else { return; };
        let (id, key) = (id.to_owned(), key.to_owned());
        let worker = self.worker();
        std::thread::spawn(move || {
            if let Ok(Some(book)) = cache.access(&|| worker.active(), |s| s.read_book_outline(&id, &key))
                && book.available()
            {
                worker.send(Event::BookOutlineLoaded(id, key, book));
            }
        });
    }

    pub(crate) fn book_outline_is_current(&self, id: &str, key: &str) -> bool {
        self.reader.book_outline.as_ref().is_some_and(|(current, revision, _)| current == id && revision == key)
    }

    pub(crate) fn book_outline_received(&mut self, id: String, key: String, book: crate::book_outline::Presentation, tx: &mut Tx) {
        if self.reader.selected.as_deref() != Some(id.as_str())
            || !book.available()
            || !self.library.documents.iter().any(|doc| doc.id == id && doc.source_key == key && doc.trashed_at.is_none())
            || self.reader.book_outline.as_ref().is_some_and(|(current, revision, saved)|
                *current == id && *revision == key && *saved == book)
        {
            return;
        }
        self.reader.book_outline = Some((id, key, book));
        self.request_reader_images();
        if self.images.is_none() {
            self.update_source();
        }
        tx.instant();
    }

    pub(crate) fn pdf_reading(&self, document: &crate::Document) -> Option<&crate::pdf_import::Metadata> {
        let (id, key, presentation) = self.reader.book_outline.as_ref()?;
        if *id != document.id || *key != document.source_key {
            return None;
        }
        presentation.pdf.as_ref().filter(|pdf| pdf.supported())
    }

    pub(crate) fn pdf_search_page(&self, document: &crate::Document) -> Option<usize> {
        let anchor = self.active_search_passage()?;
        let (key, source) = self.reader.sources.get(&document.id)?;
        if *key != document.source_key {
            return None;
        }
        self.pdf_reading(document)?.page_at(source, anchor.range.start)
    }

    pub(crate) fn source_received(
        &mut self,
        id: String,
        key: String,
        content: String,
        tx: &mut Tx,
    ) {
        if self
            .library
            .documents
            .iter()
            .any(|d| d.id == id && d.source_key == key)
        {
            self.invalidate_source_search();
            self.capture.imports.remove(&id);
            self.reader.source_requests.remove(&format!("{id}:{key}"));
            self.reader.source_pending.remove(&format!("{id}:{key}"));
            self.insert_source(id.clone(), key, content);
            if self.reader.selected.as_ref() == Some(&id) {
                tx.instant();
                self.update_source();
                self.request_reader_images();
            }
        }
    }
}

impl State {
    pub(crate) fn source_downloading(&mut self, id: String, key: String) {
        if self.reader.selected.as_ref() == Some(&id)
            && self.reader.source.is_none()
            && self
                .library
                .documents
                .iter()
                .any(|d| d.id == id && d.source_key == key)
        {
            self.reader.fetching_source = true;
        }
    }
}

impl State {
    pub(crate) fn source_unavailable(&mut self, id: String, key: String, preview_only: bool) {
        self.reader.source_requests.remove(&format!("{id}:{key}"));
        if !self
            .library
            .documents
            .iter()
            .any(|d| d.id == id && d.source_key == key)
            || self
                .reader
                .sources
                .get(&id)
                .is_some_and(|(saved_key, _)| saved_key == &key)
        {
            return;
        }
        self.invalidate_source_search();
        self.reader
            .source_pending
            .insert(format!("{id}:{key}"), preview_only);
        if self.reader.selected.as_ref() == Some(&id) {
            self.update_source();
        }
    }
}

impl State {
    pub(crate) fn source_failed(&mut self, id: String, key: String, error: ApiError) {
        self.invalidate_source_search();
        self.reader.source_requests.remove(&format!("{id}:{key}"));
        if matches!(error, ApiError::Unauthorized) {
            self.fail(error);
        } else if self.reader.selected.as_ref() == Some(&id)
            && self.reader.source.is_none()
            && self
                .library
                .documents
                .iter()
                .any(|document| document.id == id && document.source_key == key)
        {
            self.reader.loading_reading = false;
            self.reader.fetching_source = false;
            self.sync.offline = matches!(error, ApiError::Network);
            self.reader.error = Some(error.message());
        }
    }
}

impl State {
    pub(crate) fn poll_reading(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        self.restore_reading(tx);
        if Instant::now() >= self.reading.next_save {
            self.checkpoint_reading();
            self.reading.next_save = Instant::now() + Duration::from_millis(500);
            if let Some(error) = self
                .reading
                .writer
                .as_ref()
                .and_then(reading::Writer::error)
            {
                self.error = Some(error);
                changed = true;
            }
        }
        if !self.demo {
            tx.wake_after(
                self.reading
                    .next_save
                    .saturating_duration_since(Instant::now()),
            );
        }
        changed
    }
}
