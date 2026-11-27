//! Local library palette. Search and previews never select or mount a reader.
use crate::{
    Document, Event, State, ai::AiView, gallery::CollectionOrigin,
    library_filter::LibraryFilter, reading::Position, search::SearchState,
    semantic_search::PassageAnchor,
};
use rune::{Key, KeyEvent, Tx};
use rune_kit::search::Fold;
use std::{
    cell::Cell,
    collections::VecDeque,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const LIMIT: usize = 40;
const PREVIEW_LIMIT: usize = 6000;
const PREVIEW_CACHE_LIMIT: usize = 24;

pub(crate) fn result_key(id: &str) -> String {
    format!("quick-hit-{id}")
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Query {
    pub terms: Vec<(String, bool)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_palette_opens_the_matched_passage_without_literal_query_words() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let doc = state.library.document("one").unwrap().clone();
        let target = "The topic begins with a very specific instruction.";
        let mut source = "Earlier material about an unrelated subject.\n\n".repeat(90);
        let start = source.len();
        source.push_str(target);
        state.insert_source(doc.id.clone(), doc.source_key.clone(), source);
        state.update_source();
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(true, 1.0),
        );
        runtime.poll = Some(crate::poll);
        runtime.frame(0.0);
        runtime.update(|s, tx| {
            s.open_quick_search(tx);
            s.quick.edit.text = "how should I proceed".into();
            s.quick_search_changed(tx);
            let request = s.quick.request.clone().unwrap();
            assert!(s.quick.hit().is_none());
            s.quick.semantic_pending = true;
            s.quick_open_selected(tx);
            assert!(s.quick.open);
            s.quick_semantic_results(request, vec![Hit {
                document: doc.clone(),
                snippet: target.into(),
                cached: true,
                passage: Some(crate::semantic_search::PassageAnchor {
                    range: start..start + target.len(),
                    timestamp: None,
                    heading: None,
                }),
            }], tx);
            assert!(!s.quick.open);
        });
        runtime.frame(0.0);
        runtime.frame(0.1);
        runtime.frame(0.1);
        assert!(runtime.find(crate::semantic_search::PASSAGE_TARGET).is_some());
        assert!(runtime.state.reader.scroll.get()[1] > 1000.0);
    }

    #[test]
    fn keyword_preview_and_open_share_the_same_location() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let doc = state.library.document("one").unwrap().clone();
        let phrase = "understand the approach";
        let body = format!("# {}\n\n## Review the changes\n\nRead this to {phrase}.", doc.title);
        let start = body.find(phrase).unwrap();
        state.insert_source(doc.id.clone(), doc.source_key.clone(), body);
        state.update_source();

        let mut tx = Tx::default();
        state.quick.edit.text = format!("\"{phrase}\"");
        state.open_quick_search(&mut tx);
        let preview = state.quick.preview.as_ref().unwrap();
        assert!(preview.source.contains(phrase));
        let anchor = preview.anchor.clone().unwrap();
        assert_eq!(anchor.range, start..start + phrase.len());
        assert_eq!(anchor.heading.as_deref(), Some("Review the changes"));

        state.quick_open_selected(&mut tx);
        assert_eq!(state.active_search_passage(), Some(&anchor));
    }

    #[test]
    fn preview_uses_significant_words_at_word_boundaries() {
        let query = Query::parse("generosity at church").unwrap();
        let string = "Death at Churchyard generosity";
        let hits: Vec<_> = query.ranges(string).into_iter().map(|range| &string[range]).collect();
        assert_eq!(hits, ["Church", "generosity"]);
        let only = Query::parse("at").unwrap();
        assert_eq!(only.ranges("death at"), vec![6..8]);
        let full = format!("{}[17:28] We talked about generosity at church.", "at the start.\n\n".repeat(200));
        let preview = excerpt(&full, &query, PREVIEW_LIMIT);
        assert!(preview.chars().take(400).collect::<String>().contains("[17:28]"));
    }

    #[test]
    fn search_palette_unicode_highlights_and_passage_windows_are_safe() {
        let query = Query::parse("strasse café").unwrap();
        let title = "Straße and café";
        assert!(query.matches(title));
        let matches = query.ranges(title);
        assert_eq!(&title[matches[0].clone()], "Straße");
        assert_eq!(&title[matches[1].clone()], "café");
        let source = format!("{}unique passage{}", "🦀".repeat(500), "猫".repeat(500));
        let excerpt = excerpt(&source, &Query::parse("unique").unwrap(), 200);
        assert!(excerpt.contains("unique passage"));
        assert!(excerpt.len() <= 206);
        assert!(Query::parse("\"unfinished").is_err());
    }

    #[test]
    fn search_palette_rejects_old_queries_previews_and_account_results() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut tx = Tx::default();
        state.open_quick_search(&mut tx);
        let old = state.quick.request.clone().unwrap();
        let old_preview = state.quick.preview_request.clone().unwrap();
        state.quick.edit.text = "paying attention".into();
        state.quick_search_changed(&mut tx);
        assert_eq!(state.quick.hit().unwrap().document.id, "four");
        let body = state.quick.preview.clone();
        state.quick_preview_received(old_preview, Ok(Some(PreviewContent {
            source: "wrong preview".into(),
            anchor: None,
        })));
        assert_eq!(state.quick.preview, body);
        state.quick_results(old, Ok(Results::default()), &mut tx);
        assert_eq!(state.quick.hit().unwrap().document.id, "four");
        let current = state.quick.request.clone().unwrap();
        state.epoch.fetch_add(1, Ordering::SeqCst);
        state.quick_results(current, Ok(Results::default()), &mut tx);
        assert_eq!(state.quick.hit().unwrap().document.id, "four");
        state.close_quick_search();
        assert!(state.quick.results.hits.is_empty());
    }

    #[test]
    fn search_palette_previews_use_memory_and_skip_unavailable_sources() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.demo = false;
        let mut tx = Tx::default();
        state.open_quick_search(&mut tx);
        let preview = state.quick.preview.clone().expect("source already in memory");
        let first = state.quick.hit().unwrap().document.clone();
        assert!(!state.quick.preview_pending);
        state.reader.sources.clear();

        let second = state.library.document("two").unwrap().clone();
        let request = state.quick_request();
        state.quick.request = Some(request.clone());
        state.quick_results(
            request,
            Ok(Results {
                hits: vec![
                    Hit { document: first, snippet: String::new(), passage: None, cached: true },
                    Hit { document: second, snippet: String::new(), passage: None, cached: false },
                ],
                cached: 1,
                total: 2,
            }),
            &mut tx,
        );
        assert_eq!(state.quick.preview.as_ref(), Some(&preview));
        assert!(!state.quick.preview_pending, "the same revision and query are already cached");
        state.quick_select(1, &mut tx);
        assert!(state.quick.preview.is_none());
        assert!(!state.quick.preview_pending, "there is no local source to read");
        state.quick_select(0, &mut tx);
        assert_eq!(state.quick.preview.as_ref(), Some(&preview));
        assert!(!state.quick.preview_pending);
    }

    #[test]
    fn search_palette_pending_return_waits_for_current_results_and_scope_clears_old_rows() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut tx = Tx::default();
        state.open_quick_search(&mut tx);
        let previous = state.quick.request.clone().unwrap();
        let old_ids = state
            .quick
            .results
            .hits
            .iter()
            .map(|h| h.document.id.clone())
            .collect::<Vec<_>>();
        state.demo = false;
        state.quick.edit.text = "paying attention".into();
        state.quick_search_changed(&mut tx);
        assert!(state.quick.pending);
        assert_eq!(state.quick.presented_query(), "");
        assert_eq!(
            state
                .quick
                .results
                .hits
                .iter()
                .map(|h| h.document.id.clone())
                .collect::<Vec<_>>(),
            old_ids
        );
        state.quick_open_selected(&mut tx);
        assert!(
            state.quick.open,
            "Return cannot open the previous query's selection"
        );
        state.quick_results(previous, Ok(Results::default()), &mut tx);
        assert!(state.quick.pending, "stale results cannot satisfy Return");
        let request = state.quick_request();
        state.quick.request = Some(request.clone());
        let document = state.library.document("four").unwrap().clone();
        state.quick_results(
            request,
            Ok(Results {
                hits: vec![Hit {
                    document,
                    snippet: String::new(),
                    passage: None,
                    cached: true,
                }],
                cached: 4,
                total: 4,
            }),
            &mut tx,
        );
        assert!(!state.quick.open);
        assert_eq!(state.reader.selected.as_deref(), Some("four"));

        state.demo = true;
        state.quick.edit.text.clear();
        state.open_quick_search(&mut tx);
        state.demo = false;
        state.quick.workspace = Some("research".into());
        state.quick_search_changed(&mut tx);
        assert!(
            state.quick.results.hits.is_empty(),
            "a new scope never retains the old workspace's results"
        );
        assert!(!state.quick.has_presentation());
    }

    #[test]
    fn search_palette_refinement_preserves_selection_and_further_typing_cancels_queued_return() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut tx = Tx::default();
        state.open_quick_search(&mut tx);
        state.quick_select(1, &mut tx);
        let selected = state.quick.hit().unwrap().document.id.clone();
        state.quick.edit.text = "source".into();
        state.quick_search_changed(&mut tx);
        assert_eq!(state.quick.hit().unwrap().document.id, selected);
        state.demo = false;
        state.quick.edit.text = "sourc".into();
        state.quick_search_changed(&mut tx);
        state.quick_open_selected(&mut tx);
        assert!(state.quick.open_after_search);
        state.quick.edit.text = "source".into();
        state.quick_search_changed(&mut tx);
        assert!(!state.quick.open_after_search);
        state.demo = true;
        state.quick_search_demo(&mut tx);
        assert!(state.quick.open);
        assert_eq!(state.quick.hit().unwrap().document.id, selected);
    }

    #[test]
    fn search_palette_background_downloads_retain_valid_rows_and_prune_changed_sources() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut tx = Tx::default();
        state.open_quick_search(&mut tx);
        let previous = state.quick.request.clone().unwrap();
        let count = state.quick.results.hits.len();
        state.invalidate_source_search();
        assert!(state.quick.pending);
        assert_eq!(
            state.quick.results.hits.len(),
            count,
            "downloads must not blank valid results"
        );
        state.quick_open_selected(&mut tx);
        state
            .library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .trashed_at = Some(1);
        state
            .library
            .documents
            .iter_mut()
            .find(|d| d.id == "two")
            .unwrap()
            .source_key
            .push_str("-new");
        state.invalidate_source_search();
        assert!(
            state.quick.open_after_search,
            "downloads must not cancel Return for the current query"
        );
        assert_eq!(state.quick.results.hits.len(), count - 2);
        assert!(
            state
                .quick
                .results
                .hits
                .iter()
                .all(|h| h.document.id != "one" && h.document.id != "two")
        );
        state.quick_results(previous, Ok(Results::default()), &mut tx);
        assert_eq!(
            state.quick.results.hits.len(),
            count - 2,
            "late results must not replace a refreshed snapshot"
        );
    }
}
impl Query {
    pub fn parse(value: &str) -> Result<Self, String> {
        if value.chars().count() > 512 {
            return Err("Try a shorter search (up to 512 characters).".into());
        }
        let mut terms = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for c in value.chars() {
            if c == '"' {
                if !word.trim().is_empty() {
                    terms.push((word.trim().to_owned(), quoted));
                }
                word.clear();
                quoted = !quoted;
            } else if quoted || c.is_alphanumeric() {
                word.push(c);
            } else if !word.is_empty() {
                terms.push((std::mem::take(&mut word), false));
            }
        }
        if quoted {
            return Err("Close the quotation mark to search for an exact phrase.".into());
        }
        if !word.is_empty() {
            terms.push((word, false));
        }
        if terms.len() > 16 {
            return Err("Try fewer words (up to 16 per search).".into());
        }
        if terms.is_empty() && !value.trim().is_empty() {
            return Err("Enter a word or a phrase in quotation marks.".into());
        }
        Ok(Self { terms })
    }
    pub fn fts(&self) -> String {
        self.terms
            .iter()
            .map(|(term, phrase)| {
                format!(
                    "\"{}\"{}",
                    term.replace('"', "\"\""),
                    if *phrase { "" } else { "*" }
                )
            })
            .collect::<Vec<_>>()
            .join(" AND ")
    }
    pub fn matches(&self, text: &str) -> bool {
        self.terms
            .iter()
            .all(|(term, _)| Fold::default().contains(text, term))
    }
    fn preview_terms(&self) -> impl Iterator<Item = &(String, bool)> {
        const CONNECTORS: &[&str] = &[
            "a", "an", "and", "at", "for", "from", "in", "is", "of", "on", "or", "the", "to", "with",
        ];
        let meaningful = |(term, exact): &(String, bool)| {
            *exact || !CONNECTORS.iter().any(|word| term.eq_ignore_ascii_case(word))
        };
        let filter = self.terms.iter().any(meaningful);
        self.terms.iter().filter(move |term| !filter || meaningful(term))
    }

