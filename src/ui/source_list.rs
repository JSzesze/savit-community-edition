//! Virtual source rows keep authored geometry and document identity independent of mounting.
use crate::{Document, State, import_feedback::LibraryEntry, theme::ResolvedTheme};
use rune::{El, GrowthSpec, Key, KeyEvent, Mods, Spring, Tx, col, text};
use std::{
    cell::RefCell,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    rc::Rc,
};

struct Row {
    key: String,
    height: f32,
    position: usize,
    content: Content,
}
enum Content {
    Heading { label: String, first: bool },
    Document(Document, Option<String>),
    Pending(String),
}

#[derive(Default)]
pub(crate) struct SourceListCache(RefCell<Option<(u64, Rc<Model>)>>);

struct Model {
    rows: Vec<Row>,
    estimates: Rc<[f32]>,
    version: u64,
    count: usize,
}

fn model(state: &State, theme: &'static ResolvedTheme) -> Rc<Model> {
    let groups = crate::date_groups::Groups::now();
    let mut fingerprint = DefaultHasher::new();
    (theme as *const ResolvedTheme as usize).hash(&mut fingerprint);
    groups.today().hash(&mut fingerprint);
    let entries = state.library_entries();
    for entry in &entries {
        entry.key().hash(&mut fingerprint);
        let LibraryEntry::Document(document, _) = entry else {
            continue;
        };
        document.id.hash(&mut fingerprint);
        document.title.hash(&mut fingerprint);
        crate::x_bookmark_reader::is_x_bookmark(&document.source_key).hash(&mut fingerprint);
        document.kind.hash(&mut fingerprint);
        document.source_url.hash(&mut fingerprint);
        document.thumbnail_url.hash(&mut fingerprint);
        document.created_at.hash(&mut fingerprint);
        state
            .capture
            .imports
            .get(&document.id)
            .is_some_and(crate::capture::Import::loading)
            .hash(&mut fingerprint);
    }
    let fingerprint = fingerprint.finish();
    if let Some((_, model)) = state
        .source_list
        .0
        .borrow()
        .as_ref()
        .filter(|(previous, _)| *previous == fingerprint)
    {
        return model.clone();
    }
    let mut previous_group = String::new();
    let mut rows = Vec::new();
    let mut count = 0;
    for entry in entries {
        let (group, height, content, key) = match entry {
            LibraryEntry::Document(document, receipt) => (
                groups.heading(document.created_at),
                super::document_row::height(state, document, theme),
                Content::Document(document.clone(), receipt.map(|receipt| receipt.id.clone())),
                format!(
                    "doc-{}",
                    receipt.map_or(document.id.as_str(), |receipt| &receipt.id)
                ),
            ),
            LibraryEntry::Pending(receipt) => (
                "Today".into(),
                super::document_row::detailed_height(theme),
                Content::Pending(receipt.id.clone()),
                format!("doc-{}", receipt.id),
            ),
        };
        if group != previous_group {
            rows.push(Row {
                key: format!("date-group-{group}"),
                height: heading_height(theme, count == 0),
                position: 0,
                content: Content::Heading {
                    label: group.clone(),
                    first: count == 0,
                },
            });
            previous_group = group;
        }
        rows.push(Row {
            key,
            height,
            position: count + 1,
            content,
        });
        count += 1;
    }
    let estimates: Rc<[f32]> = rows.iter().map(|row| row.height).collect();
    let mut version = DefaultHasher::new();
    for row in &rows {
        row.key.hash(&mut version);
    }
    let model = Rc::new(Model {
        rows,
        estimates,
        version: version.finish(),
        count,
    });
    *state.source_list.0.borrow_mut() = Some((fingerprint, model.clone()));
    model
}

