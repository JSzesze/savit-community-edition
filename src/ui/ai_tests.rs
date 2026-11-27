use super::*;
use crate::ai::{AiView, SummaryFormat};
use rune::{Env, Runtime};

fn scene(dark: bool, size: (f32, f32)) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    state.ai.has_notes = true;
    state.ai.summary =
        Some("## A useful summary\n\nThe previous successful summary stays readable.".into());
    state.ai.status = Some("ready".into());
    let mut runtime = Runtime::new(state, view, size, Env::new(dark, 1.0));
    runtime.frame(0.0);
    runtime
}

fn click(runtime: &mut Runtime<State>, key: &str) {
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

#[test]
fn overview_opens_summary_and_returns_without_changing_the_canonical_source() {
    for dark in [false, true] {
        for size in [(1120.0, 760.0), (780.0, 560.0)] {
            let mut runtime = scene(dark, size);
            let source = runtime.state.reader.source.clone();
            let sources = runtime.state.reader.sources.clone();
            click(&mut runtime, "overview-read-summary");
            assert_eq!(runtime.state.ai.view, AiView::Summary);
            assert!(runtime.find("summary-markdown").is_some());
            assert!(runtime.find("source-scroll-one").is_some());
            assert!(runtime.find("source-markdown").is_none());
            assert!(runtime.find("summary-include-notes").is_some());
            let controls = runtime
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("summary-controls"))
                .unwrap();
            assert!(controls.rect[0] >= 0.0 && controls.rect[0] + controls.rect[2] <= size.0 + 0.5);
            click(&mut runtime, "summary-include-notes");
            assert!(runtime.state.ai.include_notes);
            click(&mut runtime, "document-content-switch/segment0");
            assert_eq!(runtime.state.ai.view, AiView::Source);
            assert_eq!(runtime.state.reader.source, source);
            assert_eq!(runtime.state.reader.sources, sources);
        }
    }
}

#[test]
fn returning_to_saved_summary_has_content_on_the_first_native_frame() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1120.0, 760.0));
        for _ in 0..8 {
            rt.update(|s, tx| {
                s.select("two".into());
                s.select("one".into());
                s.set_ai_view(AiView::Summary, tx);
            });
            rt.frame(0.0);
            assert!(rt.find("summary-markdown").is_some());
            assert!(rt.find("summary-loading").is_none());
            assert!(rt.find("summary-empty").is_none());
        }
    }
}

#[test]
fn formats_are_a_named_native_picker_and_hide_unavailable_notes() {
    let mut runtime = scene(false, (780.0, 560.0));
    click(&mut runtime, "overview-read-summary");
    click(&mut runtime, "summary-format-trigger");
    assert!(runtime.state.ai.format_open);
    let options: Vec<_> = runtime
        .elements()
        .into_iter()
        .filter(|e| e.role == "option")
        .collect();
    assert_eq!(options.len(), 5);
    let academic = options
        .iter()
        .find(|e| e.label.as_deref() == Some(SummaryFormat::Academic.label()))
        .unwrap();
    let [x, y, w, h] = academic.rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.0);
    assert_eq!(runtime.state.ai.format, SummaryFormat::Academic);
    assert!(!runtime.state.ai.format_open);
    runtime.update(|s, _| s.ai.has_notes = false);
    runtime.frame(0.0);
    assert!(runtime.find("summary-include-notes").is_none());
}

#[test]
fn running_failed_and_offline_states_keep_the_previous_summary_readable() {
    let mut runtime = scene(true, (1120.0, 760.0));
    click(&mut runtime, "overview-read-summary");
    runtime.update(|s, _| s.ai.status = Some("running".into()));
    runtime.frame(0.0);
    assert!(runtime.find("summary-progress").is_some());
    assert!(runtime.find("summary-cancel").is_some());
    assert!(runtime.find("summary-generate").is_none());
    assert!(runtime.find("summary-markdown").is_some());
    runtime.update(|s, _| {
        s.ai.status = Some("failed".into());
        s.ai.error = Some("Pro is required to generate summaries.".into());
    });
    runtime.frame(0.0);
    assert!(runtime.find("summary-error").is_some());
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("summary-generate")
                && e.label.as_deref() == Some("Retry summary"))
    );
    assert!(runtime.find("summary-markdown").is_some());
    runtime.update(|s, _| {
        s.ai.offline = true;
        s.ai.error = None;
    });
    runtime.frame(0.0);
    assert!(runtime.find("summary-offline").is_some());
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("summary-generate") && !e.focusable)
    );
    assert!(runtime.find("summary-markdown").is_some());
}

#[test]
fn cleanup_is_an_explicit_eligible_source_action_with_cancellation() {
    let mut runtime = scene(false, (1120.0, 760.0));
    assert!(runtime.find("transcript-clean").is_none());
    runtime.update(|s, tx| {
        s.library
            .documents
            .iter_mut()
            .find(|d| d.id == "three")
            .unwrap()
            .kind = "youtube".into();
        s.select("three".into());
        s.ai.loaded = true;
        s.ai.can_clean = true;
        tx.instant();
    });
    runtime.frame(0.0);
    assert!(runtime.find("transcript-clean").is_none());
    assert!(runtime.find("source-markdown").is_none());
    click(&mut runtime, "transcript-open");
    assert!(runtime.find("transcript-clean").is_some());
    runtime.update(|s, _| s.ai.cleanup_status = Some("running".into()));
    runtime.frame(0.0);
    assert!(runtime.find("transcript-clean-progress").is_some());
    assert!(runtime.find("transcript-clean-cancel").is_some());
    assert!(runtime.find("source-markdown").is_some());
}

