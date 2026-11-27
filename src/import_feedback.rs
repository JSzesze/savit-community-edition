//! Session-scoped presentation receipts. Pending sources never enter the synced Library.
use crate::{Document, State};
use rune::Tx;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Phase {
    Queued,
    Staging,
    Reading,
    Uploading,
    SavingLink,
    Extracting,
    Offline,
    Failed,
    Discarding,
    Ready,
}

impl Phase {
    pub(crate) fn label(self, link: bool) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Staging => "Saving on this Mac…",
            Self::Reading => "Reading on this Mac…",
            Self::Uploading => "Uploading…",
            Self::SavingLink => "Saving link…",
            Self::Extracting if link => "Getting article…",
            Self::Extracting => "Extracting text…",
            Self::Offline => "Waiting for connection",
            Self::Failed => "Import failed",
            Self::Discarding => "Discarding…",
            Self::Ready => "Ready",
        }
    }

    pub(crate) fn terminal(self) -> bool {
        matches!(self, Self::Failed | Self::Ready)
    }
}

#[derive(Clone)]
pub(crate) enum Source {
    File,
    Link {
        url: String,
        request: Option<String>,
        action: crate::capture::LinkAction,
        background: bool,
    },
}

#[derive(Clone)]
pub(crate) struct Receipt {
    pub id: String,
    pub batch: u64,
    pub workspace: String,
    pub title: String,
    pub source: Source,
    pub phase: Phase,
    pub error: Option<String>,
    pub document: Option<String>,
    pub retryable: bool,
}

impl Receipt {
    pub(crate) fn is_link(&self) -> bool {
        matches!(self.source, Source::Link { .. })
    }

    pub(crate) fn status_label(&self) -> &'static str {
        if self.phase == Phase::Extracting
            && matches!(&self.source, Source::Link { url, .. } if crate::local_links::is_youtube(url))
        {
            return "Getting transcript…";
        }
        self.phase.label(self.is_link())
    }
}

#[derive(Default)]
pub(crate) struct Feedback {
    pub entries: Vec<Receipt>,
    by_document: HashMap<String, String>,
    indices: HashMap<String, usize>,
    next_batch: u64,
    pub notice: Option<u64>,
    pub rejection: Option<(String, String)>,
    notice_due: Option<f64>,
}

impl Feedback {
    pub(crate) fn begin_batch(&mut self) -> u64 {
        self.next_batch += 1;
        self.next_batch
    }

    pub(crate) fn notify(&mut self, batch: u64) {
        self.notice = Some(batch);
        self.notice_due = None;
    }

    pub(crate) fn dismiss(&mut self) {
        self.notice = None;
        self.notice_due = None;
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Receipt> {
        self.entries.get(*self.indices.get(id)?)
    }

    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut Receipt> {
        self.entries.get_mut(*self.indices.get(id)?)
    }

    pub(crate) fn document_receipt(&self, id: &str) -> Option<&Receipt> {
        self.get(self.by_document.get(id)?)
    }

    pub(crate) fn add(&mut self, receipt: Receipt) {
        self.indices.insert(receipt.id.clone(), self.entries.len());
        self.entries.push(receipt);
    }

    pub(crate) fn remove_pending(&mut self, id: &str) {
        let Some(index) = self.indices.remove(id) else {
            return;
        };
        let removed = self.entries.remove(index);
        debug_assert!(removed.document.is_none());
        for (position, entry) in self.entries.iter().enumerate().skip(index) {
            self.indices.insert(entry.id.clone(), position);
        }
        if self.notice == Some(removed.batch)
            && !self.entries.iter().any(|entry| entry.batch == removed.batch)
        {
            self.dismiss();
        }
    }

    pub(crate) fn find_link(
        &self,
        url: &str,
        workspace: &str,
        action: crate::capture::LinkAction,
    ) -> Option<&Receipt> {
        self.entries.iter().rev().find(|entry| {
            entry.workspace == workspace
                && entry.document.is_none()
                && matches!(&entry.source, Source::Link { url: old, action: old_action, .. } if url == old && action == *old_action)
        })
    }

    pub(crate) fn prepared(&mut self, id: &str, document: String) {
        if self.get(id).is_some() {
            self.by_document.insert(document, id.to_owned());
        }
    }

    pub(crate) fn acknowledge(&mut self, id: &str, document: &Document, phase: Phase) {
        if let Some(entry) = self.get_mut(id) {
            entry.document = Some(document.id.clone());
            entry.phase = phase;
            entry.error = None;
            entry.retryable = false;
            self.by_document.insert(document.id.clone(), id.to_owned());
        }
    }

    pub(crate) fn set(&mut self, id: &str, phase: Phase, error: Option<String>, retryable: bool) {
        if let Some(entry) = self.get_mut(id) {
            entry.phase = phase;
            entry.error = error;
            entry.retryable = retryable;
        }
    }

    pub(crate) fn poll(&mut self, tx: &mut Tx) -> bool {
        let Some(batch) = self.notice else {
            return false;
        };
        let complete = self
            .entries
            .iter()
            .filter(|entry| entry.batch == batch)
            .all(|entry| entry.phase == Phase::Ready);
        if !complete {
            self.notice_due = None;
            return false;
        }
        let now = tx.clock();
        let due = *self.notice_due.get_or_insert(now + 3.0);
        if now >= due {
            self.dismiss();
            tx.animated();
            true
        } else {
            tx.wake_at(due);
            false
        }
    }
}

pub(crate) enum LibraryEntry<'a> {
    Pending(&'a Receipt),
    Document(&'a Document, Option<&'a Receipt>),
}

impl LibraryEntry<'_> {
    pub(crate) fn key(&self) -> &str {
        match self {
            Self::Pending(receipt) | Self::Document(_, Some(receipt)) => &receipt.id,
            Self::Document(document, None) => &document.id,
        }
    }
}

