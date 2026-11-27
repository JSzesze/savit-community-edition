//! All representations of a document share one reading column.
use super::*;
use crate::{ai::AiView, reader_settings::ReadingWidth};
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
const STEP: f64 = 1.0 / 120.0;
const SUMMARY: &str = "## Overview\n\nKeep the original context close.\n\n- Capture useful ideas.\n- Return to the source.";

fn fixture(width: ReadingWidth) -> State {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.selected = None;
    state.appearance.reader.width = width;
    state.ai.summary = Some(SUMMARY.into());
    state.ai.status = Some("ready".into());
    state.ai.cleaned_transcript =
        Some("A readable cleaned transcript remains separate from the original source.".into());
    state.ai.can_clean = true;
    state
        .library
        .documents
        .iter_mut()
        .find(|d| d.id == "one")
        .unwrap()
        .kind = "youtube".into();
    state.reader.transcript_open = true;
    state
}
fn scene(dark: bool, viewport: f32, width: ReadingWidth) -> Runtime<State> {
    let mut rt = Runtime::new(fixture(width), view, (viewport, 900.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && (e.key.as_deref() == Some(key) || e.path.ends_with(key)))
        .unwrap_or_else(|| panic!("missing {key}"))
}
fn frames(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(STEP);
    }
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing clickable {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
fn column(rt: &Runtime<State>) -> [f32; 2] {
    let article = element(rt, "source-article");
    [article.rect[0], article.rect[2]]
}
fn aligned(rt: &Runtime<State>, expected: [f32; 2]) {
    let current = column(rt);
    for i in 0..2 {
        assert!(
            (current[i] - expected[i]).abs() <= 0.5,
            "document representations must share x and width: {expected:?} -> {current:?}"
        );
    }
    let title = element(rt, "source-title");
    let metadata = element(rt, "source-metadata");
    let body = element(
        rt,
        if rt.state.ai.view == AiView::Summary {
            "summary-markdown"
        } else {
            "source-markdown"
        },
    );
    for el in [title, metadata, body] {
        assert!(
            (el.rect[0] - expected[0]).abs() <= 0.5,
            "reading content must share the column's leading edge"
        );
        assert!(
            (el.rect[2] - expected[1]).abs() <= 0.5,
            "title, metadata and body must use the common reading width"
        );
    }
    if rt.state.ai.view == AiView::Source && !rt.state.ai.show_cleaned {
        let overview = element(rt, "overview-card");
        assert!((overview.rect[0] - expected[0]).abs() <= 0.5);
        assert!((overview.rect[2] - expected[1]).abs() <= 0.5);
    }
}

#[test]
fn native_source_summary_and_cleaned_switches_keep_title_and_body_alignment() {
    for dark in [false, true] {
        for viewport in [780.0, 1240.0, 1600.0] {
            for width in ReadingWidth::ALL {
                let mut rt = scene(dark, viewport, width);
                frames(&mut rt, 30);
                let expected = column(&rt);
                let original = rt.state.reader.sources.clone();
                let source_path = element(&rt, "source-article").path;
                let sources = element(&rt, "sources-pane").rect;
                assert!(expected[1] <= width.points() + 0.5);
                click(&mut rt, "overview-read-summary");
                assert_eq!(rt.state.ai.view, AiView::Summary);
                for _ in 0..24 {
                    rt.frame(STEP);
                    aligned(&rt, expected);
                    assert_eq!(element(&rt, "sources-pane").rect, sources);
                }
                click(&mut rt, "document-content-switch/segment0");
                for _ in 0..24 {
                    rt.frame(STEP);
                    aligned(&rt, expected);
                    assert_eq!(element(&rt, "source-article").path, source_path);
                }
                click(&mut rt, "transcript-view-toggle");
                assert!(rt.state.ai.show_cleaned);
                for _ in 0..24 {
                    rt.frame(STEP);
                    aligned(&rt, expected);
                }
                click(&mut rt, "transcript-view-toggle");
                for _ in 0..24 {
                    rt.frame(STEP);
                    aligned(&rt, expected);
                    assert_eq!(element(&rt, "source-article").path, source_path);
                }
                assert_eq!(rt.state.reader.sources, original);
            }
        }
    }
}

#[test]
fn each_reading_mode_has_its_final_column_on_the_first_frame() {
    for dark in [false, true] {
        for viewport in [780.0, 1600.0] {
            for width in ReadingWidth::ALL {
                let mut expected = None;
                for mode in 0..3 {
                    let mut state = fixture(width);
                    state.ai.view = if mode == 1 {
                        AiView::Summary
                    } else {
                        AiView::Source
                    };
                    state.ai.show_cleaned = mode == 2;
                    let mut rt = Runtime::new(state, view, (viewport, 900.0), Env::new(dark, 1.0));
                    rt.frame(0.0);
                    let first = column(&rt);
                    if let Some(column) = expected {
                        aligned(&rt, column);
                    } else {
                        expected = Some(first);
                    }
                    for _ in 0..24 {
                        rt.frame(STEP);
                        aligned(&rt, first);
                    }
                }
            }
        }
    }
}

#[test]
fn notebook_and_note_lens_preserve_the_column_and_native_source_copy() {
    for dark in [false, true] {
        for viewport in [780.0, 1600.0] {
            let mut rt = scene(dark, viewport, ReadingWidth::Standard);
            frames(&mut rt, 30);
            let expected = column(&rt);
            let source_path = element(&rt, "source-article").path;
            let paragraph = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.text
                        .as_deref()
                        .is_some_and(|s| s.starts_with("Good ideas"))
                })
                .unwrap();
            let selection_path = paragraph.path;
            let initial_path = selection_path.clone();
            rt.update(move |_, tx| tx.select_text(initial_path, 0..10));
            rt.frame(0.0);
            rt.frame(0.0);
            assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
            let clipboard = rune::clipboard::memory();
            rt.use_clipboard(&clipboard);
            rt.update(|_, tx| tx.focus("notes-toggle", true));
            rt.frame(0.0);
            rt.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::default(),
            });
            rt.frame(0.0);
            for _ in 0..36 {
                rt.frame(STEP);
                aligned(&rt, expected);
                assert_eq!(element(&rt, "source-article").path, source_path);
            }
            // Focus navigation may clear the previous selection. The stable
            // source path must still support a native range and Copy while
            // Notebook is open.
            rt.update(move |_, tx| tx.select_text(selection_path, 0..10));
            rt.frame(0.0);
            rt.frame(0.0);
            assert_eq!(rt.selected_text().as_deref(), Some("Good ideas"));
            rt.key(KeyEvent {
                key: Key::Command('c'),
                mods: Mods {
                    cmd: true,
                    ..Mods::default()
                },
            });
            rt.frame(0.0);
            assert_eq!(
                clipboard.text().as_deref().map(String::as_str),
                Some("Good ideas")
            );
            rt.update(|_, tx| tx.focus("notes-toggle", true));
            rt.frame(0.0);
            rt.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::default(),
            });
            rt.frame(0.0);
            frames(&mut rt, 36);
            click(&mut rt, "annotation-mark-one");
            frames(&mut rt, 30);
            click(&mut rt, "selection-add-note");
            for _ in 0..36 {
                rt.frame(STEP);
                aligned(&rt, expected);
                assert_eq!(element(&rt, "source-article").path, source_path);
            }
            assert!(rt.find("annotation-note-input").is_some());
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
            rt.frame(0.0);
            for _ in 0..36 {
                rt.frame(STEP);
                aligned(&rt, expected);
            }
        }
    }
}