#[test]
fn video_transcripts_are_deliberate_and_open_only_the_selected_rendition() {
    for dark in [false, true] {
        for cleaned in [false, true] {
            let mut rt = scene(dark, (1120.0, 760.0));
            rt.update(|s, tx| {
                s.library
                    .documents
                    .iter_mut()
                    .find(|d| d.id == "three")
                    .unwrap()
                    .kind = "youtube".into();
                s.select("three".into());
                s.ai.loaded = true;
                s.ai.has_cleaned_transcript = true;
                s.ai.summary =
                    Some("## Saved summary\n\nRead without opening a transcript.".into());
                tx.instant();
            });
            rt.frame(0.0);
            assert!(rt.find("transcript-entry").is_some());
            assert!(rt.find("source-markdown").is_none());
            assert!(rt.find("cleaned-markdown").is_none());
            assert!(rt.state.reader.source.is_none());
            assert!(rt.state.reader.source_requests.is_empty());
            assert!(!rt.state.reader.transcript_open);
            click(
                &mut rt,
                if cleaned {
                    "transcript-open-cleaned"
                } else {
                    "transcript-open"
                },
            );
            assert!(rt.state.reader.transcript_open);
            assert!(rt.find("transcript-entry").is_none());
            assert_eq!(rt.state.ai.show_cleaned, cleaned);
            if cleaned {
                assert!(rt.find("cleaned-transcript-loading").is_some());
                assert!(rt.find("source-markdown").is_none());
                assert!(rt.state.reader.source.is_none());
                assert!(rt.state.reader.source_requests.is_empty());
            } else {
                assert!(rt.find("source-markdown").is_some());
                assert!(rt.find("cleaned-transcript-loading").is_none());
            }
        }
    }
}

#[test]
fn minimum_window_keeps_summary_actions_inside_the_reading_column() {
    for dark in [false, true] {
        for status in ["idle", "queued", "running", "ready", "failed"] {
            let mut runtime = scene(dark, (780.0, 560.0));
            click(&mut runtime, "overview-read-summary");
            runtime.update(|s, _| {
                s.ai.status = Some(status.into());
                if status == "failed" {
                    s.ai.error =
                        Some("Generation failed. Your previous summary is preserved.".into());
                }
            });
            runtime.frame(0.0);
            let elements = runtime.elements();
            let controls = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("summary-controls"))
                .unwrap();
            for key in [
                "summary-format-trigger",
                "summary-generate",
                "summary-cancel",
            ] {
                if let Some(action) = elements.iter().find(|e| e.key.as_deref() == Some(key)) {
                    assert!(
                        action.rect[2] > 0.0 && action.rect[3] > 0.0,
                        "{status}: {key} remains visible"
                    );
                    assert!(
                        action.rect[0] >= controls.rect[0] - 0.5
                            && action.rect[0] + action.rect[2]
                                <= controls.rect[0] + controls.rect[2] + 0.5,
                        "{status}: {key} stays inside the reading column"
                    );
                }
            }
        }
    }
}

#[test]
fn failed_initial_reads_offer_retry_and_background_refresh_does_not_flash_loading() {
    let mut runtime = scene(false, (780.0, 560.0));
    click(&mut runtime, "overview-read-summary");
    runtime.update(|s, _| {
        s.ai.loaded = false;
        s.ai.loading = false;
        s.ai.summary = None;
        s.ai.error = Some("The service is temporarily unavailable.".into());
    });
    runtime.frame(0.0);
    assert!(runtime.find("summary-error").is_some());
    assert!(runtime.find("summary-refresh").is_some());
    assert!(runtime.find("summary-loading").is_none());
    let empty = runtime
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("summary-empty"))
        .unwrap();
    assert!(
        empty
            .text
            .as_deref()
            .unwrap_or_default()
            .contains("unavailable")
    );
    click(&mut runtime, "summary-refresh");
    runtime.update(|s, _| {
        s.ai.loaded = true;
        s.ai.loading = true;
        s.ai.summary = Some("An existing summary.".into());
        s.ai.error = None;
    });
    runtime.frame(0.0);
    assert!(runtime.find("summary-loading").is_none());
    assert!(runtime.find("summary-markdown").is_some());
}