impl State {
    /// A receipt's slot remains in place when its acknowledged document replaces it.
    /// Filters continue to use real document metadata.
    pub(crate) fn library_entries(&self) -> Vec<LibraryEntry<'_>> {
        let plain = !self.library.trash
            && self.library.active_folder_id().is_none()
            && self.search.edit.text.trim().is_empty();
        let active_batches: HashSet<_> = self
            .import_feedback
            .entries
            .iter()
            .filter(|receipt| !receipt.phase.terminal() || receipt.document.is_none())
            .map(|receipt| receipt.batch)
            .chain(self.import_feedback.notice)
            .collect();
        let mut entries = Vec::new();
        if plain {
            let mut pinned: Vec<_> = self
                .import_feedback
                .entries
                .iter()
                .rev()
                .filter(|receipt| active_batches.contains(&receipt.batch))
                .collect();
            // Keep the incoming order within each batch while showing the newest batch first.
            pinned.sort_by(|a, b| b.batch.cmp(&a.batch).then(a.id.cmp(&b.id)));
            for receipt in pinned {
                if self
                    .library
                    .workspace
                    .as_ref()
                    .is_some_and(|id| id != &receipt.workspace)
                    || !active_batches.contains(&receipt.batch)
                {
                    continue;
                }
                if let Some(id) = &receipt.document {
                    if let Some(document) = self.library.document(id)
                        && self.library.visible(document)
                        && self.import_feedback.by_document.get(id) == Some(&receipt.id)
                    {
                        entries.push(LibraryEntry::Document(document, Some(receipt)));
                    }
                } else {
                    entries.push(LibraryEntry::Pending(receipt));
                }
            }
        }
        entries.extend(self.matching_documents().filter_map(|document| {
            let receipt = self.import_feedback.document_receipt(&document.id);
            if receipt.is_some_and(|receipt| {
                receipt.document.is_none() || (plain && active_batches.contains(&receipt.batch))
            }) {
                return None;
            }
            Some(LibraryEntry::Document(document, receipt))
        }));
        entries
    }

    pub(crate) fn show_import(&mut self, id: &str, tx: &mut Tx) {
        let Some(receipt) = self.import_feedback.get(id) else {
            return;
        };
        let workspace = receipt.workspace.clone();
        let target = receipt.document.clone();
        self.show_library_home(tx);
        if self.library.workspace.as_deref() != Some(&workspace) {
            self.switch_workspace(Some(workspace), tx);
        }
        self.search = Default::default();
        self.import_feedback.dismiss();
        if self.shell.library_view == crate::layout::LibraryView::Gallery {
            self.show_gallery(tx);
            self.gallery.pending_restore = false;
            if !self.gallery_entries().iter().any(|entry| entry.key() == id)
                && let Some(target) = target.as_ref().and_then(|id| self.library.document(id))
                && let Some(collection) = self
                    .library
                    .collections
                    .iter()
                    .find(|c| c.query.assigns(&target.id) && c.includes(target))
            {
                self.open_gallery_collection(collection.id.clone(), tx);
                self.gallery.pending_restore = false;
            }
            if let Some(row) = crate::gallery::entry_row(self, |entry| entry.key() == id) {
                tx.scroll_into_view_in("gallery-scroll", row);
            }
        } else {
            self.reveal_pasted_link(tx);
            if let Some(target) = target {
                self.focus_list_document(target, tx);
            } else {
                tx.scroll_into_view_in("library-scroll", format!("doc-{id}"));
            }
        }
    }
}
