//! Capture health and Stop stay visible while review content grows or scrolls.
use super::*;
use crate::meeting_view::{
    MeetingNote, MeetingPhase, MeetingPoint, MeetingSection, SourceHealth, TranscriptTurn,
};
use rune::{Cx, ElementInfo, Env, Runtime};

fn widget_view(state: &State, cx: &mut Cx<State>) -> rune::El {
    meeting::widget(
        state,
        ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
    )
}
fn reader_view(state: &State, cx: &mut Cx<State>) -> rune::El {
    super::reader::build(
        state,
        ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
        &mut Vec::new(),
        true,
    )
}
fn document_state(mut state: State) -> State {
    let id = state
        .meeting
        .document_id
        .clone()
        .unwrap_or_else(|| "meeting-preview".into());
    if !state.library.documents.iter().any(|d| d.id == id) {
        state.library.documents.push(crate::client::Document {
            id: id.clone(),
            title: state.meeting.display_title().into(),
            kind: "audio_recording".into(),
            ..Default::default()
        });
    }
    state.meeting.document_id = Some(id.clone());
    state.reader.selected = Some(id);
    state
}

fn element(runtime: &Runtime<State>, key: &str) -> ElementInfo {
    runtime
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}
fn note() -> MeetingNote {
    MeetingNote {
        title: "Planning review".into(),
        sections: (0..25)
            .map(|index| MeetingSection {
                id: index.to_string(),
                heading: format!("Topic {index}"),
                points: vec![MeetingPoint {
                    id: "point".into(),
                    text: "A long conversation point with evidence. ".repeat(30),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
    }
}

fn long_meeting(phase: MeetingPhase) -> State {
    let mut state = State::default();
    state.meeting = crate::meeting_view::MeetingView::preview_scene(phase);
    state.meeting.transcript = (0..60)
        .map(|index| TranscriptTurn {
            id: index.to_string(),
            speaker: if index % 2 == 0 { "You" } else { "Them" }.into(),
            start_seconds: index as f64 * 20.0,
            text: format!(
                "Transcript passage {index}. {}",
                "Keep the full conversation available for review. ".repeat(6)
            ),
        })
        .collect();
    state.meeting.live_note = Some(note());
    state.meeting.final_note = Some(note());
    state
}

fn click(runtime: &mut Runtime<State>, key: &str) {
    if runtime
        .elements()
        .into_iter()
        .any(|e| e.key.as_deref() == Some(key) && e.visible[3] < e.rect[3] * 0.5)
    {
        runtime.update(|s, tx| tx.scroll_into_view_in(s.selected_reader_key(), key));
        runtime.frame(0.0);
    }
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
    runtime.frame(0.2);
}

fn click_labeled_button(runtime: &mut Runtime<State>, label: &str) {
    let button = runtime
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing button {label}"));
    assert!(
        button.visible[2] > 0.0 && button.visible[3] > 0.0,
        "{label} is not visible"
    );
    let x = button.visible[0] + button.visible[2] / 2.0;
    let y = button.visible[1] + button.visible[3] / 2.0;
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
    runtime.frame(0.2);
}

fn click_meeting_tab(runtime: &mut Runtime<State>, label: &str) {
    runtime
        .update(|s, tx| tx.scroll_into_view_in(s.selected_reader_key(), "document-content-switch"));
    runtime.frame(0.0);
    let choice = runtime
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.role == "radio" && e.label.as_deref() == Some(label))
        .expect("meeting content choice");
    let x = choice.rect[0] + choice.rect[2] / 2.0;
    let y = choice.rect[1] + choice.rect[3] / 2.0;
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
    runtime.frame(0.2);
}

fn click_meeting_content(runtime: &mut Runtime<State>, transcript: bool) {
    click_meeting_tab(runtime, if transcript { "Transcript" } else { "Insights" });
}

fn visible_inside(node: &ElementInfo, size: (f32, f32)) {
    assert!(
        node.visible[2] > 0.0 && node.visible[3] > 0.0,
        "{} has no visible area: {:?}",
        node.key.as_deref().unwrap_or("element"),
        node
    );
    assert!(
        node.rect[0] >= -0.5
            && node.rect[1] >= -0.5
            && node.rect[0] + node.rect[2] <= size.0 + 0.5
            && node.rect[1] + node.rect[3] <= size.1 + 0.5,
        "{} escaped the workspace: {:?}",
        node.key.as_deref().unwrap_or("element"),
        node.rect
    );
}

#[test]
fn compact_capture_keeps_stop_and_degraded_source_health_visible_with_long_live_notes() {
    for dark in [false, true] {
        let mut state = State::default();
        state.meeting.phase = MeetingPhase::Recording;
        state.meeting.title = "Planning review".into();
        state.meeting.microphone = SourceHealth {
            label: "Capturing".into(),
            available: true,
            level: 0.3,
        };
        state.meeting.system_audio = SourceHealth {
            label: "Unavailable · microphone only".into(),
            available: false,
            level: 0.0,
        };
        state.meeting.live_note = Some(note());
        let mut runtime = Runtime::new(state, widget_view, (420.0, 190.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        for key in [
            "meeting-stop",
            "meeting-microphone-health",
            "meeting-system-health",
            "meeting-live-preview",
        ] {
            let node = element(&runtime, key);
            assert!(
                node.rect[1] >= 0.0 && node.rect[1] + node.rect[3] <= 190.5,
                "{key} escaped compact widget: {:?}",
                node.rect
            );
        }
        let system = element(&runtime, "meeting-system-health");
        assert_eq!(system.role, "status");
        assert!(system.label.unwrap().contains("microphone only"));
    }
}

#[test]
fn meeting_document_scrolls_title_recorder_and_sections_together_while_composer_stays_reachable() {
    for dark in [false, true] {
        for size in [(1040.0, 760.0), (560.0, 760.0)] {
            for phase in [MeetingPhase::Recording, MeetingPhase::Ready] {
                let mut state = long_meeting(phase);
                state.meeting_notes.draft =
                    rune::TextEdit::new("Keep this thought while reviewing");
                let mut runtime = Runtime::new(
                    document_state(state),
                    reader_view,
                    size,
                    Env::new(dark, 1.0),
                );
                runtime.frame(0.0);
                runtime.frame(0.0);
                assert!(runtime.find("meeting-transcript-pane").is_none());
                assert!(runtime.find("meeting-insights-pane").is_none());
                assert!(
                    runtime.find("meeting-transcript").is_none(),
                    "the transcript archive is disclosed on demand"
                );
                assert!(runtime.find("meeting-tabs").is_none());
                let hero = element(&runtime, "recording-hero");
                let composer = element(&runtime, "meeting-section-note-composer");
                visible_inside(&hero, size);
                visible_inside(&composer, size);
                let fixed = if phase == MeetingPhase::Recording {
                    "recorder-transport"
                } else {
                    "meeting-audio-transport"
                };
                let transport = element(&runtime, fixed).rect;
                let title = element(&runtime, "source-title").rect;
                let tools = element(&runtime, "document-content-controls").rect;
                let section = if phase == MeetingPhase::Recording {
                    "meeting-section-live-0"
                } else {
                    "meeting-section-final-0"
                };
                runtime.update(|_, tx| {
                    tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 0.0)
                });
                runtime.frame(0.0);
                let before = element(&runtime, section).rect;
                runtime.update(|_, tx| {
                    tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 500.0)
                });
                runtime.frame(0.0);
                assert!(
                    element(&runtime, section).rect[1] < before[1] - 100.0,
                    "the section stack must actually scroll"
                );
                let delta = element(&runtime, "recording-hero").rect[1] - hero.rect[1];
                assert!(
                    delta < -100.0,
                    "the recorder occupies the normal scrolling hero position"
                );
                assert!((element(&runtime, "source-title").rect[1] - title[1] - delta).abs() < 0.5);
                assert!((element(&runtime, fixed).rect[1] - transport[1] - delta).abs() < 0.5);
                assert!(
                    (element(&runtime, "document-content-controls").rect[1] - tools[1] - delta).abs()
                        < 0.5
                );
                assert_eq!(
                    element(&runtime, "meeting-section-note-composer").rect,
                    composer.rect
                );
                click_meeting_content(&mut runtime, true);
                assert!(runtime.state.meeting.show_transcript);
                assert!(runtime.find("meeting-transcript").is_some());
                assert!(runtime.find(section).is_none());
                visible_inside(&element(&runtime, "source-scroll-meeting-preview"), size);
                let changed = element(&runtime, "recording-hero");
                assert_eq!(changed.path, hero.path);
                assert_eq!(
                    [changed.rect[0], changed.rect[2], changed.rect[3]],
                    [hero.rect[0], hero.rect[2], hero.rect[3]]
                );
                assert_eq!(
                    element(&runtime, "meeting-section-note-composer").rect,
                    composer.rect
                );
                click_meeting_content(&mut runtime, false);
                assert!(!runtime.state.meeting.show_transcript);
                assert!(runtime.find("meeting-transcript").is_none());
                assert!(runtime.find(section).is_some());
                assert_eq!(
                    runtime.state.meeting_notes.draft.text,
                    "Keep this thought while reviewing"
                );
                assert_eq!(runtime.state.meeting.phase, phase);
            }
        }
    }
}

#[test]
fn preparing_capture_has_stop_and_my_notes_does_not_replace_ai_content() {
    let mut state = State::default();
    state.meeting.phase = MeetingPhase::Preparing;
    let mut runtime = Runtime::new(state, widget_view, (420.0, 190.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    assert!(runtime.find("meeting-stop").is_some());
    assert!(runtime.find("meeting-start").is_none());

    let mut state = State::default();
    state.meeting.phase = MeetingPhase::Ready;
    state.meeting.notes_open = true;
    state.meeting.notes = rune::TextEdit::new("Private observation");
    state.meeting.live_note = Some(note());
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (780.0, 560.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(runtime.find("meeting-notes-input").is_some());
    assert!(runtime.find("recording-hero").is_some());
    assert!(runtime.find("source-scroll-meeting-preview").is_some());
    assert!(runtime.find("meeting-section-live-0").is_some());
    assert!(runtime.find("meeting-tabs").is_none());
    assert_eq!(runtime.state.meeting.notes.text, "Private observation");
    assert_eq!(
        runtime.state.meeting.live_note.as_ref().unwrap().title,
        "Planning review"
    );
}

#[test]
fn recording_in_the_document_reader_keeps_stop_reachable_without_a_duplicate_widget() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1728.0, 1000.0)] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            state.select("three".into());
            state.meeting = long_meeting(MeetingPhase::Recording).meeting;
            state.meeting.document_id = Some("three".into());
            let mut runtime = Runtime::new(state, view, size, Env::new(dark, 1.0));
            runtime.frame(0.0);
            runtime.frame(0.0);
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("meeting-widget").is_none());
            assert!(runtime.find("reader-toolbar").is_some());
            assert!(runtime.find("reader-content").is_none());
            assert!(runtime.find("document-content-switch").is_some());
            for control in ["sources-toggle", "info-toggle"] {
                assert!(
                    runtime.find(control).is_some(),
                    "missing shared meeting control {control}"
                );
            }
            assert!(runtime.find("sources-pane").is_some());
            assert!(runtime.find("meeting-tabs").is_none());
            visible_inside(&element(&runtime, "recording-hero"), size);
            visible_inside(&element(&runtime, "source-scroll-three"), size);
            assert_eq!(
                runtime
                    .elements()
                    .iter()
                    .filter(|e| !e.exiting && e.key.as_deref() == Some("recorder-transport"))
                    .count(),
                1
            );
            let stop = element(&runtime, "recorder-transport");
            assert!(stop.rect[1] >= 0.0 && stop.rect[1] + stop.rect[3] <= size.1);
            runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-three", 0.0, 500.0));
            runtime.frame(0.0);
            runtime.frame(0.0);
            visible_inside(&element(&runtime, "meeting-toolbar-stop"), size);
            runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-three", 0.0, 0.0));
            runtime.frame(0.0);
            let (x, y) = runtime.find("info-toggle").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert!(
                runtime.find("info-surface").is_some(),
                "meeting retains shared title/workspace/tag editing"
            );
        }
    }
}

