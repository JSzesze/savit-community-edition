//! The semantic index is a disposable, local derivative of cached source text.
mod runtime;

use crate::{
    Cache, Event, State,
    quick_search::{Hit, Query},
};
use rune::Tx;
use std::{
    cell::Cell,
    ops::Range,
    time::{Duration, Instant},
};

pub(crate) const MODEL_REVISION: &str = "embeddinggemma-2-66011bd4-text-v1";
pub(crate) const DIMENSIONS: usize = 768;
pub(crate) type Vector = [f32; DIMENSIONS];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PassageAnchor {
    pub range: Range<usize>,
    pub timestamp: Option<u64>,
    pub heading: Option<String>,
}

impl PassageAnchor {
    pub(crate) fn keyword(source: &str, range: Range<usize>, document: &crate::Document) -> Self {
        let timestamp = document
            .is_transcript()
            .then(|| source[..range.start].lines().rev().find_map(timestamp))
            .flatten();
        let heading = timestamp
            .is_none()
            .then(|| section_heading(source, range.start, &document.title))
            .flatten();
        Self {
            range,
            timestamp,
            heading,
        }
    }
}

pub(crate) fn section_heading(source: &str, at: usize, title: &str) -> Option<String> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let rest = source.get(at..)?;
    let end = rest.find('\n').map_or(source.len(), |offset| at + offset);
    let mut current = None::<String>;
    let mut nearest = None;
    for event in Parser::new(&source[..end]) {
        match event {
            Event::Start(Tag::Heading { .. }) => current = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => nearest = current.take(),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = &mut current {
                    heading.push_str(&text);
                }
            }
            _ => {}
        }
    }
    let heading = nearest?;
    let heading = heading.trim();
    (!heading.is_empty() && !heading.eq_ignore_ascii_case(title.trim()))
        .then(|| heading.chars().take(160).collect())
}

pub(crate) struct Passage {
    pub anchor: PassageAnchor,
    pub heading: String,
    pub text: String,
}

const MAX_PASSAGE_BYTES: usize = 1_350;
const OVERLAP_BYTES: usize = 180;