pub(super) fn build(state: &State, theme: &'static ResolvedTheme) -> (El, usize) {
    let model = model(state, theme);
    let count = model.count;
    let keys = model.clone();
    let content = model.clone();
    let visible = model.clone();
    let mut list = col()
        .key("library-list")
        .growth(GrowthSpec {
            spring: Spring::new(0.20, 0.0),
            ..Default::default()
        })
        .w_full()
        .gap(theme.space.list_gap)
        .padding(theme.space.list_pad)
        .role("list")
        .label("Library documents")
        .focus_group()
        .focus_follows();
    if count > 0 {
        list = list
            .virtual_rows(
                model.rows.len(),
                40.0,
                move |_: &State, index| keys.rows[index].key.clone().into(),
                move |s: &State, index| match &content.rows[index].content {
                    Content::Heading { label, first } => text(label)
                        .role("heading")
                        .level(2)
                        .font(theme.type_.small)
                        .color(theme.colors.muted)
                        .px(theme.space.row_pad)
                        .pt(if *first { 4.0 } else { 16.0 })
                        .pb(6.0)
                        .h(content.rows[index].height),
                    Content::Document(document, receipt) => {
                        let row = super::document_row::build(s, document, theme)
                            .position_in_set(content.rows[index].position, count);
                        if let Some(receipt) =
                            receipt.as_deref().and_then(|id| s.import_feedback.get(id))
                        {
                            super::import_feedback::slot(receipt, row)
                        } else {
                            row
                        }
                    }
                    Content::Pending(id) => {
                        if let Some(receipt) = s.import_feedback.get(id) {
                            super::import_feedback::slot(
                                receipt,
                                super::import_feedback::pending_row(s, receipt, theme),
                            )
                        } else {
                            col()
                        }
                    }
                },
            )
            .virtual_rows_version(model.version)
            .virtual_row_estimates(model.estimates.clone())
            .on_visible_rows(move |s: &mut State, range| {
                let rows = &visible.rows[range];
                let bookmarks: Vec<_> = rows
                    .iter()
                    .filter_map(|row| match &row.content {
                        Content::Document(document, _)
                            if crate::x_bookmark_reader::is_x_bookmark(&document.source_key) =>
                        {
                            Some(document.id.clone())
                        }
                        _ => None,
                    })
                    .collect();
                let changed = s.reader.x_previews.list_visible != bookmarks;
                s.reader.x_previews.list_visible = bookmarks;
                s.library.visible_icons = rows
                    .iter()
                    .filter_map(|row| {
                        if let Content::Document(document, _) = &row.content {
                            Some(document.id.clone())
                        } else {
                            None
                        }
                    })
                    .collect();
                s.request_list_icons();
                changed
            });
    }
    (list, count)
}

fn heading_height(theme: &ResolvedTheme, first: bool) -> f32 {
    theme.type_.small.line_px() + if first { 4.0 } else { 16.0 } + 6.0
}

impl State {
    pub(crate) fn focus_list_document(&mut self, id: String, tx: &mut Tx) {
        if !self.matching_documents().any(|document| document.id == id) {
            self.library.pending_list_focus = None;
            return;
        }
        self.reading.pending_list = None;
        self.library.pending_list_focus = Some(id.clone());
        let slot = self
            .import_feedback
            .document_receipt(&id)
            .map_or(id.as_str(), |receipt| &receipt.id);
        tx.scroll_into_view_in("library-scroll", format!("doc-{slot}"));
        tx.focus(format!("doc-{id}"), true);
        tx.wake_after(std::time::Duration::ZERO);
    }

    pub(crate) fn poll_list_focus(&mut self, tx: &mut Tx) -> bool {
        let Some(id) = self.library.pending_list_focus.as_ref() else {
            return false;
        };
        if self.page != crate::state::Page::Library
            || self.is_gallery()
            || !self.shell.sources.is_open()
            || !self.matching_documents().any(|document| &document.id == id)
        {
            self.library.pending_list_focus = None;
            return false;
        }
        if !self.library.visible_icons.contains(id) {
            return false;
        }
        let key = format!("doc-{id}");
        if tx.focused() == Some(key.as_str()) {
            self.library.pending_list_focus = None;
            return false;
        }
        tx.focus(key, true);
        tx.wake_after(std::time::Duration::ZERO);
        true
    }

    pub(crate) fn list_document_key(&mut self, id: &str, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.mods != Mods::default() {
            return false;
        }
        let target = match event.key {
            Key::Home => self
                .matching_documents()
                .next()
                .map(|document| document.id.clone()),
            Key::End => self
                .matching_documents()
                .last()
                .map(|document| document.id.clone()),
            Key::Up | Key::Down => {
                let Some(current) = self
                    .matching_documents()
                    .position(|document| document.id == id)
                else {
                    return false;
                };
                let next = if event.key == Key::Up {
                    current.saturating_sub(1)
                } else {
                    current + 1
                };
                self.matching_documents()
                    .nth(next)
                    .map(|document| document.id.clone())
                    .or_else(|| Some(id.to_owned()))
            }
            _ => return false,
        };
        let Some(target) = target else {
            return false;
        };
        self.reading.user_changed = true;
        self.select(target.clone());
        self.restore_reading(tx);
        self.focus_list_document(target, tx);
        tx.instant();
        true
    }
}
