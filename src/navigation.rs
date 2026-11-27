//! Shell navigation and presentation preferences.
use crate::{
    State, gallery::CollectionOrigin, image_store, layout::LibraryView,
    library_filter::LibraryFilter, state::Page, theme, thumbnails,
};
use rune::Tx;
use std::{cell::Cell, rc::Rc, sync::Arc};

pub(crate) fn animate_shell_panes(tx: &mut Tx) {
    tx.animated();
    tx.motion(theme::pane_spring());
}

impl State {
    pub(crate) fn navigation_collapsed(&self) -> bool {
        self.shell
            .navigation_collapsed
            .unwrap_or_else(|| self.library.collections.is_empty())
    }

    pub(crate) fn navigation_width(&self) -> f32 {
        if self.navigation_collapsed() {
            crate::layout::NAVIGATION_WIDTH
        } else {
            crate::layout::COLLECTION_NAVIGATION_WIDTH
        }
    }

    pub(crate) fn is_gallery(&self) -> bool {
        self.page == Page::Library
            && self.shell.library_view == LibraryView::Gallery
            && !self.gallery.reading
    }
    pub(crate) fn follow_gallery_breadcrumb(&mut self, tx: &mut Tx) {
        let root_document = self.gallery.reading
            && self.library.active_folder_id().is_none()
            && !self.library.trash;
        if root_document || (self.is_gallery() && self.can_go_back_to_collections()) {
            self.back_from_gallery(tx);
        } else {
            self.show_gallery_home(tx);
        }
    }

    pub(crate) fn show_gallery_home(&mut self, tx: &mut Tx) {
        let folder = self
            .gallery
            .collection_origin
            .as_ref()
            .filter(|origin| {
                self.is_gallery()
                    && self.can_go_back_to_collections()
                    && origin.workspace == self.library.workspace
            })
            .map(|origin| origin.id.clone());
        if self.shell.library_view != LibraryView::Gallery {
            self.shell.library_view = LibraryView::Gallery;
            self.save_layout();
        }
        self.search = Default::default();
        self.show_library_home(tx);
        if let Some(folder) = folder {
            self.restore_gallery_for_zoom(tx);
            tx.focus(format!("gallery-collection-{folder}"), tx.by_keys());
        }
    }

    pub(crate) fn show_scoped_sources(&mut self, tx: &mut Tx) {
        if !self.is_gallery() || self.library.active_folder_id().is_none() {
            return;
        }
        let selected = self
            .reader
            .selected
            .as_ref()
            .filter(|id| self.matching_documents().any(|doc| &doc.id == *id))
            .cloned()
            .or_else(|| self.matching_documents().next().map(|doc| doc.id.clone()));
        self.shell.sources.set_open(true);
        self.save_layout();
        if let Some(id) = selected {
            self.open_gallery_document(id, tx);
        } else {
            self.gallery.reading = true;
            self.show_library(tx);
            tx.instant();
        }
        self.gallery.clear_document();
        tx.focus("sources-toggle", tx.by_keys());
    }

    pub(crate) fn show_library_home(&mut self, tx: &mut Tx) {
        self.quick.clear_return();
        if self.library.collection.is_some() || self.library.filter.is_some() {
            self.switch_collection(None, tx);
        }
        if self.library.trash {
            self.library.trash = false;
            self.search = Default::default();
            self.reader.selected = None;
            self.reader.source = None;
            self.reconcile_workspace();
        }
        if self.shell.library_view == LibraryView::Gallery {
            self.show_gallery(tx);
        } else {
            self.show_library(tx);
        }
    }