#[test]
fn personal_notes_disclosure_keeps_recording_cards_and_preserves_private_content() {
    for size in [(1040.0, 760.0), (560.0, 760.0)] {
        let mut state = long_meeting(MeetingPhase::Recording);
        state.meeting.notes = rune::TextEdit::new("Private observation that AI must not replace");
        state.meeting.saved_notes = "An older private note".into();
        let mut runtime = Runtime::new(
            document_state(state),
            reader_view,
            size,
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(0.0);
        let transcript = runtime.state.meeting.transcript_text.clone();
        let live_text = runtime.state.meeting.live_note.as_ref().unwrap().sections[0].points[0]
            .text
            .clone();
        assert!(runtime.find("meeting-notes-input").is_none());
        click(&mut runtime, "meeting-notes-toggle");
        assert!(runtime.state.meeting.notes_open);
        assert!(runtime.find("meeting-notes-input").is_some());
        assert!(runtime.find("meeting-section-live-0").is_some());
        assert!(runtime.find("meeting-transcript").is_none());
        visible_inside(&element(&runtime, "recording-hero"), size);
        visible_inside(&element(&runtime, "source-scroll-meeting-preview"), size);
        visible_inside(&element(&runtime, "recorder-transport"), size);
        assert_eq!(
            runtime.state.meeting.notes.text,
            "Private observation that AI must not replace"
        );
        assert!(runtime.state.meeting.notes_dirty());
        click(&mut runtime, "meeting-notes-toggle");
        assert!(!runtime.state.meeting.notes_open);
        assert!(runtime.find("meeting-notes-input").is_none());
        assert_eq!(
            runtime.state.meeting.notes.text,
            "Private observation that AI must not replace"
        );
        assert_eq!(runtime.state.meeting.transcript_text, transcript);
        assert_eq!(
            runtime.state.meeting.live_note.as_ref().unwrap().sections[0].points[0].text,
            live_text
        );
        assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
    }
}

#[test]
fn live_topics_breathe_for_two_sections_and_respect_explicit_disclosure_choices() {
    fn topic(id: &str, heading: &str, start: f64) -> MeetingSection {
        MeetingSection {
            id: id.into(),
            heading: heading.into(),
            start_seconds: Some(start),
            points: vec![MeetingPoint {
                id: "point".into(),
                text: format!("Useful evidence-backed detail for {heading}."),
                ..Default::default()
            }],
        }
    }
    for dark in [false, true] {
        for size in [(1040.0, 760.0), (560.0, 760.0)] {
            let mut state = State::default();
            state.meeting =
                crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording);
            state.meeting.live_note = Some(MeetingNote {
                title: "Design sync".into(),
                sections: vec![
                    topic("earlier", "Earlier topic", 0.0),
                    topic("second", "Second topic", 60.0),
                    topic("third", "Third topic", 120.0),
                    topic("fourth", "Fourth topic", 180.0),
                ],
            });
            let mut runtime = Runtime::new(
                document_state(state),
                reader_view,
                size,
                Env::new(dark, 1.0),
            );
            runtime.frame(0.0);
            runtime.frame(0.0);
            assert!(runtime.find("meeting-section-live-earlier").is_some());
            assert_eq!(
                element(&runtime, "meeting-section-time-live-earlier")
                    .text
                    .as_deref(),
                Some("0:00–1:00"),
                "a collapsed title retains its associated time span"
            );
            assert!(
                runtime.find("meeting-point-live-earlier-point").is_none(),
                "an old section settles into a title after two newer sections"
            );
            for id in ["second", "third", "fourth"] {
                assert!(
                    runtime
                        .find(&format!("meeting-point-live-{id}-point"))
                        .is_some(),
                    "{id} remains open during the breathing period"
                );
            }
            runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 0.0));
            runtime.frame(0.0);
            click_labeled_button(&mut runtime, "Expand Earlier topic");
            assert!(
                runtime
                    .state
                    .meeting
                    .expanded_sections
                    .contains("live-earlier")
            );
            assert_eq!(
                runtime.state.meeting_note_target().as_deref(),
                Some("earlier"),
                "focusing an earlier card retargets the composer"
            );
            assert!(runtime.find("meeting-point-live-earlier-point").is_some());
            runtime.update(|s, _| {
                s.meeting.live_note.as_mut().unwrap().sections.push(topic(
                    "fifth",
                    "Fifth topic",
                    240.0,
                ))
            });
            runtime.frame(0.0);
            assert!(
                runtime.find("meeting-point-live-earlier-point").is_some(),
                "new live sections preserve a manually expanded card"
            );
            assert_eq!(
                runtime.state.meeting_note_target().as_deref(),
                Some("earlier"),
                "new live sections do not steal the composer target"
            );
            assert!(
                runtime.find("meeting-point-live-second-point").is_none(),
                "the breathing period expires after two newer completed sections"
            );
            for id in ["third", "fourth", "fifth"] {
                assert!(
                    runtime
                        .find(&format!("meeting-point-live-{id}-point"))
                        .is_some()
                );
            }
            runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 0.0));
            runtime.frame(0.0);
            click_labeled_button(&mut runtime, "Collapse Earlier topic");
            assert!(
                runtime
                    .state
                    .meeting
                    .collapsed_sections
                    .contains("live-earlier")
            );
            runtime.update(|s, _| {
                s.meeting.live_note.as_mut().unwrap().sections.push(topic(
                    "sixth",
                    "Sixth topic",
                    300.0,
                ))
            });
            runtime.frame(0.0);
            assert!(
                runtime.find("meeting-point-live-earlier-point").is_none(),
                "manual collapse survives subsequent sections"
            );
            assert!(runtime.find("meeting-point-live-sixth-point").is_some());
            assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
            visible_inside(&element(&runtime, "recorder-transport"), size);
            click(&mut runtime, "meeting-note-follow");
            assert_eq!(
                runtime.state.meeting_note_target().as_deref(),
                Some("sixth")
            );
        }
    }
}

