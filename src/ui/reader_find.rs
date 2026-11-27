//! Find within the rendered reading content, independent of library retrieval.
use crate::{Event, State, theme::ResolvedTheme};
use rune::{El, Key, KeyEvent, TextHighlight, Tx, row, text};
use rune_kit::{
    ControlSize, IconButton, IconButtonVariant, TextInput,
    markdown::{Case, Highlight},
};
use std::{
    cell::RefCell,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_MATCHES: usize = 2000;

#[derive(Clone)]
struct Part {
    key: String,
    text: Arc<str>,
    markdown: bool,
    version: u64,
}
#[derive(Default)]
struct Registry {
    context: String,
    parts: Vec<Part>,
    visible: Vec<String>,
    sequence: u64,
}
impl Registry {
    fn stamp(&self) -> (String, Vec<(String, u64)>) {
        (
            self.context.clone(),
            self.visible
                .iter()
                .filter_map(|key| {
                    self.parts
                        .iter()
                        .find(|p| &p.key == key)
                        .map(|p| (p.key.clone(), p.version))
                })
                .collect(),
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    stamp: (String, Vec<(String, u64)>),
    query: String,
    generation: u64,
    epoch: u64,
}
#[derive(Clone)]
pub(crate) struct Found {
    part: String,
    ranges: Vec<Range<usize>>,
}
#[derive(Default)]
pub(crate) struct FindState {
    pub open: bool,
    pub edit: rune::TextEdit,
    registry: RefCell<Registry>,
    request: Option<Request>,
    matches: Vec<Found>,
    current: usize,
    generation: u64,
    pending: bool,
    truncated: bool,
    due: Option<Instant>,
    cancel: Arc<AtomicU64>,
}
impl FindState {
    /// Called by the reader before its content is built. Only content actually
    /// rendered below registers a part; hidden summaries/transcripts cannot match.
    pub(super) fn begin(&self, context: &str) {
        if !self.open {
            return;
        }
        let mut registry = self.registry.borrow_mut();
        if registry.context != context {
            registry.context = context.into();
            registry.parts.clear();
        }
        registry.visible.clear();
    }
    fn observe(&self, key: &str, source: &str, markdown: bool) {
        if !self.open {
            return;
        }
        let mut registry = self.registry.borrow_mut();
        registry.visible.push(key.into());
        let index = registry.parts.iter().position(|p| p.key == key);
        if let Some(index) = index {
            let old = &registry.parts[index];
            if old.markdown == markdown && old.text.as_ref() == source {
                return;
            }
        }
        registry.sequence = registry.sequence.wrapping_add(1);
        let part = Part {
            key: key.into(),
            text: source.into(),
            markdown,
            version: registry.sequence,
        };
        if let Some(index) = index {
            registry.parts[index] = part;
        } else {
            registry.parts.push(part);
        }
    }
    fn valid(&self) -> bool {
        self.open
            && !self.pending
            && self.request.as_ref().is_some_and(|r| {
                r.query == self.edit.text.trim()
                    && r.generation == self.generation
                    && r.stamp == self.registry.borrow().stamp()
            })
    }
    fn key(index: usize) -> String {
        format!("reader-find-mark-{index}")
    }
    pub(super) fn markdown(
        &self,
        key: &str,
        source: &str,
        theme: &ResolvedTheme,
    ) -> Vec<(Vec<Range<usize>>, Highlight)> {
        self.observe(key, source, true);
        // Parts later in this render have not registered yet. Compare this
        // part's revision; full snapshot acceptance is checked on the worker result.
        if !self.ready_part(key) {
            return Vec::new();
        }
        self.matches
            .iter()
            .enumerate()
            .filter(|(_, found)| found.part == key)
            .map(|(i, found)| {
                let active = i == self.current;
                let paint = Highlight::new()
                    .bg(theme.colors.accent.alpha(if active { 0.28 } else { 0.13 }))
                    .ring(
                        theme.colors.accent.alpha(if active { 0.9 } else { 0.0 }),
                        if active { 1.0 } else { 0.0 },
                    )
                    .key(Self::key(i));
                (found.ranges.clone(), paint)
            })
            .collect()
    }
    fn ready_part(&self, key: &str) -> bool {
        if !self.open || self.pending {
            return false;
        }
        let registry = self.registry.borrow();
        self.request.as_ref().is_some_and(|r| {
            r.query == self.edit.text.trim()
                && r.generation == self.generation
                && r.stamp.0 == registry.context
                && registry
                    .parts
                    .iter()
                    .find(|p| p.key == key)
                    .is_some_and(|p| r.stamp.1.contains(&(p.key.clone(), p.version)))
        })
    }
    pub(super) fn plain(&self, key: &str, source: &str, theme: &ResolvedTheme) -> El {
        self.observe(key, source, false);
        let marks = self
            .matches
            .iter()
            .enumerate()
            .filter(|(_, found)| found.part == key && self.ready_part(key))
            .flat_map(|(i, found)| {
                found.ranges.iter().map(move |range| {
                    let active = i == self.current;
                    TextHighlight::new(
                        range.clone(),
                        theme.colors.accent.alpha(if active { 0.28 } else { 0.13 }),
                    )
                    .ring(theme.colors.accent, if active { 1.0 } else { 0.0 })
                    .key(Self::key(i))
                })
            })
            .collect::<Vec<_>>();
        text(source).text_highlights(marks)
    }
    fn invalidate(&mut self) {
        self.cancel.fetch_add(1, Ordering::SeqCst);
        self.generation = self.generation.wrapping_add(1);
        self.request = None;
        self.matches.clear();
        self.current = 0;
        self.truncated = false;
        self.pending = self.open && !self.edit.text.trim().is_empty();
        self.due = self
            .pending
            .then(|| Instant::now() + Duration::from_millis(80));
    }
}

impl State {
    pub(crate) fn open_reader_find(&mut self, tx: &mut Tx) {
        self.find.open = true;
        self.find.edit.anchor = 0;
        self.find.edit.focus = self.find.edit.text.len();
        self.find.invalidate();
        tx.focus("reader-find-input", true);
        tx.instant();
        tx.wake_after(Duration::from_millis(80));
    }
    pub(crate) fn close_reader_find(&mut self, tx: &mut Tx) {
        self.find.open = false;
        self.find.invalidate();
        *self.find.registry.borrow_mut() = Registry::default();
        tx.focus(self.selected_reader_key(), true);
        tx.instant();
    }
    pub(crate) fn reader_find_changed(&mut self, tx: &mut Tx) {
        self.find.invalidate();
        tx.instant();
        tx.wake_after(Duration::from_millis(80));
    }
    pub(crate) fn reader_find_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        match event.key {
            Key::Escape => self.close_reader_find(tx),
            Key::Enter => self.reader_find_step(if event.mods.shift { -1 } else { 1 }, tx),
            _ => return false,
        }
        true
    }
    pub(crate) fn reader_find_step(&mut self, direction: isize, tx: &mut Tx) {
        if !self.find.valid() || self.find.matches.is_empty() {
            return;
        }
        self.find.current = (self.find.current as isize + direction)
            .rem_euclid(self.find.matches.len() as isize) as usize;
        self.reading.pending = None;
        self.reading.user_changed = true;
        tx.scroll_into_view_in(
            self.selected_reader_key(),
            FindState::key(self.find.current),
        );
        tx.instant();
    }
    pub(crate) fn poll_reader_find(&mut self, tx: &mut Tx) -> bool {
        if self.find.open && self.reader.selected.is_none() {
            self.find.open = false;
            self.find.invalidate();
            *self.find.registry.borrow_mut() = Registry::default();
            return true;
        }
        if !self.find.open
            || self.page != crate::state::Page::Library
            || self.is_gallery()
            || self.quick.open
        {
            return false;
        }
        tx.wake_after(Duration::from_millis(100));
        let stamp = self.find.registry.borrow().stamp();
        if self.find.request.as_ref().is_some_and(|r| r.stamp != stamp) {
            self.find.invalidate();
            return true;
        }
        if self.find.edit.text.trim().is_empty() {
            return false;
        }
        let Some(due) = self.find.due else {
            return false;
        };
        if Instant::now() < due {
            tx.wake_after(due.saturating_duration_since(Instant::now()));
            return false;
        }
        self.find.due = None;
        let request = Request {
            stamp,
            query: self.find.edit.text.trim().to_owned(),
            generation: self.find.generation,
            epoch: self.epoch.load(Ordering::SeqCst),
        };
        let parts = {
            let registry = self.find.registry.borrow();
            registry
                .visible
                .iter()
                .filter_map(|key| registry.parts.iter().find(|p| &p.key == key).cloned())
                .collect::<Vec<_>>()
        };
        self.find.request = Some(request.clone());
        if self.demo {
            let (matches, truncated) = find_parts(&parts, &request.query);
            self.reader_find_results(request, matches, truncated, tx);
        } else {
            let worker = self.worker();
            let cancel = self.find.cancel.clone();
            let token = cancel.load(Ordering::SeqCst);
            std::thread::spawn(move || {
                if !worker.active() || cancel.load(Ordering::SeqCst) != token {
                    return;
                }
                let (matches, truncated) = find_parts(&parts, &request.query);
                if cancel.load(Ordering::SeqCst) == token {
                    worker.send(Event::ReaderFindResults(request, matches, truncated));
                }
            });
        }
        true
    }
    pub(crate) fn reader_find_results(
        &mut self,
        request: Request,
        matches: Vec<Found>,
        truncated: bool,
        tx: &mut Tx,
    ) {
        if !self.find.open
            || self.find.request.as_ref() != Some(&request)
            || self.find.generation != request.generation
            || self.find.edit.text.trim() != request.query
            || self.epoch.load(Ordering::SeqCst) != request.epoch
            || self.find.registry.borrow().stamp() != request.stamp
        {
            return;
        }
        self.find.matches = matches;
        self.find.truncated = truncated;
        self.find.current = 0;
        self.find.pending = false;
        if !self.find.matches.is_empty()
            && !self.quick.open
            && self.page == crate::state::Page::Library
            && !self.is_gallery()
        {
            self.reading.pending = None;
            self.reading.user_changed = true;
            tx.scroll_into_view_in(self.selected_reader_key(), FindState::key(0));
        }
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Mods, Runtime};

    fn runtime(source: &str) -> Runtime<State> {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.reader.source = Some(source.into());
        let mut rt = Runtime::new(state, crate::ui::view, (1120.0, 760.0), Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt.on_key = Some(crate::on_key);
        rt.frame(0.0);
        rt.frame(0.2);
        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        });
        rt.frame(0.0);
        rt.frame(0.2);
        assert!(rt.state.find.edit.focused);
        rt
    }
    fn search(rt: &mut Runtime<State>, query: &str) {
        rt.update(|s, tx| {
            s.find.edit.text = query.into();
            s.reader_find_changed(tx);
        });
        rt.frame(0.0);
        finish(rt);
    }
    fn finish(rt: &mut Runtime<State>) {
        rt.update(|s, tx| {
            s.find.due = Some(Instant::now());
            s.poll_reader_find(tx);
        });
        rt.frame(0.0);
        rt.frame(0.2);
    }
    fn key(rt: &mut Runtime<State>, key: Key, shift: bool) {
        rt.key(KeyEvent {
            key,
            mods: Mods {
                shift,
                ..Default::default()
            },
        });
        rt.frame(0.0);
        rt.frame(0.2);
    }

    #[test]
    fn reader_find_matches_rendered_formatting_and_navigates_without_changing_library_search() {
        let mut rt = runtime(
            "A **great** [idea](https://ignored.example).\n\nAnother GREAT idea.\n\nStraße café.",
        );
        rt.state.search.edit.text = "library filter".into();
        search(&mut rt, "great idea");
        assert_eq!(rt.state.find.matches.len(), 2);
        assert!(rt.find("reader-find-mark-0").is_some());
        assert!(rt.find("reader-find-mark-1").is_some());
        assert_eq!(rt.state.find.current, 0);
        key(&mut rt, Key::Enter, false);
        assert_eq!(rt.state.find.current, 1);
        key(&mut rt, Key::Enter, false);
        assert_eq!(rt.state.find.current, 0);
        key(&mut rt, Key::Enter, true);
        assert_eq!(rt.state.find.current, 1);
        search(&mut rt, "strasse cafe");
        assert_eq!(rt.state.find.matches.len(), 1);
        search(&mut rt, "ignored.example");
        assert!(
            rt.state.find.matches.is_empty(),
            "hidden Markdown destinations do not match"
        );
        key(&mut rt, Key::Escape, false);
        assert!(!rt.state.find.open);
        assert_eq!(rt.state.reader.selected.as_deref(), Some("one"));
        assert_eq!(rt.state.search.edit.text, "library filter");
        assert!(rt.find("reader-find-mark-0").is_none());
        rt.update(|s, tx| s.open_reader_find(tx));
        rt.frame(0.0);
        rt.update(|s, tx| crate::commands::Command::Settings.run(s, tx));
        rt.frame(0.0);
        key(&mut rt, Key::Escape, false);
        assert_eq!(
            rt.state.page,
            crate::state::Page::Library,
            "a hidden Find bar cannot intercept Settings navigation"
        );
        assert!(rt.state.find.open);
    }

    #[test]
    fn reader_find_scrolls_to_distant_matches_and_searches_only_current_content() {
        let source = format!(
            "{}\n\nUnique destination.",
            "A paragraph of reading content.\n\n".repeat(90)
        );
        let mut rt = runtime(&source);
        search(&mut rt, "unique destination");
        assert_eq!(rt.state.find.matches.len(), 1);
        assert!(
            rt.state.reader.scroll.get()[1] > 1000.0,
            "find reveals the match instead of leaving it below the viewport"
        );
        rt.update(|s, _| {
            s.ai.summary = Some("Summary only needle.".into());
            s.ai.view = crate::ai::AiView::Summary;
        });
        rt.frame(0.0);
        rt.frame(0.2);
        search(&mut rt, "summary only");
        assert_eq!(rt.state.find.matches.len(), 1);
        assert_eq!(rt.state.find.matches[0].part, "summary");
        search(&mut rt, "unique destination");
        assert!(
            rt.state.find.matches.is_empty(),
            "the hidden source cannot match the summary view"
        );
    }

    #[test]
    fn reader_find_rejects_results_after_query_content_or_account_changes() {
        let mut rt = runtime("Original needle.");
        search(&mut rt, "needle");
        let old = rt.state.find.request.clone().unwrap();
        let matches = rt.state.find.matches.clone();
        rt.update(|s, _| s.reader.source = Some("Updated wording.".into()));
        rt.frame(0.0);
        rt.update(|s, tx| s.reader_find_results(old.clone(), matches.clone(), false, tx));
        assert!(rt.find("reader-find-mark-0").is_none());
        finish(&mut rt);
        assert!(rt.state.find.matches.is_empty());
        search(&mut rt, "updated");
        let old = rt.state.find.request.clone().unwrap();
        let matches = rt.state.find.matches.clone();
        rt.state.epoch.fetch_add(1, Ordering::SeqCst);
        rt.update(|s, tx| {
            s.find.matches.clear();
            s.reader_find_results(old, matches, false, tx);
        });
        assert!(rt.state.find.matches.is_empty());
    }
}

fn find_parts(parts: &[Part], query: &str) -> (Vec<Found>, bool) {
    let mut matches = Vec::new();
    for part in parts {
        let ranges = if part.markdown {
            rune_kit::markdown::find(&part.text, query, Case::Folded(Default::default()))
        } else {
            rune_kit::search::Fold::default()
                .find(&part.text, query)
                .into_iter()
                .map(|r| vec![r])
                .collect()
        };
        for ranges in ranges {
            if matches.len() == MAX_MATCHES {
                return (matches, true);
            }
            matches.push(Found {
                part: part.key.clone(),
                ranges,
            });
        }
    }
    (matches, false)
}

pub(super) fn bar(state: &State, theme: &ResolvedTheme) -> Option<El> {
    if !state.find.open {
        return None;
    }
    let find = &state.find;
    let count = if find.edit.text.trim().is_empty() {
        String::new()
    } else if !find.valid() {
        "Finding…".into()
    } else if find.matches.is_empty() {
        "No matches".into()
    } else {
        format!(
            "{} / {}{}",
            find.current + 1,
            find.matches.len(),
            if find.truncated { "+" } else { "" }
        )
    };
    let bar = row()
        .key("reader-find-bar")
        .w_full()
        .max_w(388.0)
        .h(36.0)
        .px(6.0)
        .gap(2.0)
        .center_y()
        .fill(theme.surface.overlay)
        .radius(theme.radius.md)
        .border(
            0.5,
            if find.edit.focused {
                theme.colors.muted.alpha(0.55)
            } else {
                theme.surface.border
            },
        )
        .shadow(2.0, 8.0, theme.surface.shadow)
        .child(
            TextInput::new(&find.edit)
                .width(None)
                .height(28.0)
                .plain()
                .text_style(rune::TextStyle::new(13.0, 400.0))
                .label("Find in document")
                .placeholder("Find in document…")
                .leading_icon(theme.kit.glyph.search)
                .leading_icon_size(14.0)
                .spellcheck(false)
                .on_edit(|s: &mut State| &mut s.find.edit)
                .on_change(State::reader_find_changed)
                .on_key(State::reader_find_key)
                .build(&theme.kit)
                .key("reader-find-input")
                .w(0.0)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            text(count)
                .key("reader-find-count")
                .role("status")
                .font(theme.type_.small)
                .color(theme.colors.muted)
                .px(4.0),
        )
        .child(rune::el().w(0.5).h(14.0).fill(theme.colors.border).mx(3.0))
        .children(
            [
                (
                    -1,
                    theme.kit.glyph.chevron_up,
                    "Previous match",
                    "reader-find-previous",
                    "mod+shift+g",
                ),
                (
                    1,
                    theme.kit.glyph.chevron_down,
                    "Next match",
                    "reader-find-next",
                    "mod+g",
                ),
            ]
            .map(|(direction, glyph, label, key, shortcut)| {
                IconButton::new(glyph)
                    .variant(IconButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .label(label)
                    .shortcut(shortcut)
                    .disabled(!find.valid() || find.matches.is_empty())
                    .on_press_tx(move |s: &mut State, tx| s.reader_find_step(direction, tx))
                    .build(&theme.kit)
                    .key(key)
            }),
        )
        .child(
            IconButton::new(theme.kit.glyph.close)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .label("Close find")
                .shortcut("escape")
                .on_press_tx(State::close_reader_find)
                .build(&theme.kit)
                .key("reader-find-close"),
        );
    Some(
        row()
            .key("reader-find-layer")
            .absolute(0.0, 8.0)
            .w_full()
            .px(12.0)
            .justify_end()
            .child(bar),
    )
}