    pub(crate) fn set_library_view(&mut self, view: LibraryView, tx: &mut Tx) {
        if view == LibraryView::Gallery {
            self.park_youtube();
        }
        let opens_reader_list = view == LibraryView::List
            && self.page == Page::Library
            && !self.is_gallery()
            && !self.shell.sources.is_open();
        self.close_menus();
        self.dismiss_unfurl();
        self.checkpoint_reading();
        self.gallery.reading = false;
        self.gallery.clear_document();
        self.gallery.pending_focus = None;
        self.shell.library_view = view;
        self.gallery.grouping.clear_gesture();
        self.library.pending_list_focus = None;
        if view == LibraryView::List {
            self.shell.sources.set_open(true);
        }
        self.gallery.pending_restore = view == LibraryView::Gallery;
        self.gallery.restore_by_keys = tx.by_keys();
        self.save_layout();
        self.show_library_at_selection(tx, view == LibraryView::List);
        if opens_reader_list {
            animate_shell_panes(tx);
        } else {
            tx.instant();
        }
    }
    pub(crate) fn show_gallery(&mut self, tx: &mut Tx) {
        self.park_youtube();
        self.library.pending_list_focus = None;
        self.close_menus();
        self.checkpoint_reading();
        self.page = Page::Library;
        self.gallery.reading = false;
        self.gallery.clear_document();
        self.request_list_icons();
        self.gallery.pending_restore = true;
        self.gallery.restore_by_keys = tx.by_keys();
        self.gallery.image_style = None;
        self.request_reader_images();
        if let Some(id) = &self.reader.selected {
            tx.focus(format!("gallery-doc-{id}"), tx.by_keys());
        }
        tx.instant();
    }
    pub(crate) fn open_gallery_document(&mut self, id: String, tx: &mut Tx) {
        if !self
            .library
            .visible_documents()
            .any(|d| d.id == id && self.matches_search(d))
        {
            return;
        }
        self.gallery
            .offsets
            .insert(self.library.scope(), self.gallery.scroll.get());
        self.gallery.reading = true;
        self.gallery.sources_enter_with_reader = self.shell.sources.is_open();
        self.gallery.document_origin = Some(id.clone());
        self.reading.user_changed = true;
        self.select(id.clone());
        let match_id = crate::gallery::document_match(&self.library.scope(), &id);
        let mut zoom = self.gallery.document_zoom.take()
            .filter(|zoom| zoom.returning && zoom.matches(&match_id))
            .unwrap_or_else(|| crate::gallery::DocumentZoom::new(match_id, self.gallery.surface_progress.clone()));
        zoom.follow(false, tx);
        self.gallery.document_zoom = Some(zoom);
        self.restore_reading(tx);
        tx.restore_scroll(self.selected_reader_key(), self.reader.scroll.get());
        tx.scroll_into_view_in("library-scroll", format!("doc-{id}"));
        tx.focus(self.selected_reader_key(), tx.by_keys());
        tx.animated();
        tx.unclipped_flights();
    }
    pub(crate) fn open_gallery_collection(&mut self, id: String, tx: &mut Tx) {
        let workspace = self.library.workspace.clone();
        let progress = self.gallery.collection_progress.clone();
        self.switch_collection(Some(id.clone()), tx);
        self.finish_opening_gallery_folder(id, workspace, progress, tx);
    }
    pub(crate) fn open_gallery_filter(&mut self, filter: LibraryFilter, tx: &mut Tx) {
        let workspace = self.library.workspace.clone();
        let progress = self.gallery.collection_progress.clone();
        self.switch_library_filter(filter, tx);
        self.finish_opening_gallery_folder(filter.id.into(), workspace, progress, tx);
    }
    fn finish_opening_gallery_folder(
        &mut self,
        id: String,
        workspace: Option<String>,
        progress: rune::FlightProgress,
        tx: &mut Tx,
    ) {
        if self.is_gallery() && self.library.active_folder_id() == Some(id.as_str()) {
            tx.follow_matched_progress([crate::gallery::collection_match(&id)], &progress, 1.0);
            self.gallery.collection_progress = progress;
            self.gallery.collection_origin = Some(CollectionOrigin { id, workspace });
            self.restore_gallery_for_zoom(tx);
            tx.focus("breadcrumb-gallery", tx.by_keys());
        }
    }
    pub(crate) fn can_go_back_to_collections(&self) -> bool {
        self.gallery
            .collection_origin
            .as_ref()
            .is_some_and(|origin| self.library.active_folder_id() == Some(origin.id.as_str()))
    }
    pub(crate) fn can_go_back(&self) -> bool {
        self.page == Page::Library
            && (self.quick.can_return()
                || self.gallery.reading
                || (self.is_gallery() && self.library.active_folder_id().is_some()))
    }