#[test]
fn minimum_shell_keeps_recorder_and_useful_card_viewport_when_personal_notes_open() {
    let size = (780.0, 560.0);
    for dark in [false, true] {
        for phase in [MeetingPhase::Recording, MeetingPhase::Ready] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            state.select("three".into());
            state.meeting = crate::meeting_view::MeetingView::preview_scene(phase);
            state.meeting.document_id = Some("three".into());
            state.meeting.notes_open = true;
            let mut runtime = Runtime::new(state, view, size, Env::new(dark, 1.0));
            runtime.frame(0.0);
            runtime.frame(0.0);
            let drawer = element(&runtime, "meeting-notes-drawer");
            visible_inside(&drawer, size);
            assert!(
                drawer.rect[3] <= 140.5,
                "notes must leave room for the recording: {:?}",
                drawer.rect
            );
            let body = element(&runtime, "source-scroll-three");
            assert!(
                body.visible[3] >= 70.0,
                "the card viewport needs useful reading height: {:?}",
                body.visible
            );
            assert!(
                body.visible[1] + body.visible[3] <= drawer.rect[1] + 0.5,
                "notes must not cover the card viewport"
            );
            let control = if phase == MeetingPhase::Recording {
                "recorder-transport"
            } else {
                "meeting-audio-transport"
            };
            visible_inside(&element(&runtime, control), size);
            assert!(runtime.find("meeting-notes-input").is_some());
            assert!(runtime.find("meeting-tabs").is_none());
            assert!(runtime.find("meeting-transcript").is_none());
        }
    }
}

#[test]
fn recording_components_keep_the_document_frame_across_library_gallery_and_widget_navigation() {
    use crate::layout::LibraryView;
    for dark in [false, true] {
        for preferred in [LibraryView::List, LibraryView::Gallery] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            state.select("three".into());
            state.shell.library_view = preferred;
            state.gallery.reading = preferred == LibraryView::Gallery;
            state.meeting =
                crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording);
            state.meeting.document_id = Some("three".into());
            state.meeting.notes = rune::TextEdit::new("Unfinished private note");
            state.meeting.playback_position = 42.0;
            let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
            runtime.frame(0.0);
            runtime.frame(0.0);
            let elapsed = runtime.state.meeting.elapsed;
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("source-article").is_some());
            if preferred == LibraryView::Gallery {
                click(&mut runtime, "back-to-gallery");
                assert!(runtime.state.is_gallery());
                assert!(runtime.find("gallery-scroll").is_some());
                assert!(runtime.find("meeting-widget").is_some());
                click(&mut runtime, "meeting-open");
            } else {
                assert!(runtime.find("sources-pane").is_some());
                click(&mut runtime, "sources-toggle");
            }
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("source-article").is_some());
            assert!(runtime.find("meeting-widget").is_none());
            click(&mut runtime, "settings-toggle");
            click(&mut runtime, "settings-back");
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("source-article").is_some());
            assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
            assert_eq!(runtime.state.meeting.elapsed, elapsed);
            assert_eq!(runtime.state.meeting.playback_position, 42.0);
            assert_eq!(runtime.state.meeting.notes.text, "Unfinished private note");
            assert_eq!(runtime.state.shell.library_view, preferred);
            // Reading another document and reopening the recorder changes only
            // the ordinary selected document, never a recording presentation mode.
            runtime.update(|s, _| s.select("one".into()));
            runtime.frame(0.0);
            runtime.frame(0.4);
            runtime.frame(0.0);
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-widget").is_some());
            click(&mut runtime, "meeting-open");
            assert_eq!(runtime.state.reader.selected.as_deref(), Some("three"));
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("source-article").is_some());
            runtime.update(|s, tx| crate::commands::Command::FocusReader.run(s, tx));
            runtime.frame(0.0);
            assert!(element(&runtime, "source-scroll-three").focused);
        }
    }
}

#[test]
fn saved_recording_keeps_transcript_playback_and_private_draft_in_every_library_layout() {
    use crate::layout::LibraryView;
    for dark in [false, true] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.select("three".into());
        state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
        state.meeting.document_id = Some("three".into());
        state.meeting.show_transcript = true;
        state.meeting.playback_position = 65.0;
        state.meeting.notes = rune::TextEdit::new("Keep this draft");
        let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        for preferred in [LibraryView::List, LibraryView::Gallery, LibraryView::List] {
            runtime.update(|s, tx| s.set_library_view(preferred, tx));
            runtime.frame(0.0);
            if preferred == LibraryView::Gallery {
                runtime.update(|s, tx| s.open_gallery_document("three".into(), tx));
                runtime.frame(0.0);
            }
            if preferred == LibraryView::Gallery {
                click(&mut runtime, "breadcrumb-gallery");
                assert!(runtime.state.is_gallery());
                click(&mut runtime, "gallery-doc-three");
            }
            assert!(runtime.find("source-reader").is_some());
            assert!(runtime.find("meeting-reader").is_none());
            assert!(runtime.find("recording-hero").is_some());
            assert!(runtime.find("source-scroll-three").is_some());
            assert!(runtime.find("source-article").is_some());
            assert!(runtime.find("meeting-widget").is_none());
            assert_eq!(runtime.state.meeting.playback_position, 65.0);
            assert_eq!(runtime.state.meeting.notes.text, "Keep this draft");
            runtime.update(|s, tx| crate::commands::Command::FocusReader.run(s, tx));
            runtime.frame(0.0);
            assert!(element(&runtime, "source-scroll-three").focused);
        }
    }
}

