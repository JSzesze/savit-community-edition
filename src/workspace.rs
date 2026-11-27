//! Workspace navigation and selection restoration.
use crate::{Event, SearchState, State, library_filter::LibraryFilter};
use rune::Tx;
use std::{cell::Cell, rc::Rc, sync::atomic::Ordering};

impl State {
    pub(crate) fn switch_workspace(&mut self, workspace: Option<String>, tx: &mut Tx) {
        self.switch_library_scope(workspace, None, tx);
    }
    pub(crate) fn switch_collection(&mut self, collection: Option<String>, tx: &mut Tx) {
        let workspace = match &collection {
            Some(id) => match self.library.collections.iter().find(|c| &c.id == id) {
                Some(c) => Some(c.workspace_id.clone()),
                None => return,
            },
            None => self.library.workspace.clone(),
        };
        self.switch_library_scope(workspace, collection, tx);
    }
    pub(crate) fn switch_library_filter(&mut self, filter: LibraryFilter, tx: &mut Tx) {
        self.quick.clear_return();
        self.switch_library_destination(self.library.workspace.clone(), None, Some(filter), true, tx);
    }

    pub(crate) fn switch_library_scope(
        &mut self,
        workspace: Option<String>,
        collection: Option<String>,
        tx: &mut Tx,
    ) {
        self.quick.clear_return();
        self.switch_library_destination(workspace, collection, None, true, tx);
    }

    pub(crate) fn switch_library_destination(
        &mut self,
        workspace: Option<String>,
        collection: Option<String>,
        filter: Option<LibraryFilter>,
        remember: bool,
        tx: &mut Tx,
    ) {
        if workspace
            .as_ref()
            .is_some_and(|id| !self.library.workspaces.iter().any(|w| &w.id == id))
        {
            return;
        }
        self.gallery.grouping.clear_gesture();
        self.checkpoint_reading();
        self.gallery
            .offsets
            .insert(self.library.scope(), self.gallery.scroll.get());
        self.reading.user_changed = true;
        self.reading.pending = None;
        self.reading.pending_list = None;
        self.reader.selected = None;
        self.gallery.clear_document();
        self.gallery.clear_collection();
        tx.instant();
        self.close_menus();
        self.library.workspace_open = false;
        self.library.trash = false;
        self.library.workspace_changed = true;
        self.library.workspace = workspace.clone();
        self.library.collection = collection.clone();
        self.library.filter = filter;
        self.gallery.scroll = Rc::new(Cell::new(
            self.gallery
                .offsets
                .get(&self.library.scope())
                .copied()
                .unwrap_or_default(),
        ));
        self.gallery.reading = false;
        self.gallery.pending_focus = None;
        self.gallery.pending_restore = true;
        self.gallery.restore_by_keys = tx.by_keys();
        self.library.scroll.set([0.0; 2]);
        self.library.pending_list_focus = None;
        self.search = SearchState::default();
        self.show_library(tx);
        self.reconcile_workspace();
        self.restore_reading(tx);
        if self.demo || !remember {
            return;
        }
        let generation = self.library.workspace_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(cache) = self.library_cache() {
            let worker = self.worker();
            let epoch = self.library.workspace_epoch.clone();
            self.library
                .workspace_saves
                .0
                .retain(|save| !save.is_finished());
            self.library
                .workspace_saves
                .0
                .push(std::thread::spawn(move || {
                    let result = cache.access(
                        &|| worker.active() && epoch.load(Ordering::SeqCst) == generation,
                        |s| {
                            s.save_selected_workspace(workspace.as_deref())?;
                            s.save_selected_collection(collection.as_deref())
                        },
                    );
                    if let Err(error) = result {
                        worker.send(Event::Failed(error));
                    }
                }));
        }
    }
    pub(crate) fn remembered_document(&self) -> Option<String> {
        self.reading
            .positions
            .get(&self.library.scope())
            .and_then(|p| p.document.as_ref())
            .filter(|id| self.library.visible_documents().any(|d| &d.id == *id))
            .cloned()
    }
    pub(crate) fn reconcile_workspace(&mut self) {
        if let Some(id) = self.remembered_document() {
            if self.reader.selected.as_ref() != Some(&id) {
                self.restore_selection(id);
            }
            return;
        }
        if self
            .reader
            .selected
            .as_ref()
            .is_some_and(|id| self.library.visible_documents().any(|d| &d.id == id))
        {
            return;
        }

        self.reader.selected = None;
        self.reader.source = None;

        self.reader.scroll.set([0.0; 2]);
        self.reader.loading_reading = false;
        let first = self
            .library
            .visible_documents()
            .next()
            .map(|d| d.id.clone());
        if let Some(id) = first {
            self.restore_selection(id);
        }
        self.request_reader_images();
    }
    /// A saved list offset belongs to entering a workspace or restoring a session,
    /// not to changing the source inside an already mounted list.
    pub(crate) fn restore_selection(&mut self, id: String) {
        let offset = self
            .reading
            .positions
            .get(&self.library.scope())
            .map(|position| position.list)
            .unwrap_or([0.0; 2]);
        self.library.scroll.set(offset);
        self.reading.pending_list = Some(offset);
        self.select(id);
    }
    pub(crate) fn relative_source(&self, delta: isize) -> Option<String> {
        let index =
            self.matching_documents()
                .position(|d| Some(&d.id) == self.reader.selected.as_ref())? as isize
                + delta;
        if index < 0 {
            return None;
        }
        self.matching_documents()
            .nth(index as usize)
            .map(|d| d.id.clone())
    }
    pub(crate) fn select_relative(&mut self, delta: isize) {
        if let Some(id) = self.relative_source(delta) {
            self.select(id);
        }
    }
}