#[test]
fn reader_headers_omit_content_tabs_for_every_document_kind() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1120.0, 760.0)] {
            for kind in ["web_article", "youtube", "audio_recording"] {
                for mode in [AiView::Source, AiView::Summary] {
                    let mut state = State::default();
                    crate::library_scene(&mut state);
                    state
                        .library
                        .documents
                        .iter_mut()
                        .find(|d| d.id == "one")
                        .unwrap()
                        .kind = kind.into();
                    state.ai.view = mode;
                    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
                    for dt in [0.0, 0.3] {
                        rt.frame(dt);
                        let elements = rt.elements();
                        let toolbar = elements
                            .iter()
                            .find(|e| e.key.as_deref() == Some("reader-toolbar") && !e.exiting)
                            .unwrap();
                        assert!(rt.find("reader-content").is_none());
                        assert!(
                            !elements
                                .iter()
                                .any(|e| e.path.starts_with(&(toolbar.path.clone() + "/"))
                                    && e.role == "radio")
                        );
                        let controls: Vec<_> = [
                            "previous-source",
                            "next-source",
                            "notes-toggle",
                            "info-toggle",
                            "open-original",
                        ]
                        .iter()
                        .filter_map(|key| {
                            elements
                                .iter()
                                .find(|e| e.key.as_deref() == Some(*key) && !e.exiting)
                        })
                        .collect();
                        for (i, control) in controls.iter().enumerate() {
                            let [x, y, w, h] = control.rect;
                            assert!(
                                x >= toolbar.rect[0] - 0.5
                                    && x + w <= toolbar.rect[0] + toolbar.rect[2] + 0.5
                            );
                            for other in controls.iter().skip(i + 1) {
                                let [ox, oy, ow, oh] = other.rect;
                                assert!(
                                    x + w <= ox + 0.5
                                        || ox + ow <= x + 0.5
                                        || y + h <= oy + 0.5
                                        || oy + oh <= y + 0.5,
                                    "{kind}: {} overlaps {}",
                                    control.path,
                                    other.path
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn summary_options_fixture(state: &State, cx: &mut rune::Cx<State>) -> rune::El {
    let theme = crate::theme::ResolvedTheme::get(state.appearance.settings, cx.system_dark());
    let mut overlays = Vec::new();
    let options = super::ai::summary_controls(state, theme, &mut overlays);
    rune_kit::root(
        rune::col()
            .w_full()
            .h_full()
            .padding(16.0)
            .fill(theme.colors.page)
            .child(options),
        overlays,
    )
}

#[test]
fn summary_options_wrap_real_controls_inside_compact_fixture_widths() {
    for dark in [false, true] {
        for width in [240.0, 360.0, 640.0] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            state.ai.loaded = true;
            state.ai.can_summarize = true;
            state.ai.has_notes = true;
            state.ai.summary = Some("A saved summary.".into());
            state.ai.status = Some("failed".into());
            state.ai.error = Some("An update could not finish. Try again.".into());
            let mut rt = Runtime::new(
                state,
                summary_options_fixture,
                (width, 600.0),
                Env::new(dark, 1.0),
            );
            rt.frame(0.0);
            let elements = rt.elements();
            let named = |key: &str| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                    .unwrap_or_else(|| panic!("missing {key} at {width}"))
            };
            let panel = named("summary-controls").rect;
            let picker = named("summary-format-trigger").rect;
            let action = named("summary-generate").rect;
            for (key, rect) in [
                ("format", picker),
                ("primary action", action),
                ("notes", named("summary-include-notes").rect),
                ("feedback", named("summary-feedback").rect),
            ] {
                assert!(
                    rect[0] >= panel[0] + 13.5 && rect[0] + rect[2] <= panel[0] + panel[2] - 13.5,
                    "{key} escapes the options padding at {width}: {rect:?} in {panel:?}"
                );
            }
            assert!(picker[2] >= 64.0 && action[2] >= 64.0);
            assert!(
                picker[0] + picker[2] <= action[0] + 0.5
                    || action[0] + action[2] <= picker[0] + 0.5
                    || picker[1] + picker[3] <= action[1] + 0.5
                    || action[1] + action[3] <= picker[1] + 0.5,
                "Format and retry overlap at {width}"
            );
            if width == 240.0 {
                assert!(
                    action[1] >= picker[1] + picker[3],
                    "The primary action wraps at compact fixture widths"
                );
            }
        }
    }
}

#[test]
fn summary_progress_uses_shared_feedback_and_removes_live_loading_after_completion() {
    let mut rt = scene(false, (1120.0, 760.0));
    let original = rt.state.reader.sources.clone();
    click(&mut rt, "overview-read-summary");
    rt.update(|s, _| s.ai.status = Some("running".into()));
    rt.frame(0.0);
    assert!(rt.find("summary-progress").is_some());
    assert!(rt.find("summary-preserved").is_some());
    assert!(rt.elements().iter().any(|e| {
        e.path.contains("summary-progress/")
            && e.key.as_deref() == Some("summary-progress-symbol-Working")
    }));
    rt.update(|s, _| s.ai.status = Some("ready".into()));
    rt.frame(0.0);
    for _ in 0..36 {
        rt.frame(1.0 / 120.0);
    }
    assert!(rt.find("summary-progress").is_none());
    assert!(!rt.elements().iter().any(|e| {
        e.path.contains("summary-progress/")
            && e.key.as_deref() == Some("summary-progress-symbol-Working")
    }));
    assert!(rt.find("summary-markdown").is_some());
    assert_eq!(rt.state.reader.sources, original);
}