#[test]
fn recording_uses_the_normal_document_order_and_components() {
    for dark in [false, true] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.select("three".into());
        state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
        state.meeting.document_id = Some("three".into());
        state.meeting.title = "An older receipt title".into();
        state.ai.loaded = true;
        state.ai.can_summarize = true;
        state.ai.summary =
            Some("A saved gist of the conversation.\n\n- Keep the important ideas.".into());
        let mut runtime = Runtime::new(state, view, (1120.0, 900.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.0);
        let hero = element(&runtime, "recording-hero").rect;
        let overview = element(&runtime, "overview-card").rect;
        assert!(overview[1] + overview[3] <= hero[1]);
        assert!(!runtime.state.ai.overview_expanded);
        assert!(runtime.find("overview-gist").is_none());
        click(&mut runtime, "overview-toggle");
        assert!(runtime.find("overview-gist").is_some());
        assert!(runtime.find("source-article").is_some());
        assert_eq!(
            element(&runtime, "source-title").text.as_deref(),
            Some("Thoughts from the morning walk")
        );
        click(&mut runtime, "overview-read-summary");
        assert_eq!(runtime.state.ai.view, crate::ai::AiView::Summary);
        assert!(runtime.find("summary-article").is_none());
        assert!(runtime.find("source-article").is_some());
        assert!(runtime.find("source-scroll-three").is_some());
        assert!(runtime.find("document-summary-content").is_some());
        assert!(runtime.find("recording-hero").is_some());
        click_meeting_content(&mut runtime, false);
        assert!(runtime.find("source-reader").is_some());
        assert!(runtime.find("meeting-reader").is_none());
        assert!(runtime.find("overview-card").is_some());
        runtime.update(|s, _| s.meeting.show_transcript = true);
        runtime.frame(0.0);
        assert!(runtime.find("overview-card").is_some());
        runtime.update(|s, _| s.meeting.show_transcript = false);
        runtime.frame(0.0);
        click(&mut runtime, "sources-toggle");
        assert!(runtime.find("overview-gist").is_some());
        assert!(runtime.find("recording-hero").is_some());
    }
}

#[test]
fn recording_content_tabs_keep_one_document_and_the_floating_draft() {
    for dark in [false, true] {
        for size in [(780.0, 560.0), (1120.0, 900.0)] {
            let mut state = document_state(long_meeting(MeetingPhase::Ready));
            state.ai.summary = Some("## Summary\n\nKeep this saved summary.".into());
            state.ai.loaded = true;
            state.ai.can_summarize = true;
            state.meeting.playback_position = 65.0;
            state.meeting_notes.draft = rune::TextEdit::new("My unfinished thought");
            let mut runtime = Runtime::new(state, reader_view, size, Env::new(dark, 1.0));
            runtime.frame(0.0);
            runtime.frame(0.0);
            let article = element(&runtime, "source-article");
            let hero = element(&runtime, "recording-hero");
            let pill = element(&runtime, "document-note-pill");
            let viewport = element(&runtime, "source-scroll-meeting-preview");
            assert!(pill.rect[1] + pill.rect[3] < size.1 - 8.0);
            assert!(pill.rect[1] > viewport.rect[1]);
            assert!(pill.rect[1] + pill.rect[3] <= viewport.rect[1] + viewport.rect[3]);
            for label in [
                "Transcript",
                "Summary",
                "Insights",
                "Summary",
                "Transcript",
                "Insights",
            ] {
                click_meeting_tab(&mut runtime, label);
                assert_eq!(element(&runtime, "source-article").path, article.path);
                assert_eq!(element(&runtime, "recording-hero").path, hero.path);
                assert_eq!(element(&runtime, "document-note-pill").rect, pill.rect);
                assert_eq!(
                    runtime.state.selected_reader_key(),
                    "source-scroll-meeting-preview"
                );
                assert!(runtime.find("summary-article").is_none());
                assert_eq!(
                    runtime.find("summary-markdown").is_some(),
                    label == "Summary"
                );
                assert_eq!(
                    runtime.find("meeting-transcript").is_some(),
                    label == "Transcript"
                );
                assert_eq!(
                    runtime.state.meeting_notes.draft.text,
                    "My unfinished thought"
                );
                assert_eq!(runtime.state.meeting.playback_position, 65.0);
            }
            runtime.update(|s, tx| tx.scroll_to_instant(s.selected_reader_key(), 0.0, f32::MAX));
            runtime.frame(0.0);
            runtime.frame(0.4);
            let last = element(&runtime, "recording-section-row-24").rect;
            assert!(last[1] + last[3] <= element(&runtime, "document-note-pill").rect[1]);
        }
    }
}

#[test]
fn selecting_a_different_recording_never_shows_the_active_sessions_content() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording);
    state.select("three".into());
    let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    assert!(runtime.find("source-reader").is_some());
    assert!(runtime.find("meeting-reader").is_none());
    assert!(runtime.find("recording-session-pending").is_some());
    assert!(runtime.find("source-article").is_some());
    assert!(runtime.find("recording-hero").is_none());
    assert!(runtime.find("meeting-widget").is_some());
    assert_eq!(
        runtime.state.meeting.document_id.as_deref(),
        Some("meeting-preview")
    );
}

#[test]
fn idle_capture_affordance_preserves_library_keyboard_navigation() {
    use rune::{Key, KeyEvent, Mods};
    for dark in [false, true] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("meeting-record").is_some());
        assert!(runtime.find("meeting-widget").is_none());
        let focusable_count = runtime.elements().iter().filter(|e| e.focusable).count();
        for _ in 0..=focusable_count {
            runtime.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            runtime.frame(1.0 / 120.0);
            if runtime
                .elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("doc-one"))
            {
                break;
            }
        }
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("doc-one"))
        );
        let (x, y) = runtime.find("meeting-record").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(0.2);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("doc-one"))
        );
        runtime.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        runtime.frame(1.0 / 120.0);
        assert_eq!(runtime.state.reader.selected.as_deref(), Some("two"));
    }
}

#[test]
fn record_starts_from_gallery_and_reader_without_a_recording_banner() {
    use crate::layout::LibraryView;
    let size = (780.0, 560.0);
    for dark in [false, true] {
        for library_view in [LibraryView::List, LibraryView::Gallery] {
            for phase in [
                MeetingPhase::Idle,
                MeetingPhase::Ready,
                MeetingPhase::Interrupted,
            ] {
                let mut state = State::default();
                crate::library_scene(&mut state);
                state.shell.library_view = library_view;
                state.gallery.reading = false;
                if phase != MeetingPhase::Idle {
                    state.meeting = crate::meeting_view::MeetingView::preview_scene(phase);
                    state.meeting.widget_dismissed = phase == MeetingPhase::Interrupted;
                }
                let mut runtime = Runtime::new(state, view, size, Env::new(dark, 1.0));
                runtime.frame(0.0);
                runtime.frame(0.3);
                runtime.frame(0.0);
                assert!(runtime.find("meeting-widget").is_none());
                assert!(
                    runtime
                        .find(if library_view == LibraryView::Gallery {
                            "gallery-scroll"
                        } else {
                            "source-reader"
                        })
                        .is_some()
                );
                visible_inside(&element(&runtime, "meeting-record"), size);
                click(&mut runtime, "meeting-record");
                assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
                assert_eq!(runtime.state.meeting.elapsed, 0.0);
                assert!(!runtime.state.meeting.widget_dismissed);
                assert!(runtime.find("meeting-stop").is_some());
            }
        }
    }
}

