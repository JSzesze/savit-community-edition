//! Acceptance for the source overview, its existing summary workflow, and reading anchors.
use super::*;
use crate::ai::AiView;
use rune::{Env, Runtime};

const SUMMARY: &str = "## Overview\n\nKeep worthwhile ideas close, with their original context intact.\n\n### Key points\n\n- Capture without interrupting your day.\n- Return to the original when details matter.\n- Keep your own thoughts alongside it.\n- This fourth point belongs in the full summary.";

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.3);
    rt.frame(0.0);
}

fn scene(dark: bool, size: (f32, f32), configure: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    state.ai.status = Some("idle".into());
    configure(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    settle(&mut rt);
    rt
}

fn ready(state: &mut State) {
    state.ai.summary = Some(SUMMARY.into());
    state.ai.status = Some("ready".into());
}

#[test]
fn passive_availability_reads_are_silent_on_first_frame_and_document_navigation() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1120.0, 760.0), |s| {
            for document in &mut s.library.documents {
                document.kind = "web_article".into();
            }
        });
        for id in ["two", "three", "four", "one", "two"] {
            rt.update(|s, tx| {
                s.select(id.into());
                s.ai.loaded = false;
                s.ai.loading = true;
                tx.instant();
            });
            rt.frame(0.0);
            assert!(rt.find("overview-card").is_some());
            assert!(
                rt.find("overview-status").is_none(),
                "A passive read must not display a working badge"
            );
            assert!(!rt.elements().iter().any(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|text| text.contains("Checking"))
            }));
            let pending = rect(&rt, "overview-card");
            let description = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("overview-description"))
                .unwrap()
                .text;
            assert!(
                !rt.elements()
                    .iter()
                    .find(|e| e.key.as_deref() == Some("overview-generate"))
                    .unwrap()
                    .focusable
            );
            rt.update(|s, tx| {
                s.ai.loaded = true;
                s.ai.loading = false;
                s.ai.can_summarize = true;
                s.ai.status = Some("idle".into());
                tx.instant();
            });
            rt.frame(0.0);
            assert_eq!(
                rect(&rt, "overview-card"),
                pending,
                "Availability alone must not resize the card"
            );
            assert_eq!(
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("overview-description"))
                    .unwrap()
                    .text,
                description
            );
        }
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| (e.key.as_deref() == Some(key) || e.path.ends_with(key)) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn overview_sits_between_metadata_and_original_source_and_fits_both_themes() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            for has_summary in [false, true] {
                let rt = scene(dark, size, |state| {
                    if has_summary {
                        ready(state);
                    }
                });
                let metadata = rect(&rt, "source-metadata");
                let overview = rect(&rt, "overview-card");
                let markdown = rect(&rt, "source-markdown");
                let article = rect(&rt, "source-article");
                assert!(overview[1] >= metadata[1] + metadata[3]);
                assert!(markdown[1] >= overview[1] + overview[3] - 0.5);
                assert!(overview[0] >= article[0] - 0.5);
                assert!(overview[0] + overview[2] <= article[0] + article[2] + 0.5);
                assert!(overview[0] >= 0.0 && overview[0] + overview[2] <= size.0 + 0.5);
                assert!(rt.find("overview-accent-corner").is_none());
                assert!(!rt.state.ai.overview_expanded);
                assert!(rt.find("overview-gist").is_none());
                assert_eq!(rt.state.ai.view, AiView::Source);
                assert!(
                    !rt.state.ai.busy,
                    "opening a source must never generate AI work"
                );
            }
        }
    }
}

#[test]
fn ready_overview_is_bounded_and_opens_the_same_full_summary_without_editing_source_or_notes() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1120.0, 760.0), ready);
        let source = rt.state.reader.sources.clone();
        let note = rt.state.annotations.items[0].notes[0].text.clone();
        assert!(rt.find("overview-gist").is_none());
        click(&mut rt, "overview-toggle");
        assert!(rt.find("overview-gist").is_some());
        for i in 0..3 {
            assert!(rt.find(&format!("overview-point-{i}")).is_some());
        }
        assert!(rt.find("overview-point-3").is_none());
        click(&mut rt, "overview-read-summary");
        assert_eq!(rt.state.ai.view, AiView::Summary);
        assert!(rt.find("summary-markdown").is_some());
        assert!(rt.find("overview-card").is_some());
        assert_eq!(rt.state.ai.summary.as_deref(), Some(SUMMARY));
        assert_eq!(rt.state.reader.sources, source);
        assert_eq!(rt.state.annotations.items[0].notes[0].text, note);
        assert!(!rt.state.ai.busy);
        click(&mut rt, "document-content-switch/segment0");
        assert!(rt.find("overview-card").is_some());
        assert_eq!(rt.state.reader.sources, source);
    }
}

