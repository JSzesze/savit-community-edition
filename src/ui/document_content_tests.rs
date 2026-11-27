use super::*;
use rune::{ElementInfo, Env, Runtime};

fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn fixture(kind: &str, insights: bool) -> State {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.annotations.open = false;
    let document = state
        .library
        .documents
        .iter_mut()
        .find(|d| d.id == "one")
        .unwrap();
    document.kind = kind.into();
    document.thumbnail_url = Some("https://example.com/cover.png".into());
    state.reader.transcript_open = true;
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    state.ai.summary = Some("## Summary\n\nThe same document keeps its context.".into());
    if insights || kind == "audio_recording" {
        state.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Ready,
        );
        state.meeting.document_id = Some("one".into());
        state.meeting.transcript_text = "A transcript supplied with this document.".into();
    }
    state
}

fn labels(rt: &Runtime<State>) -> Vec<String> {
    let controls = element(rt, "document-content-switch");
    rt.elements()
        .into_iter()
        .filter(|e| {
            !e.exiting && e.role == "radio" && e.path.starts_with(&(controls.path.clone() + "/"))
        })
        .filter_map(|e| e.label)
        .collect()
}

fn choose(rt: &mut Runtime<State>, label: &str) {
    rt.update(|s, tx| tx.scroll_into_view_in(s.selected_reader_key(), "document-content-controls"));
    rt.frame(0.0);
    let controls = element(rt, "document-content-switch");
    let choice = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.role == "radio"
                && e.label.as_deref() == Some(label)
                && e.path.starts_with(&(controls.path.clone() + "/"))
        })
        .unwrap();
    let [x, y, w, h] = choice.visible;
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(0.0);
    rt.frame(0.3);
}

#[test]
fn content_controls_follow_available_document_content() {
    for (kind, expected) in [
        ("web_article", vec!["Document", "Summary"]),
        ("text", vec!["Document", "Summary"]),
        ("youtube", vec!["Transcript", "Summary"]),
        ("audio_recording", vec!["Insights", "Transcript", "Summary"]),
    ] {
        let mut rt = Runtime::new(
            fixture(kind, false),
            view,
            (1120.0, 900.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.0);
        assert_eq!(labels(&rt), expected);
    }
}

#[test]
fn every_type_uses_the_same_document_frame_and_content_controls_when_available() {
    for kind in ["web_article", "text", "youtube", "audio_recording"] {
        for dark in [false, true] {
            for size in [(780.0, 560.0), (1120.0, 900.0)] {
                let mut rt = Runtime::new(fixture(kind, true), view, size, Env::new(dark, 1.0));
                rt.frame(0.0);
                rt.frame(0.0);
                assert_eq!(labels(&rt), ["Insights", "Transcript", "Summary"]);
                let media = if kind == "audio_recording" {
                    "recording-hero"
                } else {
                    "source-cover-slot"
                };
                let keys = [
                    "source-reader",
                    "source-scroll-one",
                    "source-article",
                    "source-title",
                    "source-metadata",
                    "overview-card",
                    media,
                    "document-content-controls",
                ];
                let baseline: Vec<_> = keys.iter().map(|key| element(&rt, key)).collect();
                for label in ["Transcript", "Summary", "Insights", "Summary", "Insights"] {
                    choose(&mut rt, label);
                    for (key, before) in keys.iter().zip(&baseline) {
                        let after = element(&rt, key);
                        assert_eq!(
                            after.path, before.path,
                            "{kind} replaced {key} while choosing {label}"
                        );
                        assert!((after.rect[0] - before.rect[0]).abs() < 0.5);
                        assert!((after.rect[2] - before.rect[2]).abs() < 0.5);
                    }
                    assert_eq!(rt.find("summary-markdown").is_some(), label == "Summary");
                    assert!(rt.find("reader-content").is_none());
                    assert!(rt.find("summary-article").is_none());
                    assert!(rt.find("summary-scroll-one").is_none());
                    assert!(rt.find("summary-back-to-document").is_none());
                }
            }
        }
    }
}