#[test]
fn sidebar_record_cannot_restart_capture_or_interrupt_processing() {
    let size = (780.0, 560.0);
    for phase in [
        MeetingPhase::Preparing,
        MeetingPhase::Recording,
        MeetingPhase::Stopping,
        MeetingPhase::Uploading,
        MeetingPhase::Transcribing,
    ] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.meeting = crate::meeting_view::MeetingView::preview_scene(phase);
        let mut runtime = Runtime::new(state, view, size, Env::new(false, 1.0));
        runtime.frame(0.0);
        runtime.frame(0.3);
        runtime.frame(0.0);
        visible_inside(&element(&runtime, "meeting-record"), size);
        let elapsed = runtime.state.meeting.elapsed;
        click(&mut runtime, "meeting-record");
        assert_eq!(runtime.state.meeting.phase, phase);
        assert_eq!(runtime.state.meeting.elapsed, elapsed);
        assert_eq!(
            runtime.state.meeting.document_id.as_deref(),
            Some("meeting-preview")
        );
    }
}

#[test]
fn completed_recordings_leave_the_global_reader_and_recovery_notices_can_be_acknowledged() {
    for dark in [false, true] {
        let mut state = State::default();
        crate::library_scene(&mut state);
        state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
        let mut runtime = Runtime::new(state, view, (1120.0, 760.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("meeting-widget").is_none());
        assert!(runtime.find("source-reader").is_some());
        let source = runtime.state.reader.sources.clone();
        runtime.update(|s, _| s.meeting.phase = MeetingPhase::Interrupted);
        runtime.frame(0.0);
        runtime.frame(0.4);
        runtime.frame(0.0);
        assert!(runtime.find("meeting-widget-dismiss").is_some());
        assert!(runtime.find("meeting-record").is_some());
        assert!(runtime.find("meeting-stop").is_none());
        click(&mut runtime, "meeting-widget-dismiss");
        assert!(runtime.state.meeting.widget_dismissed);
        runtime.frame(0.4);
        runtime.frame(0.0);
        assert!(runtime.find("meeting-widget").is_none());
        assert!(runtime.find("meeting-record").is_some());
        assert_eq!(runtime.state.meeting.phase, MeetingPhase::Interrupted);
        assert!(runtime.state.meeting.playback_available);
        assert_eq!(runtime.state.reader.sources, source);
        assert!(runtime.find("source-reader").is_some());
    }
}

#[test]
fn failed_live_transcription_does_not_hide_stop_or_claim_audio_capture_failed() {
    for dark in [false, true] {
        let mut state = State {
            meeting: crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording),
            ..Default::default()
        };
        state.meeting.transcription_error = Some("Transcript provider disconnected".into());
        let mut runtime = Runtime::new(state, widget_view, (420.0, 190.0), Env::new(dark, 1.0));
        runtime.frame(0.0);
        let notice = element(&runtime, "meeting-transcript-notice");
        assert!(notice.label.unwrap().contains("Audio is still recording"));
        assert!(runtime.find("meeting-transcript-retry").is_some());
        assert!(runtime.find("meeting-stop").is_some());
        assert!(
            runtime.find("meeting-live-preview").is_none(),
            "a stale AI preview yields space to capture health"
        );
        for key in ["meeting-microphone-health", "meeting-system-health"] {
            assert_eq!(
                element(&runtime, key).role,
                "group",
                "transcription errors are not source errors"
            );
        }
        for key in ["meeting-stop", "meeting-transcript-retry"] {
            let node = element(&runtime, key);
            assert!(node.rect[1] >= 0.0 && node.rect[1] + node.rect[3] <= 190.5);
        }
        assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
    }
}

#[test]
fn conflicting_personal_notes_offer_reload_without_replacing_the_private_draft() {
    let mut state = State {
        meeting: crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready),
        ..Default::default()
    };
    state.meeting.notes_open = true;
    state.meeting.notes = rune::TextEdit::new("My private revision");
    state.meeting.notes_error =
        Some("The saved notes changed. Reload the saved version before saving.".into());
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (780.0, 560.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(runtime.find("meeting-notes-reload").is_some());
    assert_eq!(runtime.state.meeting.notes.text, "My private revision");
    assert!(runtime.state.meeting.notes_dirty());
}