    pub(crate) fn best_match(&self, text: &str) -> Option<Range<usize>> {
        self.preview_terms()
            .filter_map(|(term, exact)| {
                word_ranges(text, term, *exact).next().map(|range| (*exact, term.len(), range))
            })
            .max_by_key(|(exact, length, _)| (*exact, *length))
            .map(|(_, _, range)| range)
    }

    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut ranges: Vec<_> = self.preview_terms()
            .flat_map(|(term, exact)| word_ranges(text, term, *exact))
            .collect();
        ranges.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for r in ranges {
            if let Some(last) = merged.last_mut()
                && last.end >= r.start
            {
                last.end = last.end.max(r.end);
            } else {
                merged.push(r);
            }
        }
        merged
    }
    pub(crate) fn literal_phrase_in(&self, text: &str) -> bool {
        let phrase = self.terms.iter().map(|(term, _)| term.as_str()).collect::<Vec<_>>().join(" ");
        !phrase.is_empty() && word_ranges(text, &phrase, true).next().is_some()
    }

    pub fn title_rank(&self, title: &str) -> u8 {
        if self.terms.is_empty() {
            return 2;
        }
        let joined = self
            .terms
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let matches = Fold::default().find(title, &joined);
        if matches.iter().any(|r| r.start == 0 && r.end == title.len()) {
            0
        } else if matches.iter().any(|r| r.start == 0) {
            1
        } else if self.matches(title) {
            2
        } else {
            3
        }
    }
}