#[test]
fn collapsing_and_reopening_overview_keeps_the_saved_result_and_original_intact() {
    let mut rt = scene(false, (780.0, 560.0), ready);
    let source = rt.state.reader.sources.clone();
    assert!(!rt.state.ai.overview_expanded);
    click(&mut rt, "overview-toggle");
    assert!(rt.state.ai.overview_expanded);
    click(&mut rt, "overview-toggle");
    assert!(!rt.state.ai.overview_expanded);
    assert!(rt.find("overview-gist").is_none());
    assert!(rt.find("overview-card").is_some());
    click(&mut rt, "overview-toggle");
    assert!(rt.state.ai.overview_expanded);
    assert!(rt.find("overview-gist").is_some());
    assert_eq!(rt.state.ai.summary.as_deref(), Some(SUMMARY));
    assert_eq!(rt.state.reader.sources, source);
    assert!(!rt.state.ai.busy);
}

#[test]
fn running_failed_and_offline_overviews_keep_saved_content_and_offer_safe_recovery() {
    let mut rt = scene(true, (1120.0, 760.0), ready);
    let source = rt.state.reader.sources.clone();
    click(&mut rt, "overview-toggle");
    rt.update(|state, _| state.ai.status = Some("running".into()));
    settle(&mut rt);
    assert!(rt.find("overview-progress").is_some());
    assert!(rt.find("overview-cancel").is_some());
    assert!(rt.find("overview-gist").is_some());
    assert_eq!(rt.state.ai.view, AiView::Source);
    rt.update(|state, _| {
        state.ai.status = Some("failed".into());
        state.ai.error = Some("The summary could not be updated.".into());
    });
    settle(&mut rt);
    assert!(rt.find("overview-error").is_some());
    assert!(rt.find("overview-gist").is_some());
    rt.update(|state, _| {
        state.ai.offline = true;
        state.ai.error = None;
    });
    settle(&mut rt);
    assert!(rt.find("overview-gist").is_some());
    assert!(rt.find("overview-read-summary").is_some());
    assert!(!rt.state.ai.busy);
    assert_eq!(rt.state.reader.sources, source);
}

#[test]
fn offline_and_initial_read_failures_cannot_start_generation() {
    for dark in [false, true] {
        for offline in [false, true] {
            let rt = scene(dark, (780.0, 560.0), |state| {
                state.ai.loaded = false;
                state.ai.can_summarize = false;
                state.ai.error = Some("Could not check summary availability.".into());
                state.ai.offline = offline;
            });
            assert!(rt.find("overview-card").is_some());
            assert!(rt.find("overview-refresh").is_some());
            if let Some(button) = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("overview-generate"))
            {
                assert!(
                    !button.focusable,
                    "unverified/offline sources must not start a request"
                );
            }
            assert!(!rt.state.ai.busy);
            assert_eq!(rt.state.ai.view, AiView::Source);
        }
    }
}

#[test]
fn overview_stays_with_the_document_across_content_changes() {
    let mut rt = scene(false, (1120.0, 760.0), ready);
    rt.update(|state, _| state.ai.view = AiView::Summary);
    settle(&mut rt);
    assert!(rt.find("overview-card").is_some());
    rt.update(|state, _| {
        state.ai.view = AiView::Source;
        state.ai.show_cleaned = true;
        state.ai.cleaned_transcript = Some("A read-only cleaned derivative.".into());
    });
    settle(&mut rt);
    assert!(rt.find("overview-card").is_some());
    rt.update(|state, _| {
        state.ai.show_cleaned = false;
        state.library.trash = true;
    });
    settle(&mut rt);
    assert!(rt.find("overview-card").is_none());
}

#[test]
fn an_overview_arriving_above_the_viewport_preserves_the_reading_passage() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1120.0, 760.0), |state| {
            state.annotations.items.clear();
            let title = state
                .library
                .documents
                .iter()
                .find(|d| d.id == "one")
                .unwrap()
                .title
                .clone();
            let mut source = format!("# {title}\n\n");
            for i in 0..120 {
                source.push_str(&format!("Paragraph {i} keeps its own context as the reader moves through a longer saved source.\n\n"));
            }
            state.reader.sources.get_mut("one").unwrap().1 = source;
            state.update_source();
        });
        let source = rt.state.reader.sources.clone();
        let passage_key = "source-markdown/b20";
        let passage = rect(&rt, passage_key);
        let viewport = rect(&rt, "source-scroll-one");
        let target_offset = passage[1] - viewport[1] - 80.0;
        rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, target_offset));
        settle(&mut rt);
        let before = rect(&rt, passage_key);
        assert!(before[1] >= viewport[1] && before[1] < viewport[1] + viewport[3]);
        rt.update(|state, _| ready(state));
        settle(&mut rt);
        let after = rect(&rt, passage_key);
        assert!(
            (after[1] - before[1]).abs() <= 1.0,
            "overview completion moved the reading passage: {before:?} -> {after:?}"
        );
        assert!(!rt.state.ai.overview_expanded);
        rt.update(|state, _| state.ai.overview_expanded = true);
        settle(&mut rt);
        assert!((rect(&rt, passage_key)[1] - before[1]).abs() <= 1.0);
        rt.update(|state, _| state.ai.overview_expanded = false);
        settle(&mut rt);
        let collapsed = rect(&rt, passage_key);
        assert!(
            (collapsed[1] - before[1]).abs() <= 1.0,
            "overview collapse moved the reading passage: {before:?} -> {collapsed:?}"
        );
        assert_eq!(rt.state.reader.sources, source);
    }
}