#[test]
fn terminal_capture_failure_offers_new_recording_alongside_retry_of_saved_work() {
    for phase in [MeetingPhase::Failed, MeetingPhase::Interrupted] {
        let mut state = State {
            meeting: crate::meeting_view::MeetingView::preview_scene(phase),
            ..Default::default()
        };
        state.meeting.error = Some("Recording could not start. Saved audio is retained.".into());
        let mut runtime = Runtime::new(state, widget_view, (420.0, 190.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("meeting-new").is_some());
        assert!(runtime.find("meeting-widget-retry").is_some());
        assert_eq!(
            runtime.state.meeting.document_id.as_deref(),
            Some("meeting-preview")
        );
    }
}

#[test]
fn saved_audio_with_unknown_duration_can_play_before_seek_metadata_arrives() {
    let mut state = State::default();
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
    state.meeting.playback_available = true;
    state.meeting.duration = 0.0;
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (780.0, 560.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(
        element(&runtime, "recorder-transport").focusable,
        "Play must initiate an original download even before duration is known"
    );
    assert!(
        !element(&runtime, "meeting-playback-position").focusable,
        "seek requires known duration"
    );
    assert_eq!(
        element(&runtime, "meeting-playback-time").text.as_deref(),
        Some("0:00")
    );
    assert_eq!(
        element(&runtime, "recorder-time-detail").text.as_deref(),
        Some("of --:--")
    );
    runtime.update(|s, _| s.meeting.duration = 90.0);
    runtime.frame(0.0);
    assert!(element(&runtime, "meeting-playback-position").focusable);
    assert_eq!(
        element(&runtime, "meeting-playback-time").text.as_deref(),
        Some("0:00")
    );
    assert_eq!(
        element(&runtime, "recorder-time-detail").text.as_deref(),
        Some("of 1:30")
    );

    let mut state = State::default();
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
    state.meeting.duration = 0.0;
    state.meeting.elapsed = 0.0;
    let mut runtime = Runtime::new(state, widget_view, (420.0, 190.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    assert_eq!(
        element(&runtime, "meeting-widget-time").text.as_deref(),
        Some("--:--")
    );
    runtime.update(|s, _| s.meeting.phase = MeetingPhase::Recording);
    runtime.frame(0.0);
    assert_eq!(
        element(&runtime, "meeting-widget-time").text.as_deref(),
        Some("0:00")
    );
}

#[test]
fn active_card_credits_use_only_its_section_and_the_archive_stays_on_demand() {
    fn moving_view(state: &State, cx: &mut Cx<State>) -> rune::El {
        super::reader::build(
            state,
            ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
            &mut Vec::new(),
            cx.is_reduced_motion(),
        )
    }
    let mut state = State::default();
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording);
    state.meeting.elapsed = 120.0;
    state.meeting.live_note = Some(MeetingNote {
        title: "Discussion".into(),
        sections: vec![
            MeetingSection {
                id: "earlier".into(),
                heading: "Earlier topic".into(),
                start_seconds: Some(0.0),
                ..Default::default()
            },
            MeetingSection {
                id: "current".into(),
                heading: "Current topic".into(),
                start_seconds: Some(60.0),
                ..Default::default()
            },
        ],
    });
    state.meeting.transcript = vec![
        TranscriptTurn {
            id: "older".into(),
            speaker: "You".into(),
            start_seconds: 10.0,
            text: "An earlier passage belongs to the archive".into(),
        },
        TranscriptTurn {
            id: "live".into(),
            speaker: "Them".into(),
            start_seconds: 70.0,
            text: "A current passage supplies the live activity".into(),
        },
    ];
    let mut runtime = Runtime::new(
        document_state(state),
        moving_view,
        (780.0, 760.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.frame(0.0);
    assert!(runtime.find("meeting-speech-current").is_some());
    assert!(runtime.find("meeting-speech-turn-current-live").is_some());
    assert!(runtime.find("meeting-speech-turn-current-older").is_none());
    assert!(runtime.find("meeting-turn-older").is_none());
    click_meeting_content(&mut runtime, true);
    assert!(runtime.find("meeting-speech-current").is_none());
    assert!(runtime.find("meeting-turn-older").is_some());
    assert!(runtime.find("meeting-turn-live").is_some());
    assert_eq!(runtime.state.meeting.phase, MeetingPhase::Recording);
}

#[test]
fn semantic_recording_result_opens_transcript_at_the_matching_timestamp() {
    let mut state = State::default();
    state.demo = true;
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
    state.meeting.duration = 0.0;
    state.meeting.elapsed = 0.0;
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (780.0, 760.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    runtime.update(|s, tx| {
        let id = s.reader.selected.as_ref().unwrap();
        let document = s.library.document(id).unwrap().clone();
        s.begin_search_passage(
            &document,
            Some(crate::semantic_search::PassageAnchor {
                range: 0..30,
                timestamp: Some(19),
                heading: None,
            }),
            None,
            tx,
        );
    });
    runtime.frame(0.0);
    runtime.frame(0.1);
    assert!(runtime.find("meeting-transcript").is_some());
    assert!(runtime.find(crate::semantic_search::PASSAGE_TARGET).is_some());
    assert_eq!(runtime.state.meeting.playback_position, 19.0);
}

#[test]
fn recording_search_uses_cached_timecodes_when_archive_turns_are_untimed() {
    let mut state = State::default();
    state.demo = true;
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
    for turn in &mut state.meeting.transcript {
        turn.start_seconds = 0.0;
        turn.text = "This unlabeled archive turn must stay separate from the matched timecode.".into();
    }
    let mut state = document_state(state);
    let doc = state.library.document(state.reader.selected.as_ref().unwrap()).unwrap().clone();
    let raw = "[0:00] Introductory remarks.\n\n[0:19] The right passage.\n\n[0:40] Unrelated later material.";
    let start = raw.find("[0:19]").unwrap();
    state.insert_source(doc.id.clone(), doc.source_key.clone(), raw.into());
    let mut runtime = Runtime::new(state, reader_view, (780.0, 760.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::poll);
    runtime.frame(0.0);
    runtime.update(|s, tx| s.begin_search_passage(&doc, Some(crate::semantic_search::PassageAnchor {
        range: start..start + 25, timestamp: Some(19), heading: None,
    }), None, tx));
    runtime.frame(0.0);
    runtime.frame(0.1);
    assert!(runtime.find("meeting-transcript-text").is_some());
    assert!(runtime.find(crate::semantic_search::PASSAGE_TARGET).is_some());
    assert_eq!(runtime.state.meeting.playback_position, 19.0);
}

#[test]
fn saved_card_evidence_discloses_the_excerpt_and_seeks_its_original_timestamp() {
    let mut state = State::default();
    state.demo = true;
    state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Ready);
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (780.0, 760.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.frame(0.0);
    click(&mut runtime, "meeting-evidence-toggle-final-capture-stop");
    assert_eq!(
        runtime.state.meeting.expanded_evidence.as_deref(),
        Some("final-capture-stop")
    );
    assert!(runtime.elements().iter().any(|e| e.text.as_deref()
        == Some("I should be able to stop recording without returning to the document.")));
    assert!(!runtime.state.meeting.playing);
    assert!(!runtime.state.meeting.playback_loading);
    click_labeled_button(&mut runtime, "Listen from 0:12");
    assert_eq!(runtime.state.meeting.playback_position, 12.0);
    assert!(
        runtime.state.meeting.playback_loading,
        "Listen starts playback preparation rather than only moving an inaudible playhead"
    );
    assert!(
        runtime.find("meeting-transcript").is_none(),
        "evidence disclosure does not open the transcript archive"
    );
}

#[test]
fn live_cards_follow_growth_yield_to_scroll_back_and_resume_from_both_live_controls() {
    fn settle(runtime: &mut Runtime<State>) {
        for _ in 0..90 {
            runtime.frame(1.0 / 120.0);
        }
    }
    for dark in [false, true] {
        let mut state = long_meeting(MeetingPhase::Recording);
        state.demo = true;
        let mut runtime = Runtime::new(
            document_state(state),
            reader_view,
            (780.0, 760.0),
            Env::new(dark, 1.0),
        );
        runtime.frame(0.0);
        settle(&mut runtime);
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(false),
            "a meeting opens at its title like a normal document"
        );
        click(&mut runtime, "meeting-jump-live");
        settle(&mut runtime);
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(true),
            "Jump to live explicitly opts into following the newest section"
        );
        runtime.update(|s, _| {
            s.meeting
                .live_note
                .as_mut()
                .unwrap()
                .sections
                .last_mut()
                .unwrap()
                .points[0]
                .text
                .push_str(&" More evidence arrives in the active section.".repeat(90))
        });
        settle(&mut runtime);
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(true),
            "live card growth stays followed while the reader is at the end"
        );
        let viewport = element(&runtime, "source-scroll-meeting-preview").rect;
        runtime.wheel_event(rune::WheelEvent::new(0.0, 180.0).precise(true).at(
            viewport[0] + viewport[2] - 8.0,
            viewport[1] + viewport[3] * 0.5,
        ));
        settle(&mut runtime);
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(false),
            "a native wheel gesture can leave the live end"
        );
        let before = element(&runtime, "meeting-section-live-0").rect;
        runtime.update(|s, _| {
            s.meeting
                .live_note
                .as_mut()
                .unwrap()
                .sections
                .last_mut()
                .unwrap()
                .points[0]
                .text
                .push_str(&" Later words should not pull this review back to live.".repeat(90))
        });
        settle(&mut runtime);
        let after = element(&runtime, "meeting-section-live-0").rect;
        assert!(
            (before[1] - after[1]).abs() < 1.0,
            "live growth must not move a reader reviewing earlier cards: {before:?} -> {after:?}"
        );
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(false)
        );
        runtime.update(|s, _| s.meeting_note_select("0".into()));
        assert_eq!(runtime.state.meeting_note_target().as_deref(), Some("0"));
        click(&mut runtime, "meeting-jump-live");
        settle(&mut runtime);
        assert!(runtime.state.meeting_notes.target.is_none());
        assert!(runtime.state.meeting_notes.following);
        assert_eq!(runtime.state.meeting_note_target().as_deref(), Some("24"));
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(true),
            "Jump to live returns the stack to its end"
        );
        runtime.update(|s, tx| {
            s.meeting_note_select("0".into());
            tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 0.0);
        });
        settle(&mut runtime);
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(false)
        );
        click_meeting_content(&mut runtime, true);
        assert!(runtime.state.meeting.show_transcript);
        click(&mut runtime, "meeting-note-follow");
        settle(&mut runtime);
        assert!(
            !runtime.state.meeting.show_transcript,
            "the composer's Back to live returns from transcript review to section cards"
        );
        assert!(runtime.state.meeting_notes.target.is_none());
        assert!(runtime.state.meeting_notes.following);
        assert_eq!(runtime.state.meeting_note_target().as_deref(), Some("24"));
        assert_eq!(
            runtime.scroll_at_bottom("source-scroll-meeting-preview"),
            Some(true),
            "composer Back to live also scrolls to the latest card"
        );
    }
}