fn word_ranges<'a>(text: &'a str, term: &str, exact: bool) -> impl Iterator<Item = Range<usize>> + 'a {
    Fold::default().find(text, term).into_iter().filter(move |range| {
        !text[..range.start].chars().next_back().is_some_and(char::is_alphanumeric)
            && (!exact || !text[range.end..].chars().next().is_some_and(char::is_alphanumeric))
    })
}

/// A bounded window around the match, cut only on Unicode boundaries.
pub(crate) fn excerpt(source: &str, query: &Query, maximum: usize) -> String {
    let at = query.best_match(source).map_or(0, |range| range.start);
    excerpt_at(source, at, maximum)
}

fn excerpt_at(source: &str, at: usize, maximum: usize) -> String {
    let mut start = at.saturating_sub((maximum / 4).min(240));
    while !source.is_char_boundary(start) {
        start -= 1;
    }
    if let Some(space) = source[..start].rfind(char::is_whitespace)
        && start - space < 64
    {
        start = space;
    }
    if let Some((edge, _)) = source[..at].rmatch_indices('\n').nth(8) {
        start = start.max(edge + 1);
    }
    let mut end = (start + maximum).min(source.len());
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        source[start..end].trim(),
        if end < source.len() { "…" } else { "" }
    )
}

#[derive(Clone)]
pub(crate) struct Hit {
    pub document: Document,
    pub snippet: String,
    pub passage: Option<crate::semantic_search::PassageAnchor>,
    pub cached: bool,
}
#[derive(Clone, Default)]
pub(crate) struct Results {
    pub hits: Vec<Hit>,
    pub cached: usize,
    pub total: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    query: String,
    workspace: Option<String>,
    generation: u64,
    epoch: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreviewRequest {
    request: Request,
    id: String,
    source_key: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewContent {
    pub source: String,
    pub anchor: Option<PassageAnchor>,
}

impl PreviewContent {
    fn new(source: &str, query: &Query, document: &Document) -> Self {
        let range = query.best_match(source);
        Self {
            source: excerpt_at(source, range.as_ref().map_or(0, |range| range.start), PREVIEW_LIMIT),
            anchor: range.map(|range| PassageAnchor::keyword(source, range, document)),
        }
    }
}

#[derive(Default)]
pub(crate) struct QuickSearch {
    pub open: bool,
    pub edit: rune::TextEdit,
    pub workspace: Option<String>,
    pub workspace_open: bool,
    pub results: Results,
    pub selected: usize,
    pub scroll: Rc<Cell<[f32; 2]>>,
    return_to: Option<SearchReturn>,
    selected_by_user: bool,
    pub pending: bool,
    pub semantic_pending: bool,
    pub error: Option<String>,
    pub preview: Option<PreviewContent>,
    pub preview_error: Option<String>,
    pub preview_pending: bool,
    presented: Option<Request>,
    pub initial_titles: bool,
    open_after_search: bool,
    generation: u64,
    request: Option<Request>,
    preview_request: Option<PreviewRequest>,
    preview_cache: VecDeque<(PreviewRequest, PreviewContent)>,
    due: Option<Instant>,
    cancel: Arc<AtomicU64>,
    preview_cancel: Arc<AtomicU64>,
}

struct SearchReturn {
    origin: LibraryOrigin,
    query: String,
    workspace: Option<String>,
    results: Results,
    selected: String,
    scroll: [f32; 2],
}

struct LibraryOrigin {
    workspace: Option<String>,
    collection: Option<String>,
    filter: Option<LibraryFilter>,
    trash: bool,
    gallery_reading: bool,
    gallery_document: Option<String>,
    gallery_collection: Option<CollectionOrigin>,
    gallery_scroll: [f32; 2],
    position: Position,
    view: AiView,
    transcript_open: bool,
    search: SearchState,
}

impl QuickSearch {
    pub(crate) fn can_return(&self) -> bool {
        self.return_to.is_some()
    }

    pub(crate) fn clear_return(&mut self) {
        self.return_to = None;
    }

    pub fn invalidate(&mut self) {
        self.schedule(false);
    }
    fn refine(&mut self) {
        let retain = self
            .presented
            .as_ref()
            .is_some_and(|r| r.workspace == self.workspace);
        self.schedule(retain);
    }
    fn schedule(&mut self, retain: bool) {
        self.cancel.fetch_add(1, Ordering::SeqCst);
        self.preview_cancel.fetch_add(1, Ordering::SeqCst);
        self.generation = self.generation.wrapping_add(1);
        self.request = None;
        self.preview_request = None;
        self.preview_error = None;
        self.preview_pending = false;
        self.open_after_search = false;
        if !retain {
            self.preview = None;
            self.results = Results::default();
            self.presented = None;
            self.initial_titles = false;
            self.selected = 0;
            self.selected_by_user = false;
        }
        self.error = None;
        self.pending = self.open;
        self.semantic_pending = false;
        self.due = self
            .open
            .then(|| Instant::now() + Duration::from_millis(90));
    }
    pub fn hit(&self) -> Option<&Hit> {
        self.results.hits.get(self.selected)
    }
    fn selected_source(&self) -> Option<(String, String)> {
        self.hit().map(|hit| {
            (hit.document.id.clone(), hit.document.source_key.clone())
        })
    }
    fn remember_preview(&mut self, request: PreviewRequest, body: &PreviewContent) {
        if self.preview_cache.len() >= PREVIEW_CACHE_LIMIT {
            self.preview_cache.pop_front();
        }
        self.preview_cache.push_back((request, body.to_owned()));
    }
    fn saved_preview(&self, request: &PreviewRequest) -> Option<&PreviewContent> {
        self.preview_cache.iter().rev().find(|(cached, _)| {
            cached.id == request.id
                && cached.source_key == request.source_key
                && cached.request.epoch == request.request.epoch
                && cached.request.query == request.request.query
        }).map(|(_, content)| content)
    }

    pub fn presented_query(&self) -> &str {
        self.presented
            .as_ref()
            .map_or(self.edit.text.as_str(), |r| r.query.as_str())
    }
    pub fn has_presentation(&self) -> bool {
        self.presented.is_some()
    }
}

impl State {
    pub(crate) fn open_quick_search(&mut self, tx: &mut Tx) {
        self.close_menus();
        self.dismiss_unfurl();
        self.quick.open = true;
        self.quick.workspace_open = false;
        self.quick.edit.anchor = 0;
        self.quick.edit.focus = self.quick.edit.text.len();
        self.quick.scroll.set([0.0; 2]);
        self.quick.invalidate();
        // Rune's modal stack restores the original focus when dismissed.
        tx.focus("quick-query", true);
        if self.demo {
            self.quick_search_demo(tx);
        } else {
            self.seed_quick_search_titles();
            self.quick_preview(false, tx);
            self.quick.due = Some(Instant::now());
            tx.wake_after(Duration::ZERO);
        }
        tx.animated();
    }

    fn seed_quick_search_titles(&mut self) {
        let request = self.quick_request();
        let Ok(query) = Query::parse(&request.query) else {
            return;
        };
        let mut titles: Vec<_> = self.library.documents.iter()
            .filter(|doc| {
                doc.trashed_at.is_none()
                    && request.workspace.as_ref().is_none_or(|id| doc.workspace_id.as_ref() == Some(id))
                    && query.matches(&doc.title)
            })
            .map(|doc| (query.title_rank(&doc.title), doc))
            .collect();
        titles.sort_unstable_by(|(a_rank, a), (b_rank, b)| {
            a_rank.cmp(b_rank)
                .then(b.updated_at.cmp(&a.updated_at))
                .then(a.id.cmp(&b.id))
        });
        if titles.is_empty() {
            return;
        }
        self.quick.results.hits = titles.into_iter().take(LIMIT)
            .map(|(_, document)| Hit {
                document: document.clone(),
                snippet: String::new(),
                passage: None,
                cached: false,
            })
            .collect();
        self.quick.presented = Some(request);
        self.quick.initial_titles = true;
    }

    pub(crate) fn close_quick_search(&mut self) {
        self.quick.open = false;
        self.quick.workspace_open = false;
        self.quick.invalidate();
        self.menu_signature.clear();
    }

    fn remember_search_return(&mut self, selected: String) {
        let origin = self.quick.return_to.take().map_or_else(
            || {
                let position = Position {
                    document: self.reader.selected.clone(),
                    source_key: self.reader.selected.as_deref()
                        .and_then(|id| self.library.document(id))
                        .map(|doc| doc.source_key.clone())
                        .unwrap_or_default(),
                    reader: self.reading.pending.as_ref()
                        .map_or_else(|| self.reader.scroll.get(), |position| position.reader),
                    list: self.reading.pending_list.unwrap_or_else(|| self.library.scroll.get()),
                };
                LibraryOrigin {
                    workspace: self.library.workspace.clone(),
                    collection: self.library.collection.clone(),
                    filter: self.library.filter,
                    trash: self.library.trash,
                    gallery_reading: self.gallery.reading,
                    gallery_document: self.gallery.document_origin.clone(),
                    gallery_collection: self.gallery.collection_origin.clone(),
                    gallery_scroll: self.gallery.scroll.get(),
                    position,
                    view: self.ai.view,
                    transcript_open: self.reader.transcript_open,
                    search: std::mem::take(&mut self.search),
                }
            },
            |previous| previous.origin,
        );
        self.quick.return_to = Some(SearchReturn {
            origin,
            query: self.quick.edit.text.clone(),
            workspace: self.quick.workspace.clone(),
            results: std::mem::take(&mut self.quick.results),
            selected,
            scroll: self.quick.scroll.get(),
        });
    }

    pub(crate) fn return_to_quick_search(&mut self, tx: &mut Tx) -> bool {
        let Some(saved) = self.quick.return_to.take() else {
            return false;
        };
        self.restore_search_origin(saved.origin, tx);
        self.quick.edit.text = saved.query;
        self.quick.edit.anchor = 0;
        self.quick.edit.focus = self.quick.edit.text.len();
        self.quick.workspace = saved.workspace.filter(|id| self.library.workspaces.iter().any(|w| w.id == *id));
        self.quick.open = true;
        self.quick.workspace_open = false;
        self.quick.invalidate();
        self.quick.pending = false;
        self.quick.due = None;
        self.quick.presented = Some(self.quick_request());
        self.quick.results = saved.results;
        self.retain_current_quick_sources(Some(saved.selected));
        self.quick.selected_by_user = true;
        self.quick_preview(false, tx);
        self.quick.scroll.set(saved.scroll);
        tx.restore_scroll("quick-results-scroll", saved.scroll);
        tx.focus("quick-query", true);
        self.menu_signature.clear();
        tx.animated();
        true
    }

    fn restore_search_origin(&mut self, origin: LibraryOrigin, tx: &mut Tx) {
        let workspace = origin.workspace.filter(|id| self.library.workspaces.iter().any(|w| w.id == *id));
        let collection = origin.collection.filter(|id| {
            self.library.collections.iter().any(|c| c.id == *id && Some(&c.workspace_id) == workspace.as_ref())
        });
        if self.library.workspace != workspace
            || self.library.collection != collection
            || self.library.filter != origin.filter
        {
            self.switch_library_destination(workspace, collection, origin.filter, false, tx);
        }
        self.library.trash = origin.trash;
        self.search = origin.search;
        self.gallery.reading = origin.gallery_reading;
        self.gallery.document_origin = origin.gallery_document;
        self.gallery.collection_origin = origin.gallery_collection;
        self.gallery.scroll.set(origin.gallery_scroll);
        self.reader.search_passage = None;
        if let Some(id) = origin.position.document.as_ref().filter(|id| {
            self.library.document(id).is_some_and(|doc| {
                self.library.visible(doc) && doc.source_key == origin.position.source_key
            })
        }) {
            self.select(id.clone());
            self.ai.view = origin.view;
            if origin.transcript_open {
                self.open_transcript(tx);
            }
            self.reading.pending = Some(origin.position.clone());
            self.reader.scroll.set(origin.position.reader);
        } else {
            self.reconcile_workspace();
        }
        self.library.scroll.set(origin.position.list);
        self.reading.pending_list = Some(origin.position.list);
        self.show_library(tx);
        self.restore_reading(tx);
        if self.is_gallery() {
            self.gallery.pending_restore = false;
            tx.restore_scroll("gallery-scroll", origin.gallery_scroll);
        }
    }
    pub(crate) fn quick_search_changed(&mut self, tx: &mut Tx) {
        self.quick.refine();
        tx.instant();
        tx.wake_after(Duration::from_millis(90));
        if self.demo {
            self.quick_search_demo(tx);
        }
    }
    pub(crate) fn refresh_quick_search(&mut self) {
        let selected = self.quick.hit().map(|h| h.document.id.clone());
        let open_after_search = self.quick.open_after_search;
        self.quick.refine();
        self.quick.open_after_search = open_after_search;
        self.retain_current_quick_sources(selected.clone());
        if self.quick.hit().map(|h| &h.document.id) != selected.as_ref() {
            self.quick.preview = None;
        }
    }
    fn retain_current_quick_sources(&mut self, selected: Option<String>) {
        // A download or sync refresh needn't blank the list. Changed, removed,
        // moved or trashed sources still leave the visible snapshot immediately.
        self.quick.results.hits.retain(|hit| {
            self.library.document(&hit.document.id).is_some_and(|live| {
                live.source_key == hit.document.source_key
                    && live.title == hit.document.title
                    && live.trashed_at.is_none()
                    && live.workspace_id == hit.document.workspace_id
            })
        });
        self.quick.selected = selected
            .and_then(|id| {
                self.quick
                    .results
                    .hits
                    .iter()
                    .position(|h| h.document.id == id)
            })
            .unwrap_or(0);
    }
    fn quick_request(&self) -> Request {
        Request {
            query: self.quick.edit.text.trim().to_owned(),
            workspace: self.quick.workspace.clone(),
            generation: self.quick.generation,
            epoch: self.epoch.load(Ordering::SeqCst),
        }
    }
    pub(crate) fn poll_quick_search(&mut self, tx: &mut Tx) -> bool {
        if !self.quick.open || self.demo {
            return false;
        }
        let Some(due) = self.quick.due else {
            return false;
        };
        if Instant::now() < due {
            tx.wake_after(due.saturating_duration_since(Instant::now()));
            return false;
        }
        self.quick.due = None;
        let request = self.quick_request();
        self.quick.request = Some(request.clone());
        let query = match Query::parse(&request.query) {
            Ok(query) => query,
            Err(error) => {
                self.quick_results(request, Err(error), tx);
                return true;
            }
        };
        let Some(cache) = self.library_cache() else {
            self.quick_results(request, Err("Couldn’t open the library to search.".into()), tx);
            return true;
        };
        let semantic = crate::semantic_search::natural_language(&query);
        self.quick.semantic_pending = semantic;
        let worker = self.worker();
        let cancel = self.quick.cancel.clone();
        let token = cancel.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            let result = cache
                .access(
                    &|| worker.active() && cancel.load(Ordering::SeqCst) == token,
                    |store| store.palette_search(&query, request.workspace.as_deref()),
                )
                .map_err(|e| e.message())
                .and_then(|r| r.ok_or_else(|| "Search was interrupted. Try again.".into()));
            let succeeded = result.is_ok();
            worker.send(Event::QuickResults(request.clone(), result));
            if semantic {
                let active = || worker.active() && cancel.load(Ordering::SeqCst) == token;
                let hits = if succeeded {
                    crate::semantic_search::query_vector(&request.query, &active).and_then(|vector| {
                        cache.access(&active, |store| store.semantic_hits(&query, &vector, request.workspace.as_deref()))
                            .ok().flatten()
                    }).unwrap_or_default()
                } else {
                    Vec::new()
                };
                worker.send(Event::QuickSemanticResults(request, hits));
            }
        });
        // Dispatching the worker changes no view state.
        false
    }
    pub(crate) fn quick_results(
        &mut self,
        request: Request,
        result: Result<Results, String>,
        tx: &mut Tx,
    ) {
        if !self.quick.open
            || self.quick.request.as_ref() != Some(&request)
            || self.quick_request() != request
        {
            return;
        }
        let prior_source = self.quick.selected_source();
        let selected = prior_source.as_ref().map(|(id, _)| id.clone());
        let open_after_search = self.quick.open_after_search;
        self.quick.open_after_search = false;
        self.quick.pending = false;
        self.quick.error = result.as_ref().err().cloned();
        self.quick.presented = Some(request);
        self.quick.initial_titles = false;
        self.quick.results = result.unwrap_or_default();
        self.retain_current_quick_sources(selected);
        if open_after_search && self.quick.error.is_none() {
            self.quick_open_selected(tx);
            if !self.quick.open {
                return;
            }
        }
        let same_source = prior_source == self.quick.selected_source();
        self.quick_preview(same_source, tx);
        tx.instant();
    }
    pub(crate) fn quick_semantic_results(&mut self, request: Request, hits: Vec<Hit>, tx: &mut Tx) {
        if !self.quick.open
            || self.quick.presented.as_ref() != Some(&request)
            || self.quick_request() != request
        {
            return;
        }
        self.quick.semantic_pending = false;
        let open_after_search = std::mem::take(&mut self.quick.open_after_search);
        let before = self.quick.hit().map(|hit| (hit.document.id.clone(), hit.passage.clone()));
        let query = Query::parse(&request.query).unwrap_or_default();
        crate::semantic_search::merge_hits(&mut self.quick.results.hits, hits, &query);
        let keep_selected = self.quick.selected_by_user.then(|| before.as_ref().map(|(id, _)| id.clone())).flatten();
        self.retain_current_quick_sources(keep_selected);
        let after = self.quick.hit().map(|hit| (hit.document.id.clone(), hit.passage.clone()));
        if open_after_search && self.quick.error.is_none() {
            self.quick_open_selected(tx);
            if !self.quick.open {
                return;
            }
        }
        if before != after {
            self.quick_preview(false, tx);
        }
        tx.instant();
    }