#[test]
fn reading_frame_uses_the_actual_constrained_stage_width() {
    fn staged(state: &State, cx: &mut Cx<State>, width: f32) -> El {
        let theme = ResolvedTheme::get(state.appearance.settings, cx.system_dark());
        let mut overlays = Vec::new();
        let reader = super::reader::build(state, theme, &mut overlays, true);
        rune_kit::root(
            rune::col().w_full().h_full().items_start().child(
                rune::col()
                    .key("constrained-reader-stage")
                    .w(width)
                    .h(900.0)
                    .child(reader),
            ),
            overlays,
        )
    }
    fn narrow(state: &State, cx: &mut Cx<State>) -> El {
        staged(state, cx, 780.0)
    }
    fn wide(state: &State, cx: &mut Cx<State>) -> El {
        staged(state, cx, 1100.0)
    }
    for (stage, has_margin) in [
        (narrow as fn(&State, &mut Cx<State>) -> El, false),
        (wide as fn(&State, &mut Cx<State>) -> El, true),
    ] {
        let mut state = fixture(ReadingWidth::Standard);
        // Deliberately disagree with the real viewport: saved shell dimensions
        // cannot decide layout for an isolated story or constrained pane.
        state.shell.width = if has_margin { 320.0 } else { 1600.0 };
        let mut rt = Runtime::new(state, stage, (1600.0, 1000.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let first = column(&rt);
        assert_eq!(
            element(&rt, "source-reader").rect[2],
            if has_margin { 1100.0 } else { 780.0 }
        );
        assert_eq!(rt.find("annotation-margin").is_some(), has_margin);
        for _ in 0..24 {
            rt.frame(STEP);
            aligned(&rt, first);
        }
        rt.update(|s, tx| s.set_ai_view(AiView::Summary, tx));
        rt.frame(0.0);
        for _ in 0..24 {
            rt.frame(STEP);
            aligned(&rt, first);
        }
        assert_eq!(rt.find("annotation-margin").is_some(), has_margin);
    }
}

#[test]
fn documents_and_recordings_share_one_column_with_or_without_personal_notes() {
    fn document(state: &State, cx: &mut rune::Cx<State>) -> El {
        let theme = ResolvedTheme::get(state.appearance.settings, cx.system_dark());
        super::reader::build(state, theme, &mut Vec::new(), true)
    }
    fn measure(rt: &Runtime<State>) -> [f32; 2] {
        let rect = element(rt, "source-article").rect;
        [rect[0], rect[2]]
    }
    for dark in [false, true] {
        for viewport in [780.0, 900.0, 1120.0, 1600.0] {
            for width in ReadingWidth::ALL {
                let mut state = fixture(width);
                state
                    .library
                    .documents
                    .iter_mut()
                    .find(|d| d.id == "one")
                    .unwrap()
                    .kind = "audio_recording".into();
                state.meeting = crate::meeting_view::MeetingView::preview_scene(
                    crate::meeting_view::MeetingPhase::Ready,
                );
                state.meeting.document_id = Some("one".into());
                let mut rt = Runtime::new(state, document, (viewport, 1100.0), Env::new(dark, 1.0));
                rt.frame(0.0);
                rt.frame(0.0);
                let empty = measure(&rt);
                rt.update(|s, tx| {
                    s.library
                        .documents
                        .iter_mut()
                        .find(|d| d.id == "one")
                        .unwrap()
                        .kind = "web_article".into();
                    tx.instant();
                });
                rt.frame(0.0);
                let ordinary = measure(&rt);
                assert_eq!(
                    empty, ordinary,
                    "a recording without notes must use the ordinary document column; viewport={viewport}, width={width:?}"
                );
                rt.update(|s, tx| {
                    s.library
                        .documents
                        .iter_mut()
                        .find(|d| d.id == "one")
                        .unwrap()
                        .kind = "audio_recording".into();
                    s.meeting_notes_preview();
                    tx.instant();
                });
                rt.frame(0.0);
                assert_eq!(
                    measure(&rt),
                    ordinary,
                    "adding the first recording note must not move or resize the document"
                );
                let footer = element(&rt, "document-footer-main").rect;
                assert!(
                    (footer[0] - ordinary[0]).abs() < 0.5 && (footer[2] - ordinary[1]).abs() < 0.5,
                    "the note composer must use the shared document frame: {footer:?} vs {ordinary:?}"
                );
                if viewport >= 880.0 {
                    let margin = element(&rt, "annotation-margin").rect;
                    assert!((margin[0] - (ordinary[0] + ordinary[1] + 24.0)).abs() < 0.5);
                    assert_eq!(
                        rt.elements()
                            .iter()
                            .filter(|e| e
                                .key
                                .as_deref()
                                .is_some_and(|k| k.starts_with("recording-note-slot-")))
                            .count(),
                        1,
                        "recording notes belong to the shared gutter, once"
                    );
                }
                for key in [
                    "source-title",
                    "source-metadata",
                    "overview-card",
                    "recording-hero",
                ] {
                    let rect = element(&rt, key).rect;
                    assert!(
                        (rect[0] - ordinary[0]).abs() < 0.5 && (rect[2] - ordinary[1]).abs() < 0.5,
                        "{key} must use the shared reading column: {rect:?} vs {ordinary:?}"
                    );
                }
                rt.update(|s, tx| {
                    s.meeting_notes.journal.items.clear();
                    tx.instant();
                });
                rt.frame(0.0);
                assert_eq!(
                    measure(&rt),
                    ordinary,
                    "removing the last note must not recenter the document"
                );
            }
        }
    }
}