#[test]
fn meeting_document_uses_saved_reading_width_and_reflows_settled_sections_for_aa_changes() {
    let mut state = long_meeting(MeetingPhase::Ready);
    state.meeting_notes_preview();
    state.meeting.expanded_sections.insert("final-0".into());
    let mut runtime = Runtime::new(
        document_state(state),
        reader_view,
        (1040.0, 760.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.frame(0.0);
    let title = element(&runtime, "source-title");
    let hero = element(&runtime, "recording-hero");
    let point = element(&runtime, "meeting-point-final-0-point");
    assert!((title.rect[0] - hero.rect[0]).abs() < 0.5);
    assert!(
        (hero.rect[2] - crate::reader_settings::ReadingWidth::Standard.points()).abs() < 0.5
    );
    assert!(hero.rect[1] > title.rect[1] + title.rect[3]);
    runtime.update(|s, _| {
        s.appearance.reader.width = crate::reader_settings::ReadingWidth::Narrow;
        s.appearance.reader.text_size = crate::reader_settings::TextSize::ExtraLarge;
        s.appearance.reader.line_spacing = crate::reader_settings::LineSpacing::Roomy;
    });
    for _ in 0..90 {
        runtime.frame(1.0 / 120.0);
    }
    assert!(
        (element(&runtime, "recording-hero").rect[2] - 520.0).abs() < 0.5,
        "reading width did not reflow: {:?}",
        element(&runtime, "recording-hero").rect
    );
    assert!(
        element(&runtime, "meeting-point-final-0-point").rect[3] > point.rect[3] + 20.0,
        "settled, memoized sections must honor the same reading controls as source documents"
    );
}

#[test]
fn recorder_motion_paints_without_rebuilding_or_reflowing_the_meeting_document() {
    use std::cell::Cell;
    thread_local! { static BUILDS: Cell<usize> = const { Cell::new(0) }; }
    fn animated_view(state: &State, cx: &mut Cx<State>) -> rune::El {
        BUILDS.with(|count| count.set(count.get() + 1));
        super::reader::build(
            state,
            ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
            &mut Vec::new(),
            cx.is_reduced_motion(),
        )
    }
    BUILDS.with(|count| count.set(0));
    let mut state = long_meeting(MeetingPhase::Recording);
    state.demo = true;
    let mut runtime = Runtime::new(
        document_state(state),
        animated_view,
        (780.0, 760.0),
        Env::new(false, 1.0),
    );
    for _ in 0..5 {
        runtime.frame(0.0);
    }
    let card = element(&runtime, "recording-hero").rect;
    let heading = element(&runtime, "source-title").rect;
    let builds = BUILDS.with(Cell::get);
    let before: Vec<_> = runtime
        .state
        .meeting
        .recorder_motion
        .dots
        .iter()
        .map(rune::Live::get)
        .collect();
    for frame in 0..60 {
        runtime.update_if(|s, tx| crate::application::poll(s, frame as f64 / 60.0, tx));
        runtime.frame(1.0 / 60.0);
    }
    assert_ne!(
        before,
        runtime
            .state
            .meeting
            .recorder_motion
            .dots
            .iter()
            .map(rune::Live::get)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        BUILDS.with(Cell::get),
        builds,
        "audio activity must not rebuild the document on each frame"
    );
    assert_eq!(element(&runtime, "recording-hero").rect, card);
    assert_eq!(element(&runtime, "source-title").rect, heading);
    runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, f32::MAX));
    for _ in 0..5 {
        runtime.frame(0.0);
    }
    assert!(
        !runtime
            .state
            .meeting
            .recorder_motion
            .advance(1.5, 0.5, true),
        "scrolling the recorder out of view must suspend its animation clock"
    );
    runtime.update(|_, tx| tx.scroll_to_instant("source-scroll-meeting-preview", 0.0, 0.0));
    for _ in 0..5 {
        runtime.frame(0.0);
    }
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    assert!(runtime.state.meeting.recorder_motion.reduced.get());
    assert!(
        !runtime
            .state
            .meeting
            .recorder_motion
            .advance(2.0, 0.5, true)
    );
    runtime.update(|s, _| s.meeting.phase = MeetingPhase::Ready);
    for _ in 0..90 {
        runtime.frame(1.0 / 120.0);
    }
    assert_eq!(
        element(&runtime, "recording-hero").rect[3],
        card[3],
        "capture and playback share the same card footprint"
    );
}

#[test]
fn recorder_timer_rolls_both_directions_without_moving_the_card_and_respects_reduce_motion() {
    fn motion_reader(state: &State, cx: &mut Cx<State>) -> rune::El {
        super::reader::build(
            state,
            ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
            &mut Vec::new(),
            cx.is_reduced_motion(),
        )
    }
    for phase in [MeetingPhase::Recording, MeetingPhase::Ready] {
        let mut state = State::default();
        state.meeting = crate::meeting_view::MeetingView::preview_scene(phase);
        state.meeting.document_id = Some(format!("rolling-timer-{}", phase.label()));
        state.meeting.elapsed = 59.0;
        state.meeting.playback_position = 59.0;
        let mut runtime = Runtime::new(
            document_state(state),
            motion_reader,
            (780.0, 760.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(0.6);
        let card = element(&runtime, "recording-hero").rect;
        let column = element(&runtime, "recorder-time-column").rect;
        let timer_key = if phase.capturing() {
            "meeting-elapsed"
        } else {
            "meeting-playback-time"
        };
        for (seconds, direction) in [(60.0, 1.0_f32), (58.0, -1.0)] {
            runtime.update(|s, _| {
                s.meeting.elapsed = seconds;
                s.meeting.playback_position = seconds;
            });
            runtime.frame(0.06);
            assert!(
                runtime.elements().iter().any(|e| !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("recorder-clock-"))
                    && (e.rect[1] - e.target[1]) * direction > 0.25),
                "new digits must roll in the direction of the clock change"
            );
            for _ in 0..90 {
                runtime.frame(1.0 / 120.0);
            }
            assert_eq!(
                element(&runtime, timer_key).text.as_deref(),
                Some(crate::meeting_view::clock(seconds).as_str())
            );
            assert_eq!(element(&runtime, "recording-hero").rect, card);
            assert_eq!(element(&runtime, "recorder-time-column").rect, column);
        }
        runtime.set_system_reduced_motion(true);
        runtime.update(|s, _| {
            s.meeting.elapsed = 60.0;
            s.meeting.playback_position = 60.0;
        });
        runtime.frame(0.0);
        assert_eq!(element(&runtime, timer_key).text.as_deref(), Some("1:00"));
        assert!(
            runtime
                .elements()
                .iter()
                .filter(|e| !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("recorder-clock-")))
                .all(|e| (e.rect[1] - e.target[1]).abs() < 0.1)
        );
    }
}