    pub(crate) fn quick_select(&mut self, index: usize, tx: &mut Tx) {
        if self.quick.pending
            || index >= self.quick.results.hits.len()
            || self.quick.selected == index
        {
            return;
        }
        self.quick.selected = index;
        self.quick.selected_by_user = true;
        self.quick_preview(false, tx);
        tx.scroll_into_view_in(
            "quick-results-scroll",
            result_key(&self.quick.results.hits[index].document.id),
        );
        tx.instant();
    }
    fn quick_preview(&mut self, retain: bool, tx: &mut Tx) {
        self.quick.preview_cancel.fetch_add(1, Ordering::SeqCst);
        if !retain {
            self.quick.preview = None;
        }
        self.quick.preview_error = None;
        self.quick.preview_pending = false;
        self.quick.preview_request = None;
        let (Some(hit), Some(request)) = (self.quick.hit(), self.quick.presented.clone()) else {
            self.quick.preview = None;
            return;
        };
        if hit.passage.is_some() {
            self.quick.preview = None;
            return;
        }
        let cached_on_disk = hit.cached;
        let document = hit.document.clone();
        let preview = PreviewRequest {
            request,
            id: document.id.clone(),
            source_key: document.source_key.clone(),
        };
        self.quick.preview_request = Some(preview.clone());
        if let Some(body) = self.quick.saved_preview(&preview) {
            self.quick.preview = Some(body.clone());
            return;
        }
        let query = Query::parse(&preview.request.query).unwrap_or_default();
        if let Some((key, body)) = self.reader.sources.get(&preview.id)
            && key == &preview.source_key
            && (query.terms.is_empty() || body.len() <= 64 * 1024 || self.demo)
        {
            let body = PreviewContent::new(body, &query, &document);
            self.quick.remember_preview(preview, &body);
            self.quick.preview = Some(body);
            return;
        }
        if self.demo || self.quick.initial_titles || !cached_on_disk {
            return;
        }
        let Some(cache) = self.library_cache() else {
            self.quick.preview_error = Some("Couldn’t read the local preview.".into());
            return;
        };
        self.quick.preview_pending = true;
        let worker = self.worker();
        let cancel = self.quick.preview_cancel.clone();
        let token = cancel.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            let result = cache
                .access(
                    &|| worker.active() && cancel.load(Ordering::SeqCst) == token,
                    |store| store.palette_preview(&preview.id, &preview.source_key),
                )
                .map(|body| body.flatten().map(|body| PreviewContent::new(&body, &query, &document)))
                .map_err(|e| e.message());
            worker.send(Event::QuickPreview(preview, result));
        });
        tx.wake_after(Duration::from_millis(100));
    }
    pub(crate) fn quick_preview_received(
        &mut self,
        request: PreviewRequest,
        result: Result<Option<PreviewContent>, String>,
    ) {
        if !self.quick.open
            || self.quick.preview_request.as_ref() != Some(&request)
            || self.quick_request() != request.request
        {
            return;
        }
        self.quick.preview_pending = false;
        self.quick.preview_error = result
            .as_ref()
            .err()
            .map(|_| "Couldn’t read the local preview. Try searching again.".into());
        if let Ok(Some(body)) = result {
            self.quick.remember_preview(request, &body);
            self.quick.preview = Some(body);
        }
    }
    pub(crate) fn quick_open_selected(&mut self, tx: &mut Tx) {
        // Return during the debounce opens the current query's result when it
        // arrives, never a retained row from the previous query.
        if self.quick.pending || (self.quick.semantic_pending && self.quick.hit().is_none()) {
            self.quick.open_after_search = true;
            return;
        }
        let Some(hit) = self.quick.hit() else {
            return;
        };
        let Some(doc) = self
            .library
            .document(&hit.document.id)
            .filter(|d| d.trashed_at.is_none() && d.source_key == hit.document.source_key)
            .cloned()
        else {
            self.quick_search_changed(tx);
            return;
        };
        let mut passage = hit.passage.clone();
        let lexical = (!hit.snippet.is_empty() && passage.is_none())
            .then(|| Query::parse(self.quick.presented_query()).ok()).flatten();
        if lexical.is_some()
            && let Some(request) = &self.quick.preview_request
            && request.request == self.quick_request()
            && request.id == doc.id
            && request.source_key == doc.source_key
        {
            passage = self.quick.saved_preview(request).and_then(|preview| preview.anchor.clone());
        }
        self.remember_search_return(doc.id.clone());
        self.close_quick_search();
        if self.library.workspace != doc.workspace_id || !self.library.visible(&doc) {
            self.switch_library_destination(doc.workspace_id.clone(), None, None, false, tx);
        }
        self.search = Default::default();
        if self.shell.library_view == crate::layout::LibraryView::Gallery {
            self.gallery.reading = true;
        }
        self.page = crate::state::Page::Library;
        self.reading.user_changed = true;
        self.select(doc.id.clone());
        if self.reader.selected.as_deref() == Some(doc.id.as_str()) && (passage.is_some() || lexical.is_some()) {
            self.begin_search_passage(&doc, passage, lexical, tx);
        }
        self.restore_reading(tx);
        self.show_library_at_selection(tx, true);
        tx.focus(self.selected_reader_key(), true);
        tx.instant();
    }
    pub(crate) fn quick_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.quick.open {
            return false;
        }
        if self.quick.workspace_open {
            if event.key == Key::Escape {
                self.quick.workspace_open = false;
                return true;
            }
            return false;
        }
        match event.key {
            Key::Escape => {
                self.close_quick_search();
                tx.animated();
                return true;
            }
            Key::Down => self.quick_select(
                (self.quick.selected + 1).min(self.quick.results.hits.len().saturating_sub(1)),
                tx,
            ),
            Key::Up => self.quick_select(self.quick.selected.saturating_sub(1), tx),
            Key::Enter => self.quick_open_selected(tx),
            _ => return false,
        }
        tx.instant();
        true
    }
    fn quick_search_demo(&mut self, tx: &mut Tx) {
        self.quick.due = None;
        let request = self.quick_request();
        self.quick.request = Some(request.clone());
        let query = match Query::parse(&request.query) {
            Ok(q) => q,
            Err(e) => {
                self.quick_results(request, Err(e), tx);
                return;
            }
        };
        let docs: Vec<_> = self
            .library
            .documents
            .iter()
            .filter(|d| {
                d.trashed_at.is_none()
                    && request
                        .workspace
                        .as_ref()
                        .is_none_or(|w| d.workspace_id.as_ref() == Some(w))
            })
            .collect();
        let mut results = Results {
            total: docs.len(),
            ..Default::default()
        };
        for doc in docs {
            let body = self
                .reader
                .sources
                .get(&doc.id)
                .filter(|(key, _)| key == &doc.source_key)
                .map(|(_, body)| body.as_str());
            results.cached += usize::from(body.is_some());
            if query.matches(&doc.title)
                || body.is_some_and(|body| query.matches(&format!("{} {body}", doc.title)))
            {
                results.hits.push(Hit {
                    passage: None,
                    document: doc.clone(),
                    snippet: body
                        .map(|s| excerpt(s, &query, 220).replace('\n', " "))
                        .unwrap_or_default(),
                    cached: body.is_some(),
                });
            }
        }
        results.hits.sort_by(|a, b| {
            query
                .title_rank(&a.document.title)
                .cmp(&query.title_rank(&b.document.title))
                .then(b.document.updated_at.cmp(&a.document.updated_at))
                .then(a.document.title.cmp(&b.document.title))
        });
        results.hits.truncate(LIMIT);
        self.quick_results(request, Ok(results), tx);
    }
}
