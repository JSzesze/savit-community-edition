//! Transient document actions. Context targeting never changes reader selection.
use crate::{State, state::Page};
use rune::{PointerPress, Tx};

pub(crate) struct DocumentMenu {
    pub id: String,
    pub origin: String,
    pub point: PointerPress,
}

impl State {
    pub(crate) fn open_document_menu(
        &mut self,
        id: String,
        origin: String,
        point: PointerPress,
        tx: &mut Tx,
    ) {
        if self.page != Page::Library
            || !self
                .library
                .visible_documents()
                .any(|d| d.id == id && self.matches_search(d))
        {
            return;
        }
        self.dismiss_unfurl();
        self.reader.related_preview = None;
        self.library.workspace_open = false;
        self.info.open = false;
        self.info.tag_open = false;
        self.info.workspace_open = false;
        self.document_menu = Some(DocumentMenu { id, origin, point });
        if tx.by_keys() {
            tx.focus("document-actions-item0", true);
        }
        tx.instant();
    }

    pub(crate) fn close_menus(&mut self) {
        self.gallery.add_menu_open = false;
        self.document_menu = None;
        self.info.open = false;
        self.info.tag_open = false;
        self.info.workspace_open = false;
    }

    pub(crate) fn validate_document_menu(&mut self) -> bool {
        let stale = self.document_menu.as_ref().is_some_and(|menu| {
            self.page != Page::Library
                || !self
                    .library
                    .visible_documents()
                    .any(|d| d.id == menu.id && self.matches_search(d))
        });
        if stale {
            self.document_menu = None;
        }
        stale
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DocumentAction {
    Read,
    Original,
    CopyLink,
    CopyTitle,
}

impl DocumentAction {
    pub fn run(self, state: &mut State, id: &str, tx: &mut Tx) {
        state.close_menus();
        tx.instant();
        // Resolve again: sync or a workspace change may have invalidated the target.
        let Some(document) = state
            .library
            .visible_documents()
            .find(|d| d.id == id)
            .cloned()
        else {
            return;
        };
        match self {
            Self::Read => {
                if state.is_gallery() {
                    state.open_gallery_document(document.id, tx);
                } else {
                    state.reading.user_changed = true;
                    state.select(document.id.clone());
                    state.restore_reading(tx);
                    tx.focus(format!("source-scroll-{}", document.id), tx.by_keys());
                }
            }
            Self::Original => state.open_document_original(&document.id, tx),
            Self::CopyLink => {
                if let Some(url) = source_url(&document) {
                    tx.copy(url);
                }
            }
            Self::CopyTitle => tx.copy(if document.title.trim().is_empty() {
                "Untitled source"
            } else {
                &document.title
            }),
        }
    }
}

pub(crate) fn source_url(document: &crate::Document) -> Option<&str> {
    document
        .source_url
        .as_deref()
        .filter(|url| crate::related_links::canonical(url).is_some())
}