#[test]
fn recorder_playback_keeps_timer_scope_and_transport_positions_and_supports_seek_cancel() {
    for dark in [false, true] {
        let mut state = State::default();
        state.demo = true;
        state.meeting = crate::meeting_view::MeetingView::preview_scene(MeetingPhase::Recording);
        let mut runtime = Runtime::new(
            document_state(state),
            reader_view,
            (780.0, 760.0),
            Env::new(dark, 1.0),
        );
        for _ in 0..5 {
            runtime.frame(0.0);
        }
        let keys = [
            "recording-hero",
            "recorder-time-column",
            "recording-card-scope",
            "recorder-transport",
        ];
        let rects: Vec<_> = keys.iter().map(|key| element(&runtime, key).rect).collect();
        assert_eq!(
            element(&runtime, "recorder-dither").rect,
            element(&runtime, "recording-hero").rect,
            "the print texture spans the bordered recorder without affecting its layout"
        );
        runtime.update(|_, tx| tx.focus("recorder-transport", true));
        runtime.frame(0.0);
        assert!(element(&runtime, "recorder-transport").focused);
        runtime.update(|s, _| {
            s.meeting.phase = MeetingPhase::Ready;
            s.meeting.playback_available = true;
            s.meeting.playback_position = 100.0;
            s.meeting.playing = true;
            s.meeting.playback_level = 0.4;
        });
        for _ in 0..90 {
            runtime.frame(1.0 / 120.0);
        }
        for (key, rect) in keys.iter().zip(rects) {
            assert_eq!(
                element(&runtime, key).rect,
                rect,
                "{key} must occupy the same place in capture and playback"
            );
        }
        assert!(element(&runtime, "recorder-transport").focused);
        assert!(runtime.find("recorder-symbol-pause").is_some());
        let slider = element(&runtime, "meeting-playback-position").rect;
        let activity = element(&runtime, "recording-card-scope").rect;
        assert!(slider[1] >= activity[1] + activity[3] + 8.0);
        visible_inside(
            &element(&runtime, "meeting-playback-position"),
            (780.0, 760.0),
        );
        runtime.pointer_down(
            activity[0] + activity[2] * 0.2,
            activity[1] + activity[3] / 2.0,
        );
        runtime.pointer_move(
            activity[0] + activity[2] * 0.8,
            activity[1] + activity[3] / 2.0,
        );
        runtime.pointer_up(
            activity[0] + activity[2] * 0.8,
            activity[1] + activity[3] / 2.0,
        );
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.meeting.playback_position, 100.0,
            "audio activity must not seek"
        );
        let y = slider[1] + slider[3] / 2.0;
        runtime.pointer_down(slider[0] + slider[2] * 0.25, y);
        runtime.pointer_move(slider[0] + slider[2] * 0.7, y);
        runtime.frame(0.0);
        assert!(
            (runtime.state.meeting.playback_position - runtime.state.meeting.duration * 0.7).abs()
                < 1.0
        );
        runtime.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        });
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.meeting.playback_position, 100.0,
            "Escape restores the pre-drag position"
        );
        assert!(runtime.state.meeting.playing);
        runtime.pointer_up(slider[0] + slider[2] * 0.7, y);
        runtime.update(|_, tx| tx.focus("meeting-playback-position", true));
        runtime.frame(0.0);
        runtime.key(rune::KeyEvent {
            key: rune::Key::Right,
            mods: rune::Mods::default(),
        });
        runtime.frame(0.0);
        assert_eq!(runtime.state.meeting.playback_position, 105.0);
        runtime.update(|s, _| s.meeting.playing = false);
        for _ in 0..90 {
            runtime.frame(1.0 / 120.0);
        }
        assert!(runtime.find("recorder-symbol-play").is_some());
    }
}

#[test]
fn insight_disclosure_keeps_siblings_clear_and_settles_without_a_delayed_tail() {
    const STEP: f64 = 1.0 / 120.0;
    fn snapshot(rt: &Runtime<State>) -> Vec<[f32; 4]> {
        let elements = rt.elements();
        (0..4)
            .map(|i| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(&format!("recording-section-row-{i}")))
                    .unwrap()
                    .rect
            })
            .collect()
    }
    fn clear(rt: &Runtime<State>) {
        let elements = rt.elements();
        let rows: Vec<_> = (0..4)
            .map(|i| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(&format!("recording-section-row-{i}")))
                    .unwrap()
                    .rect
            })
            .collect();
        for pair in rows.windows(2) {
            assert!(
                pair[1][1] >= pair[0][1] + pair[0][3] + 9.0,
                "insight rows must follow the presented disclosure edge: {pair:?}"
            );
        }
        let first = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("recording-section-row-0"))
            .unwrap();
        for child in elements
            .iter()
            .filter(|e| e.path.starts_with(&(first.path.clone() + "/")) && e.visible[3] > 0.0)
        {
            assert!(
                child.visible[1] + child.visible[3] <= rows[1][1] - 9.0 + 1.0,
                "expanded content must stay inside its row instead of painting under the next insight: {} {:?}, next={:?}",
                child.path,
                child.visible,
                rows[1]
            );
        }
    }
    for dark in [false, true] {
        for reverse in [false, true] {
            let mut state = long_meeting(MeetingPhase::Ready);
            state.meeting.live_note = None;
            let note = state.meeting.final_note.as_mut().unwrap();
            note.title.clear();
            note.sections.truncate(4);
            for i in 0..4 {
                state
                    .meeting
                    .collapsed_sections
                    .insert(format!("final-{i}"));
            }
            let mut rt = Runtime::new(
                document_state(state),
                reader_view,
                (1120.0, 1200.0),
                Env::new(dark, 1.0),
            );
            rt.frame(0.0);
            rt.frame(0.0);
            let initial = snapshot(&rt);
            let path = element(&rt, "recording-section-row-0").path;
            let press = |rt: &mut Runtime<State>| {
                let (x, y) = rt.find("meeting-section-title-final-0").unwrap();
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.0);
            };
            press(&mut rt);
            let mut moved = false;
            for _ in 0..8 {
                rt.frame(STEP);
                moved |= (snapshot(&rt)[1][1] - initial[1][1]).abs() > 1.0;
                clear(&rt);
            }
            assert!(moved, "pointer disclosure should interpolate");
            if reverse {
                press(&mut rt);
            }
            for _ in 0..36 {
                rt.frame(STEP);
                clear(&rt);
            }
            let deadline = snapshot(&rt);
            for _ in 0..48 {
                rt.frame(STEP);
                clear(&rt);
            }
            let final_ = snapshot(&rt);
            for (a, b) in deadline.iter().zip(&final_) {
                for k in [1, 3] {
                    assert!(
                        (a[k] - b[k]).abs() < 0.5,
                        "siblings must settle with the disclosure, without a second slow layout animation: {deadline:?} -> {final_:?}"
                    );
                }
            }
            assert_eq!(element(&rt, "recording-section-row-0").path, path);
            if reverse {
                assert!((final_[0][3] - initial[0][3]).abs() < 0.5);
            } else {
                press(&mut rt);
                for _ in 0..36 {
                    rt.frame(STEP);
                    clear(&rt);
                }
                let shut = snapshot(&rt);
                for _ in 0..48 {
                    rt.frame(STEP);
                    clear(&rt);
                }
                for (a, b) in shut.iter().zip(snapshot(&rt)) {
                    assert!(
                        (a[1] - b[1]).abs() <= 0.5 && (a[3] - b[3]).abs() <= 0.5,
                        "collapse must not leave siblings drifting: {a:?} -> {b:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn insight_disclosure_is_immediate_for_keyboard_and_reduced_motion() {
    for reduced in [false, true] {
        let mut state = long_meeting(MeetingPhase::Ready);
        state
            .meeting
            .final_note
            .as_mut()
            .unwrap()
            .sections
            .truncate(4);
        for i in 0..4 {
            state
                .meeting
                .collapsed_sections
                .insert(format!("final-{i}"));
        }
        let mut rt = Runtime::new(
            document_state(state),
            reader_view,
            (1120.0, 1200.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.0);
        let closed = element(&rt, "recording-section-row-0").rect;
        if reduced {
            let (x, y) = rt.find("meeting-section-title-final-0").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        } else {
            rt.update(|_, tx| tx.focus("meeting-section-title-final-0", true));
            rt.frame(0.0);
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::default(),
            });
        }
        rt.frame(0.0);
        assert!(rt.state.meeting.section_expanded(0));
        let opened = element(&rt, "recording-section-row-0").rect;
        let sibling = element(&rt, "recording-section-row-1").rect;
        assert!(opened[3] > closed[3] + 100.0);
        for _ in 0..36 {
            rt.frame(1.0 / 120.0);
        }
        assert_eq!(element(&rt, "recording-section-row-0").rect, opened);
        assert_eq!(element(&rt, "recording-section-row-1").rect, sibling);
    }
}