    pub(crate) fn go_back(&mut self, tx: &mut Tx) {
        if !self.return_to_quick_search(tx) {
            self.back_from_gallery(tx);
        }
    }

    pub(crate) fn back_from_gallery(&mut self, tx: &mut Tx) {
        self.quick.clear_return();
        if self.gallery.reading {
            let origin = self.gallery.document_origin.take();
            let zoom = self.gallery.document_zoom.take();
            self.show_gallery(tx);
            if let Some(mut zoom) = zoom
                && origin.as_ref().is_some_and(|id| {
                    zoom.matches(&crate::gallery::document_match(&self.library.scope(), id))
                })
            {
                self.gallery.surface_progress = zoom.progress.clone();
                zoom.follow(true, tx);
                self.gallery.document_zoom = Some(zoom);
            }
            if let Some(id) = origin {
                if let Some(&offset) = self.gallery.offsets.get(&self.library.scope()) {
                    self.gallery.scroll = Rc::new(Cell::new(offset));
                }
                tx.focus(format!("gallery-doc-{id}"), tx.by_keys());
            } else if self.library.active_folder_id().is_some() {
                tx.focus("gallery-show-sources", tx.by_keys());
            }
            self.restore_gallery_for_zoom(tx);
        } else if self.can_go_back_to_collections()
            && let Some(origin) = self.gallery.collection_origin.take()
        {
            let progress = self.gallery.collection_progress.clone();
            let workspace = origin
                .workspace
                .filter(|id| self.library.workspaces.iter().any(|w| w.id == *id));
            self.switch_library_scope(workspace, None, tx);
            tx.follow_matched_progress([crate::gallery::collection_match(&origin.id)], &progress, 0.0);
            self.gallery.collection_progress = progress;
            self.restore_gallery_for_zoom(tx);
            tx.focus(format!("gallery-collection-{}", origin.id), tx.by_keys());
        } else if self.library.active_folder_id().is_some() {
            self.show_gallery_home(tx);
        }
    }
    fn restore_gallery_for_zoom(&mut self, tx: &mut Tx) {
        // Seed the destination before the virtual viewport mounts and Rune pairs the covers.
        self.gallery.pending_restore = false;
        tx.restore_scroll("gallery-scroll", self.gallery.scroll.get());
        tx.animated();
        tx.unclipped_flights();
    }
    pub(crate) fn set_gallery_dither(&mut self, dither: bool, tx: &mut Tx) {
        if self.shell.gallery_dither == dither {
            return;
        }
        self.shell.gallery_dither = dither;
        self.gallery.image_style = None;
        self.save_layout();
        tx.instant();
    }
    pub(crate) fn ensure_image_store(&mut self) {
        if self.images.is_none()
            && !self.demo
            && !self.connection.busy
            && let Some(cache) = self.library_cache()
        {
            self.images = Some(image_store::Store::new(
                cache,
                self.worker(),
                self.waker.clone().unwrap_or_else(|| Arc::new(|| {})),
                self.connection.session.clone(),
            ));
        }
    }
    pub(crate) fn image_snapshot(&self, url: &str) -> image_store::Snapshot {
        self.images
            .as_ref()
            .map(|store| store.get_snapshot(&image_store::Key::original(url)))
            .unwrap_or_default()
    }
    pub(crate) fn request_gallery_images(&mut self, ids: Vec<String>, style: thumbnails::Style) {
        self.gallery.image_style = Some(style);
        self.request_local_link_artwork();
        self.ensure_image_store();
        let Some(store) = &self.images else {
            return;
        };
        store.clear_requests(image_store::Consumer::Reader);
        let folder_images = !self.library.trash
            && self.library.active_folder_id().is_none()
            && self.search.edit.text.trim().is_empty();
        let folder = self.library.filter_documents(LibraryFilter::IMAGES).take(
            if folder_images { crate::gallery::FOLDER_PREVIEW_COUNT } else { 0 },
        );
        let documents = ids.iter().filter_map(|id| {
            self.library
                .visible_documents()
                .find(|d| &d.id == id && self.matches_search(d))
        });
        let mut seen = std::collections::HashSet::new();
        let avatars = documents.clone().filter_map(|document| {
            self.x_card_avatar(document).map(image_store::Key::original)
        });
        let keys = folder.chain(documents)
            .filter_map(|document| {
                self.imported_image_key(document)
                    .map(image_store::Key::original)
                    .or_else(|| {
                        let cover = self.reader.x_previews.get(document)?.post.presentation.cover()?;
                        Some(image_store::Key::original(crate::assets::x_image_key(&cover.url)))
                    })
                    .or_else(|| document.thumbnail_url.as_ref()
                        .map(|url| image_store::Key::thumbnail(
                            url.clone(),
                            crate::gallery::artwork_style(document, style),
                        )))
            })
            .chain(avatars)
            .filter(|key| seen.insert(key.clone()));
        store.set_requests(image_store::Consumer::Gallery, keys);
    }
    pub(crate) fn open_settings(&mut self, tx: &mut Tx) {
        self.close_youtube();
        self.library.pending_list_focus = None;
        self.close_menus();
        self.dismiss_unfurl();
        self.checkpoint_reading();
        self.library.workspace_open = false;
        self.page = Page::Settings;
        self.request_list_icons();
        tx.focus("settings-toggle", tx.by_keys());
    }
    pub(crate) fn close_settings(&mut self, tx: &mut Tx) {
        self.show_library(tx);
        self.restore_reading(tx);
        tx.instant();
    }
    pub(crate) fn show_library(&mut self, tx: &mut Tx) {
        self.show_library_at_selection(tx, false);
    }
    pub(crate) fn show_library_at_selection(&mut self, tx: &mut Tx, reveal_selection: bool) {
        self.page = Page::Library;
        self.request_list_icons();
        self.request_reader_images();
        if self.is_gallery() {
            self.gallery.image_style = None;
            self.gallery.pending_restore = true;
            self.gallery.restore_by_keys = tx.by_keys();
            tx.focus("gallery-scroll", tx.by_keys());
            return;
        }
        if self.is_local_library() && self.reader.source.is_none()
            && let Some(id) = self.reader.selected.clone()
        {
            self.select(id);
        }
        if reveal_selection && let Some(id) = &self.reader.selected {
            // Rune gives explicit offsets priority over reveal requests. Choose
            // one, so restoring an old offset cannot hide a gallery selection.
            self.reading.pending_list = None;
            tx.scroll_into_view_in("library-scroll", format!("doc-{id}"));
        } else {
            let [x, y] = self.library.scroll.get();
            tx.scroll_to_instant("library-scroll", x, y);
        }
        if self.reader.selected.is_some() {
            let [x, y] = self.reader.scroll.get();
            tx.scroll_to_instant(self.selected_reader_key(), x, y);
        }
        tx.focus("settings-toggle", tx.by_keys());
    }
    pub(crate) fn set_appearance(&mut self, appearance: theme::Appearance) {
        self.appearance.set(theme::ThemeSettings {
            appearance,
            ..self.appearance.settings
        });
    }
    pub(crate) fn set_theme_variant(&mut self, variant: theme::ThemeVariant) {
        self.appearance.set(theme::ThemeSettings {
            variant,
            ..self.appearance.settings
        });
    }
    pub(crate) fn save_layout(&mut self) {
        self.appearance.set_layout(self.shell.settings());
    }
}