/// Returns elapsed seconds when the transcript has a leading [m:ss] or [h:mm:ss].
fn timestamp(line: &str) -> Option<u64> {
    let (time, text) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    if !text.starts_with(char::is_whitespace) || time.len() > 11 {
        return None;
    }
    let values = time
        .split(':')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    match values.as_slice() {
        [minutes, seconds] if *seconds < 60 => minutes.checked_mul(60)?.checked_add(*seconds),
        [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => hours
            .checked_mul(3600)?
            .checked_add(*minutes * 60 + *seconds),
        _ => None,
    }
}

fn boundary(source: &str, mut at: usize) -> usize {
    while !source.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub(crate) fn split(source: &str, timed: bool) -> Vec<Passage> {
    let mut sections = vec![(0, String::new())];
    let mut timecodes = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        if timed {
            if let Some(time) = timestamp(line) {
                timecodes.push((offset, time));
            }
        } else if let Some((prefix, heading)) = line.trim().split_once(' ')
            && (1..=6).contains(&prefix.len())
            && prefix.bytes().all(|c| c == b'#')
        {
            sections.push((offset, heading.trim().chars().take(160).collect()));
        }
        offset += line.len();
    }
    let mut passages = Vec::new();
    for (index, (mut start, heading)) in sections.iter().cloned().enumerate() {
        let end = sections.get(index + 1).map_or(source.len(), |(at, _)| *at);
        while start < end {
            let cap = boundary(source, (start + MAX_PASSAGE_BYTES).min(end));
            let mut stop = cap;
            if cap < end {
                let after = boundary(source, start + MAX_PASSAGE_BYTES / 2);
                if let Some(break_at) = source[after..cap]
                    .rfind("\n\n")
                    .or_else(|| source[after..cap].rfind('\n'))
                    .or_else(|| source[after..cap].rfind(char::is_whitespace))
                {
                    stop = after + break_at;
                }
            }
            let raw = &source[start..stop];
            let text = raw.trim();
            let clean = visible_text(text);
            if clean
                .chars()
                .filter(|c| c.is_alphanumeric())
                .take(8)
                .count()
                >= 8
            {
                let edge = start + (raw.len() - raw.trim_start().len());
                let nearest = timecodes.partition_point(|(at, _)| *at <= edge);
                passages.push(Passage {
                    anchor: PassageAnchor {
                        range: edge..edge + text.len(),
                        timestamp: nearest.checked_sub(1).map(|i| timecodes[i].1),
                        heading: None,
                    },
                    heading: heading.clone(),
                    text: clean,
                });
            }
            if stop == end {
                break;
            }
            let next = boundary(source, stop - OVERLAP_BYTES);
            start = source[next..stop]
                .find(char::is_whitespace)
                .map_or(next, |i| next + i);
        }
    }
    passages
}

fn visible_text(source: &str) -> String {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let mut text = String::new();
    for event in Parser::new(source) {
        match event {
            Event::Text(value) | Event::Code(value) => {
                text.extend(
                    value
                        .chars()
                        .filter(|c| !matches!(c, '\u{200b}' | '\u{2060}' | '\u{feff}')),
                );
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Heading(_)) => text.push(' '),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn query_vector(query: &str, active: &impl Fn() -> bool) -> Option<Vector> {
    runtime::embed(&format!("task: search result | query: {query}"), active)
}

pub(crate) fn natural_language(query: &Query) -> bool {
    runtime::can_query()
        && query.terms.len() >= 2
        && query
            .terms
            .iter()
            .all(|(term, exact)| !exact && !term.chars().any(|c| c.is_ascii_digit()))
}

#[derive(Default)]
pub(crate) struct IndexState {
    pub due: Option<Instant>,
    pub running: bool,
    pub model_downloading: bool,
    pub model_error: bool,
}
pub(crate) fn model_supported() -> bool {
    runtime::available()
}

pub(crate) fn model_ready() -> bool {
    runtime::can_query()
}

impl State {
    pub(crate) fn download_semantic_model(&mut self, tx: &mut Tx) {
        if self.demo || !self.is_local_library() || self.semantic_index.model_downloading
            || !model_supported() || model_ready()
        {
            return;
        }
        self.semantic_index.model_downloading = true;
        self.semantic_index.model_error = false;
        let worker = self.worker();
        std::thread::spawn(move || {
            let ready = runtime::prepare(&|| worker.active()).is_ok();
            worker.send(Event::SemanticModelDownloaded(ready));
        });
        tx.instant();
    }

    pub(crate) fn semantic_model_downloaded(&mut self, ready: bool) {
        self.semantic_index.model_downloading = false;
        self.semantic_index.model_error = !ready;
        if ready {
            self.schedule_semantic_index();
        }
    }

    pub(crate) fn schedule_semantic_index(&mut self) {
        let can_index = if self.is_local_library() { model_ready() } else {
            self.connection.session.is_some() && model_supported()
        };
        if !self.demo && can_index {
            self.semantic_index
                .due
                .get_or_insert_with(|| Instant::now() + Duration::from_secs(2));
        }
    }

    pub(crate) fn poll_semantic_index(&mut self, tx: &mut Tx) {
        if self.semantic_index.running {
            return;
        }
        let Some(due) = self.semantic_index.due else {
            return;
        };
        if due > Instant::now() {
            tx.wake_after(due.saturating_duration_since(Instant::now()));
            return;
        }
        self.semantic_index.due = None;
        let Some(cache) = self.library_cache() else {
            return;
        };
        let allow_download = self.connection.session.is_some();
        self.semantic_index.running = true;
        let worker = self.worker();
        std::thread::spawn(move || {
            let active = || worker.active();
            let result = index(&cache, &active, allow_download);
            worker.send(Event::SemanticIndexed {
                wrote: result.unwrap_or(false),
                retry: result.is_err(),
            });
        });
    }

    pub(crate) fn semantic_index_finished(&mut self, wrote: bool, retry: bool) {
        self.semantic_index.running = false;
        if wrote && self.quick.open {
            self.refresh_quick_search();
        }
        if retry {
            self.semantic_index.due = Some(Instant::now() + Duration::from_secs(180));
        } else if wrote {
            self.schedule_semantic_index();
        }
    }
}

fn index(cache: &Cache, active: &impl Fn() -> bool, allow_download: bool) -> Result<bool, ()> {
    // Snapshot the receipts under the cache lock, then embed outside it.
    let pending = cache
        .access(active, |store| store.semantic_pending())
        .map_err(|_| ())?
        .unwrap_or_default();
    if pending.is_empty() {
        return Ok(false);
    }
    if allow_download {
        runtime::prepare(active).map_err(|_| ())?;
    } else if !model_ready() {
        return Ok(false);
    }
    let mut wrote = false;
    let mut failed = 0;
    for receipt in pending {
        let source = cache
            .access(active, |store| {
                store.palette_preview(&receipt.id, &receipt.source_key)
            })
            .map_err(|_| ())?
            .flatten();
        let Some(source) = source else { continue };
        let title: String = receipt.title.chars().take(180).collect();
        let passages = split(&source, receipt.timed);
        let expected = passages.len();
        let mut encoded = Vec::with_capacity(expected);
        for passage in passages {
            let context = if passage.heading.is_empty() {
                String::new()
            } else {
                format!("{}\n", passage.heading)
            };
            let prompt = format!("title: {title} | text: {context}{}", passage.text);
            let Some(vector) = runtime::embed(&prompt, active) else {
                break;
            };
            encoded.push((passage, vector));
        }
        if encoded.len() != expected {
            failed += 1;
            if failed >= 3 {
                break;
            }
            continue;
        }
        if !active() {
            break;
        }
        let saved = cache
            .access(active, |store| store.save_semantic(&receipt, encoded))
            .map_err(|_| ())?
            .unwrap_or(false);
        wrote |= saved;
        // Let interactive embeddings acquire the worker between documents.
        std::thread::yield_now();
    }
    if failed > 0 { Err(()) } else { Ok(wrote) }
}

pub(crate) fn merge_hits(lexical: &mut Vec<Hit>, semantic: Vec<Hit>, query: &Query) {
    if semantic.is_empty() {
        return;
    }
    // Keep literal title/passage matches first. For a question, finding its
    // words somewhere in a long transcript is a weaker signal than a good passage.
    let (literal, other): (Vec<_>, Vec<_>) = std::mem::take(lexical).into_iter().partition(|hit| {
        query.literal_phrase_in(&hit.document.title) || query.literal_phrase_in(&hit.snippet)
    });
    *lexical = literal;
    for hit in semantic.into_iter().chain(other) {
        if lexical.len() == crate::quick_search::LIMIT {
            break;
        }
        if !lexical.iter().any(|old| old.document.id == hit.document.id) {
            lexical.push(hit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the built LiteRT helper and a preseeded Savit model cache"]
    fn native_semantic_search_indexes_and_ranks_the_signed_out_library_offline() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(dir.path().into());
        let active = || true;
        assert!(runtime::can_query());
        let things = [
            (
                "article",
                "Habits and the spaces around us",
                "web_article",
                "People repeat behaviors when their surroundings make the action easy. Change the cues around you instead of relying solely on discipline.",
            ),
            (
                "call",
                "Lantern playtest",
                "audio_recording",
                "[2:07] When the host disconnects, the clients receive only the mirror angles and lantern positions so they can recompute the lighting themselves.",
            ),
            (
                "other",
                "Cooking workshop",
                "web_article",
                "Bring water to a boil before adding dried pasta. Add salt to the water and reserve a little of it for the sauce.",
            ),
        ];
        cache
            .access(&active, |store| {
                for (id, title, kind, body) in things {
                    store.upsert_documents(&[crate::Document {
                        id: id.into(),
                        title: title.into(),
                        kind: kind.into(),
                        source_key: "v1".into(),
                        workspace_id: Some(crate::store::LOCAL_WORKSPACE_ID.into()),
                        ..Default::default()
                    }])?;
                    store.save_source(id, "v1", body)?;
                }
                Ok(())
            })
            .unwrap();
        let mut state = State::default();
        state.open_local_library(cache.clone());
        let mut tx = Tx::default();
        let wait = |state: &mut State, ready: &dyn Fn(&State) -> bool| {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                crate::application::poll(state, start.elapsed().as_secs_f64(), &mut Tx::default());
                if ready(state) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("Local semantic search timed out");
        };
        wait(&mut state, &|state| {
            !state.connection.busy && matches!(cache.access(&active, |store| store.semantic_pending()), Ok(Some(pending)) if pending.is_empty())
        });
        assert!(state.connection.session.is_none());
        for (query, id, time) in [
            (
                "why does changing my environment make habits easier",
                "article",
                None,
            ),
            (
                "how does the game send less data after a host drops",
                "call",
                Some(127),
            ),
        ] {
            state.quick.edit = rune::TextEdit::new(query);
            state.open_quick_search(&mut tx);
            wait(&mut state, &|state| {
                !state.quick.semantic_pending && state.quick.results.hits.first().is_some_and(|hit| hit.passage.is_some())
            });
            let first = state.quick.results.hits.first().unwrap();
            assert_eq!(first.document.id, id);
            assert_eq!(first.passage.as_ref().unwrap().timestamp, time);
            state.close_quick_search();
        }
    }

    #[test]
    fn chunks_keep_unicode_offsets_and_timestamps() {
        let source = format!(
            "## Introduction\n{}\n\n## Résumé\nSecond section here.",
            "café 🙂 ".repeat(300)
        );
        let passages = split(&source, false);
        assert!(passages.len() > 2);
        assert_eq!(passages.last().unwrap().heading, "Résumé");
        for pass in passages {
            assert!(source.get(pass.anchor.range).is_some());
        }
        let timed = split("[2:07] Audio transcript with a match.", true);
        assert_eq!(timed[0].anchor.timestamp, Some(127));
    }
}

pub(crate) const PASSAGE_TARGET: &str = "reader-search-passage";

pub(crate) struct OpenPassage {
    doc: String,
    key: String,
    anchor: Option<PassageAnchor>,
    lexical: Option<Query>,
    scroll_pending: bool,
    rendered: Cell<bool>,
    seek_pending: bool,
    expires: Instant,
}

pub(crate) fn time_range(source: &str, seconds: u64) -> Option<Range<usize>> {
    let mut selected = None;
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        if let Some(at) = timestamp(line) {
            if at > seconds {
                break;
            }
            selected = Some(start..start + line.trim_end().len());
        }
        start += line.len();
    }
    selected
}

impl State {
    pub(crate) fn begin_search_passage(
        &mut self,
        doc: &crate::Document,
        anchor: Option<PassageAnchor>,
        lexical: Option<Query>,
        tx: &mut Tx,
    ) {
        self.reading.pending = None;
        self.ai.view = crate::ai::AiView::Source;
        self.ai.show_cleaned = false;
        if doc.is_transcript() {
            self.open_transcript(tx);
            if self.meeting.document_id.as_deref() == Some(doc.id.as_str()) {
                self.meeting.show_transcript = true;
            }
        }
        self.reader.search_passage = Some(OpenPassage {
            doc: doc.id.clone(),
            key: doc.source_key.clone(),
            anchor,
            lexical,
            scroll_pending: true,
            rendered: Cell::new(false),
            seek_pending: doc.kind == "audio_recording",
            expires: Instant::now() + Duration::from_secs(10),
        });
        tx.wake_after(Duration::from_millis(20));
    }

    pub(crate) fn active_search_passage(&self) -> Option<&PassageAnchor> {
        let jump = self.reader.search_passage.as_ref()?;
        let doc = self.library.document(&jump.doc)?;
        if self.reader.selected.as_deref() != Some(jump.doc.as_str())
            || doc.source_key != jump.key
            || self.ai.view != crate::ai::AiView::Source
            || self.ai.show_cleaned
            || (doc.is_transcript() && !self.reader.transcript_open)
        {
            return None;
        }
        jump.anchor.as_ref()
    }

    /// The archive service can supply text groups with no real start times.
    /// Use the exact cached transcript for a search jump whenever it has a timecode.
    pub(crate) fn search_recording_passage(&self) -> Option<(&str, Range<usize>)> {
        let jump = self.reader.search_passage.as_ref()?;
        let anchor = self.active_search_passage()?;
        let time = anchor.timestamp?;
        let (key, source) = self.reader.sources.get(&jump.doc)?;
        if *key != jump.key || source.get(anchor.range.clone()).is_none() {
            return None;
        }
        Some((source, time_range(source, time)?))
    }

    pub(crate) fn search_passage_rendered(&self) {
        if let Some(jump) = &self.reader.search_passage {
            jump.rendered.set(true);
        }
    }

    pub(crate) fn search_passage_highlight(
        &self,
        display: &str,
        range: Range<usize>,
        theme: &crate::theme::ResolvedTheme,
    ) -> Option<(Vec<Range<usize>>, rune_kit::markdown::Highlight)> {
        let value = display.get(range.clone())?;
        self.search_passage_rendered();
        let after = value
            .char_indices()
            .nth(100)
            .map_or(range.end, |(n, _)| range.start + n);
        Some((
            vec![range.start..after],
            rune_kit::markdown::Highlight::new()
                .key(PASSAGE_TARGET)
                .bg(theme.colors.accent.alpha(0.16)),
        ))
    }

    pub(crate) fn poll_search_passage(&mut self, tx: &mut Tx) -> bool {
        let Some(jump) = self.reader.search_passage.as_ref() else {
            return false;
        };
        if !jump.scroll_pending && !jump.seek_pending {
            return false;
        }
        if self.page != crate::state::Page::Library
            || self.reader.selected.as_ref() != Some(&jump.doc)
            || self
                .library
                .document(&jump.doc)
                .is_none_or(|d| d.source_key != jump.key)
        {
            self.reader.search_passage = None;
            return false;
        }
        let mut changed = false;
        let jump = self.reader.search_passage.as_mut().unwrap();
        if jump.anchor.is_none()
            && let Some((key, source)) = self.reader.sources.get(&jump.doc)
            && key == &jump.key
            && let Some(query) = jump.lexical.take()
        {
            jump.anchor = query.best_match(source).and_then(|range| {
                self.library
                    .document(&jump.doc)
                    .map(|document| PassageAnchor::keyword(source, range, document))
            });
            changed = jump.anchor.is_some();
        }
        let seek = if jump.seek_pending
            && self.meeting.document_id.as_ref() == Some(&jump.doc)
            && !self.meeting.phase.capturing()
        {
            jump.anchor.as_ref().and_then(|value| value.timestamp)
        } else {
            None
        };
        if seek.is_some()
            || jump
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.timestamp.is_none())
        {
            jump.seek_pending = false;
        }
        if jump.scroll_pending && jump.rendered.get() {
            jump.scroll_pending = false;
            tx.scroll_center_in_instant(self.selected_reader_key(), PASSAGE_TARGET);
            tx.instant();
            changed = true;
        } else if jump.expires <= Instant::now() {
            jump.scroll_pending = false;
            jump.seek_pending = false;
        } else if jump.scroll_pending || jump.seek_pending {
            tx.wake_after(Duration::from_millis(40));
        }
        if let Some(seconds) = seek {
            self.meeting_seek_search(seconds);
            changed = true;
        }
        changed
    }
}
