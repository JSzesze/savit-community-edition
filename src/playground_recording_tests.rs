//! Deterministic interaction checks for the isolated recording concept.
use super::*;
use rune::{App, AppSpec, ElementInfo, Env, Runtime};

const STEP: f64 = 1.0 / 60.0;

fn live_sample() -> crate::State {
    let mut app = crate::State::default();
    crate::scenes::library_scene(&mut app);
    app.library.documents[0].title = "Live library sentinel".into();
    app.connection.session.as_mut().unwrap().access_token = "playground-only-sentinel".into();
    app.reader.scroll.set([0.0, 144.0]);
    app.capture.url = rune::TextEdit::new("https://example.test/private-draft");
    app.appearance.settings.variant = crate::theme::ThemeVariant::Slate;
    app
}

fn live_snapshot(app: &crate::State) -> serde_json::Value {
    serde_json::json!({
        "documents": app.library.documents,
        "session": app.connection.session,
        "selected": app.reader.selected,
        "source": app.reader.source,
        "sources": app.reader.sources,
        "reader": app.reader.scroll.get(),
        "list": app.library.scroll.get(),
        "theme": app.appearance.settings,
        "draft": app.capture.url.text,
        "epoch": app.epoch.load(std::sync::atomic::Ordering::SeqCst),
    })
}

fn runtime(variant: &str, dark: bool) -> Runtime<crate::State> {
    let spec = AppSpec::new(
        "Recording card acceptance",
        (1440.0, 960.0),
        live_sample,
        crate::ui::view,
    );
    let mut rt = App::new(spec)
        .playground(crate::playground::build())
        .headless_runtime((1440.0, 960.0), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt.open_playground(INVENTORY[0].0, Some(variant));
    rt
}

fn advance(rt: &mut Runtime<crate::State>, seconds: f64) {
    for _ in 0..(seconds / STEP).ceil() as usize {
        rt.frame(STEP);
    }
}

fn fixture(rt: &Runtime<crate::State>) -> &Fixture {
    rt.playground_state::<Fixture>()
        .expect("the registered story owns its independent Fixture")
}

fn element(rt: &Runtime<crate::State>, key: &str) -> ElementInfo {
    rt.playground_element(key)
        .unwrap_or_else(|| panic!("missing staged {key}"))
}

fn click(rt: &mut Runtime<crate::State>, key: &str) {
    let path = element(rt, key).path;
    rt.update(move |_, tx| tx.scroll_into_view(path));
    rt.frame(0.0);
    // Let the scroll target and any layout transition settle before hit testing.
    advance(rt, 0.4);
    let node = element(rt, key);
    let [x, y, w, h] = node.rect;
    rt.pointer_move(x + w * 0.5, y + h * 0.5);
    rt.pointer_down(x + w * 0.5, y + h * 0.5);
    rt.pointer_up(x + w * 0.5, y + h * 0.5);
    rt.frame(0.0);
    rt.frame(STEP);
}

fn expand_completed(rt: &mut Runtime<crate::State>, index: usize) {
    if !fixture(rt).section_expanded(index) {
        click(rt, &format!("section-title-{index}"));
    }
    assert!(fixture(rt).section_expanded(index));
}

fn assert_completed_visibility(rt: &Runtime<crate::State>, index: usize, expanded: bool) {
    assert_eq!(
        element(rt, &format!("section-title-{index}")).expanded,
        Some(expanded)
    );
    assert!(
        rt.playground_element(&format!("section-time-{index}"))
            .is_some()
    );
    for prefix in ["settled-note", "section-source"] {
        assert_eq!(
            rt.playground_element(&format!("{prefix}-{index}"))
                .is_some(),
            expanded
        );
    }
}

fn semantic_state(s: &Fixture) -> serde_json::Value {
    serde_json::json!({
        "index": s.index,
        "ready": s.phase == Phase::Ready,
        "words": s.words,
        "line": s.line,
        "clock": s.clock_ms,
        "recording": s.recording,
        "replaying": s.replaying,
        "evidence": s.evidence,
        "playback": s.playback,
    })
}

fn evidence_lines(rt: &Runtime<crate::State>) -> Vec<usize> {
    let mut lines: Vec<_> = rt
        .elements()
        .iter()
        .filter(|node| !node.exiting)
        .filter_map(|node| {
            node.key
                .as_deref()?
                .strip_prefix("evidence-line-")?
                .parse()
                .ok()
        })
        .collect();
    lines.sort_unstable();
    lines
}

fn assert_single_activity(rt: &Runtime<crate::State>, active: Option<usize>) {
    for index in 0..SECTIONS.len() {
        assert_eq!(
            rt.playground_element(&format!("section-activity-{index}"))
                .is_some(),
            active == Some(index)
        );
        assert_eq!(
            rt.playground_element(&format!("transient-speech-{index}"))
                .is_some(),
            active == Some(index)
        );
    }
    assert!(fixture(rt).snippet().split_whitespace().count() <= 17);
    assert!(
        evidence_lines(rt).is_empty(),
        "source remains an explicit disclosure"
    );
    for key in [
        "meeting-transcript",
        "meeting-transcript-pane",
        "transcript-pane",
    ] {
        assert!(rt.playground_element(key).is_none());
    }
}

fn boundary(index: usize) -> f64 {
    TRANSCRIPT[SECTIONS[index].first_line].start_ms as f64 / MS_PER_SECOND
}

#[test]
fn hex_fixture_preserves_all_turns_topics_and_specific_note_evidence() {
    assert_eq!(TRANSCRIPT.len(), 79);
    assert_eq!(SECTIONS.len(), 4);
    assert_eq!(
        SECTIONS.iter().map(|s| s.first_line).collect::<Vec<_>>(),
        [0, 19, 39, 59]
    );
    assert_eq!(SECTIONS.iter().map(|s| s.notes.len()).sum::<usize>(), 12);
    assert!(
        TRANSCRIPT
            .windows(2)
            .all(|lines| lines[0].start_ms <= lines[1].start_ms)
    );
    for line in TRANSCRIPT.iter() {
        assert!(line.start_ms < line.end_ms);
        assert!(!line.text.trim().is_empty());
        assert!(["microphone", "system"].contains(&line.source.as_str()));
    }
    for (index, section) in SECTIONS.iter().enumerate() {
        assert!(!section.title.is_empty());
        assert_eq!(
            section.start,
            clock(TRANSCRIPT[section.first_line].start_ms)
        );
        let last = SECTIONS
            .get(index + 1)
            .map(|s| s.first_line)
            .unwrap_or(TRANSCRIPT.len());
        let end = SECTIONS
            .get(index + 1)
            .map(|s| TRANSCRIPT[s.first_line].start_ms)
            .unwrap_or_else(end_ms);
        assert_eq!(section.end, clock(end));
        for note in &section.notes {
            assert!(!note.text.trim().is_empty());
            assert!(!note.kind.trim().is_empty());
            assert!(!note.lines.is_empty());
            assert!(note.lines.windows(2).all(|lines| lines[0] < lines[1]));
            assert!(
                note.lines
                    .iter()
                    .all(|&line| (section.first_line..last).contains(&line))
            );
            assert!(
                note.owner
                    .as_deref()
                    .is_none_or(|owner| ["You", "Them"].contains(&owner))
            );
        }
    }
    assert_eq!(SECTIONS[0].notes[0].lines, [4, 5, 10]);
    assert_eq!(SECTIONS[1].notes[0].lines, [25, 26, 29, 30, 31]);
    assert_eq!(SECTIONS[3].notes[2].lines, [71, 74, 75, 76]);
}

#[test]
fn all_boundaries_settle_in_place_and_keep_one_forming_section_without_a_transcript_archive() {
    let mut rt = runtime("Listening", true);
    let live = live_snapshot(&rt.state);
    rt.playground_trigger('p');
    let mut elapsed = 0.0;
    let mut paths = vec![element(&rt, "recording-section-0").path];
    assert_single_activity(&rt, Some(0));
    for next in 1..SECTIONS.len() {
        let before = boundary(next) - 2.0 * STEP;
        while elapsed + STEP < before {
            rt.frame(STEP);
            elapsed += STEP;
            assert!(fixture(&rt).snippet().split_whitespace().count() <= 17);
        }
        assert_eq!(fixture(&rt).index, next - 1);
        assert!(fixture(&rt).phase == Phase::Listening);
        assert_single_activity(&rt, Some(next - 1));
        while elapsed < boundary(next) + STEP {
            rt.frame(STEP);
            elapsed += STEP;
        }
        assert_eq!(fixture(&rt).index, next);
        assert!(fixture(&rt).phase == Phase::Listening);
        assert_single_activity(&rt, Some(next));
        for (previous, path) in paths.iter().enumerate() {
            assert_eq!(
                &element(&rt, &format!("recording-section-{previous}")).path,
                path
            );
            let expanded = previous + 2 >= next;
            assert_completed_visibility(&rt, previous, expanded);
            for (n, note) in SECTIONS[previous].notes.iter().enumerate() {
                assert_eq!(
                    rt.playground_element(&format!("insight-{previous}-{n}"))
                        .and_then(|node| node.text),
                    expanded.then(|| note.text.clone())
                );
            }
        }
        paths.push(element(&rt, &format!("recording-section-{next}")).path);
    }
    advance(&mut rt, duration() - elapsed + 0.1);
    assert_eq!(fixture(&rt).index, 3);
    assert!(fixture(&rt).phase == Phase::Ready);
    assert!(!fixture(&rt).recording && !fixture(&rt).replaying);
    assert_eq!(fixture(&rt).clock_ms, end_ms());
    assert_single_activity(&rt, None);
    for (index, path) in paths.iter().enumerate() {
        expand_completed(&mut rt, index);
        assert_eq!(
            &element(&rt, &format!("recording-section-{index}")).path,
            path
        );
        for (n, note) in SECTIONS[index].notes.iter().enumerate() {
            assert_eq!(
                element(&rt, &format!("insight-{index}-{n}"))
                    .text
                    .as_deref(),
                Some(note.text.as_str())
            );
        }
    }
    assert_eq!(live_snapshot(&rt.state), live);
}

#[test]
fn source_quote_and_section_listening_are_explicit_disclosures() {
    let mut rt = runtime("Finished", false);
    expand_completed(&mut rt, 0);
    let live = live_snapshot(&rt.state);
    assert!(evidence_lines(&rt).is_empty());
    assert!(rt.playground_element("section-evidence-0").is_none());
    click(&mut rt, "section-source-0");
    assert_eq!(fixture(&rt).evidence, Some((0, 0)));
    assert_eq!(evidence_lines(&rt), SECTIONS[0].notes[0].lines);
    click(&mut rt, "section-listen-0");
    assert_eq!(fixture(&rt).playback, Some(0));
    click(&mut rt, "section-source-0");
    assert_eq!(fixture(&rt).evidence, None);
    assert!(rt.playground_element("section-evidence-0").is_none());
    assert!(evidence_lines(&rt).is_empty());
    assert_eq!(live_snapshot(&rt.state), live);
}

#[test]
fn each_note_discloses_exact_noncontiguous_support_instead_of_a_topic_range() {
    let mut rt = runtime("Finished", false);
    let live = live_snapshot(&rt.state);
    assert!(evidence_lines(&rt).is_empty());
    for (section, note) in [(0, 0), (0, 1), (1, 0), (3, 2)] {
        expand_completed(&mut rt, section);
        click(&mut rt, &format!("note-{section}-{note}"));
        assert_eq!(fixture(&rt).evidence, Some((section, note)));
        assert_eq!(evidence_lines(&rt), SECTIONS[section].notes[note].lines);
        for &line in &SECTIONS[section].notes[note].lines {
            let parent = element(&rt, &format!("evidence-line-{line}")).path;
            assert!(rt.elements().iter().any(|node| !node.exiting
                && node.path.starts_with(&format!("{parent}/"))
                && node.text.as_deref() == Some(TRANSCRIPT[line].text.as_str())));
        }
        for other in 0..SECTIONS.len() {
            assert_eq!(
                rt.playground_element(&format!("section-evidence-{other}"))
                    .is_some(),
                other == section
            );
        }
    }
    click(&mut rt, "note-3-2");
    assert_eq!(fixture(&rt).evidence, None);
    assert!(evidence_lines(&rt).is_empty());
    assert_eq!(live_snapshot(&rt.state), live);
}

#[test]
fn stop_and_hold_cancel_queued_future_sections() {
    let mut stopped = runtime("Listening", true);
    stopped.playground_trigger('p');
    advance(&mut stopped, boundary(1) * 0.25);
    click(&mut stopped, "recording-card-stop");
    assert!(
        SECTIONS[0]
            .notes
            .iter()
            .all(|note| !note_ready(note, fixture(&stopped).clock_ms))
    );
    for note in 0..SECTIONS[0].notes.len() {
        assert!(
            stopped
                .playground_element(&format!("insight-0-{note}"))
                .is_none(),
            "early Stop cannot invent a note from future speech"
        );
    }
    click(&mut stopped, "section-source-0");
    assert_eq!(
        fixture(&stopped).evidence,
        None,
        "unsupported source disclosure is disabled"
    );
    assert!(evidence_lines(&stopped).is_empty());
    let frozen = semantic_state(fixture(&stopped));
    advance(&mut stopped, duration() * 2.0 + 0.1);
    assert_eq!(semantic_state(fixture(&stopped)), frozen);
    assert!(!fixture(&stopped).recording);
    assert_eq!(fixture(&stopped).index, 0);
    assert!(stopped.playground_element("recording-section-1").is_none());

    let mut held = runtime("Listening", false);
    held.playground_trigger('p');
    advance(&mut held, boundary(1) + 0.1);
    held.playground_trigger('x');
    let frozen = semantic_state(fixture(&held));
    advance(&mut held, duration() * 2.0 + 0.1);
    assert_eq!(semantic_state(fixture(&held)), frozen);
    assert_eq!(fixture(&held).index, 1);
    assert!(fixture(&held).motion_held);
    assert!(held.playground_element("settled-note-0").is_some());
    assert!(held.playground_element("transient-speech-1").is_some());
    assert!(held.playground_element("recording-section-2").is_none());
}

#[test]
fn reset_variant_and_story_switch_cancel_old_replay_without_changing_the_live_app() {
    let mut rt = runtime("Listening", false);
    let live = live_snapshot(&rt.state);
    rt.playground_trigger('s');
    advance(&mut rt, 1.0);
    rt.playground_trigger('r');
    let reset = semantic_state(fixture(&rt));
    advance(&mut rt, duration() * 2.0 + 0.1);
    assert_eq!(semantic_state(fixture(&rt)), reset);

    rt.playground_trigger('p');
    advance(&mut rt, 1.0);
    rt.open_playground(INVENTORY[0].0, Some("Several notes"));
    let variant = semantic_state(fixture(&rt));
    assert_eq!(fixture(&rt).index, 3);
    assert_single_activity(&rt, Some(3));
    for index in 0..3 {
        assert_completed_visibility(&rt, index, index > 0);
    }
    advance(&mut rt, duration() * 2.0 + 0.1);
    assert_eq!(semantic_state(fixture(&rt)), variant);

    rt.playground_trigger('p');
    advance(&mut rt, 1.0);
    rt.open_playground("Identity/Savit logo", Some("Paused"));
    advance(&mut rt, duration() * 2.0 + 0.1);
    rt.open_playground(INVENTORY[0].0, None);
    let returned = semantic_state(fixture(&rt));
    advance(&mut rt, duration() * 2.0 + 0.1);
    assert_eq!(
        semantic_state(fixture(&rt)),
        returned,
        "leaving cancels the previous script"
    );
    assert_eq!(live_snapshot(&rt.state), live);
}

#[test]
fn reduced_motion_preserves_completed_notes_and_compact_hero_stays_inside_its_frame() {
    let mut ordinary = runtime("Listening", false);
    let mut reduced = runtime("Reduced motion", false);
    assert!(reduced.playground_element("credits-still-text").is_some());
    assert!(reduced.playground_element("credits-stream-2").is_none());
    assert_eq!(
        element(&reduced, "transient-speech-2").rect[3],
        CREDITS_HEIGHT
    );
    ordinary.playground_trigger('p');
    reduced.playground_trigger('p');
    advance(&mut ordinary, duration() + 0.1);
    advance(&mut reduced, duration() + 0.1);
    assert_eq!(
        semantic_state(fixture(&ordinary)),
        semantic_state(fixture(&reduced))
    );
    assert!(fixture(&reduced).reduced_motion);
    for (index, section) in SECTIONS.iter().enumerate() {
        expand_completed(&mut ordinary, index);
        expand_completed(&mut reduced, index);
        for point in 0..section.notes.len() {
            let key = format!("insight-{index}-{point}");
            assert_eq!(element(&ordinary, &key).text, element(&reduced, &key).text);
        }
    }
    for dark in [false, true] {
        let fixture = Fixture::from_app(&live_sample());
        let mut rt = Runtime::new(fixture, view, (360.0, 560.0), Env::new(dark, 1.0));
        rt.frame(0.0);
        rt.frame(STEP);
        let hero = rt
            .elements()
            .into_iter()
            .find(|node| node.key.as_deref() == Some("recording-hero"))
            .unwrap();
        assert!(hero.rect[0] >= 0.0 && hero.rect[0] + hero.rect[2] <= 360.5);
        assert!(hero.rect[1] >= 0.0 && hero.rect[1] + hero.rect[3] <= 560.5);
        for key in [
            "recording-card-stop",
            "recording-card-wave",
            "recording-card-time",
        ] {
            let node = local_element(&rt, key);
            assert!(
                node.rect[0] >= hero.rect[0]
                    && node.rect[0] + node.rect[2] <= hero.rect[0] + hero.rect[2] + 0.5,
                "{key} escaped the compact recorder"
            );
        }
    }
}

#[test]
fn two_newest_completed_sections_open_and_collapsed_sections_keep_their_time_span() {
    let mut rt = runtime("Next section", false);
    assert_eq!(fixture(&rt).completed_count(), 1);
    assert_completed_visibility(&rt, 0, true);
    rt.open_playground(INVENTORY[0].0, Some("Several notes"));
    assert_eq!(fixture(&rt).completed_count(), 3);
    for index in 0..3 {
        assert_completed_visibility(&rt, index, index >= 1);
    }
    assert_single_activity(&rt, Some(3));
    rt.open_playground(INVENTORY[0].0, Some("Finished"));
    assert_eq!(fixture(&rt).completed_count(), 4);
    for index in 0..4 {
        assert_completed_visibility(&rt, index, index >= 2);
    }
    assert_single_activity(&rt, None);
}

#[test]
fn reopening_pins_an_old_section_and_manual_collapse_survives_next_completion() {
    let mut rt = runtime("Listening", false);
    let live = live_snapshot(&rt.state);
    rt.playground_trigger('p');
    advance(&mut rt, boundary(3) + 0.1);
    assert_completed_visibility(&rt, 0, false);
    click(&mut rt, "section-title-0");
    assert_completed_visibility(&rt, 0, true);
    assert!(fixture(&rt).expanded_sections.contains(&0));
    click(&mut rt, "section-title-2");
    assert_completed_visibility(&rt, 2, false);
    assert!(fixture(&rt).collapsed_sections.contains(&2));
    advance(&mut rt, duration());
    assert!(fixture(&rt).phase == Phase::Ready);
    assert_eq!(fixture(&rt).completed_count(), 4);
    assert_completed_visibility(&rt, 0, true);
    assert_completed_visibility(&rt, 1, false);
    assert_completed_visibility(&rt, 2, false);
    assert_completed_visibility(&rt, 3, true);
    click(&mut rt, "section-title-0");
    assert_completed_visibility(&rt, 0, false);
    click(&mut rt, "section-title-2");
    assert_completed_visibility(&rt, 2, true);
    assert_eq!(live_snapshot(&rt.state), live);
}

fn local_element(rt: &Runtime<Fixture>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|node| !node.exiting && node.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

#[test]
fn credits_move_up_inside_a_fixed_viewport_without_moving_the_cards() {
    let mut state = Fixture::from_app(&live_sample());
    state.seek_topic(1, 0);
    state.words = 3;
    let mut rt = Runtime::new(state, view, (900.0, 1600.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let viewport = local_element(&rt, "transient-speech-1");
    assert_eq!(viewport.rect[3], CREDITS_HEIGHT);
    assert!(viewport.inert && !viewport.focusable);
    let active = local_element(&rt, "recording-section-1").rect;
    let settled = local_element(&rt, "recording-section-0").rect;
    let initial_line = local_element(&rt, "credit-line-19");
    let initial_y = initial_line.rect[1];
    let mut previous_y = initial_y;
    let mut largest_step = 0.0_f32;
    // Grow the wrapped utterance, then append the next turn. The previous turn
    // must travel upward while the viewport and surrounding cards keep their geometry.
    for (line, words) in [
        (19, TRANSCRIPT[19].text.split_whitespace().count()),
        (20, TRANSCRIPT[20].text.split_whitespace().count()),
    ] {
        rt.update(move |s, tx| {
            s.line = line;
            s.words = words;
            s.clock_ms = TRANSCRIPT[line].end_ms;
            tx.animated();
        });
        for _ in 0..60 {
            rt.frame(STEP);
            let row = local_element(&rt, "credit-line-19");
            assert_eq!(row.path, initial_line.path);
            assert!(
                row.rect[1] <= previous_y + 0.5,
                "credits should climb, not reverse: {} -> {}",
                previous_y,
                row.rect[1]
            );
            largest_step = largest_step.max((row.rect[1] - previous_y).abs());
            previous_y = row.rect[1];
            for (key, expected) in [
                ("transient-speech-1", viewport.rect),
                ("recording-section-1", active),
                ("recording-section-0", settled),
            ] {
                let actual = local_element(&rt, key).rect;
                assert!(
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(a, e)| (*a - e).abs() < 0.5),
                    "{key} moved: {expected:?} -> {actual:?}"
                );
            }
        }
    }
    assert!(
        previous_y < initial_y - 10.0,
        "previous utterances need visible upward travel"
    );
    assert!(
        largest_step < 18.0,
        "credits should glide rather than jump: largest frame {largest_step}"
    );
    assert_eq!(
        local_element(&rt, "credit-words-19").text.as_deref(),
        Some(TRANSCRIPT[19].text.as_str())
    );
    assert_eq!(
        local_element(&rt, "credit-words-20").text.as_deref(),
        Some(TRANSCRIPT[20].text.as_str())
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter_map(|n| n.key.as_deref())
            .filter(|key| key.starts_with("credit-line-"))
            .count(),
        rt.state.line - SECTIONS[rt.state.index].first_line + 1
    );
}

#[test]
fn credits_do_not_jump_when_old_speech_passes_the_top_edge() {
    let mut state = Fixture::from_app(&live_sample());
    state.seek_topic(1, 3);
    state.words = TRANSCRIPT[state.line].text.split_whitespace().count();
    let mut rt = Runtime::new(state, view, (900.0, 1600.0), Env::new(false, 1.0));
    rt.frame(0.0);
    for _ in 0..60 {
        rt.frame(STEP);
    }
    let viewport = local_element(&rt, "transient-speech-1").rect;
    let active = local_element(&rt, "recording-section-1").rect;
    let mut worst_step = 0.0_f32;
    let mut worst_reverse = 0.0_f32;
    // Cross the old four-turn tail boundary and append several more turns.
    // New-turn spacing must glide with its row, and older speech must not be
    // removed while the pinned viewport follows the stream.
    for incoming in 23..28 {
        let survivor = format!("credit-line-{}", incoming - 1);
        let mut previous_y = local_element(&rt, &survivor).rect[1];
        rt.update(move |s, tx| {
            s.line = incoming;
            s.words = 1;
            s.clock_ms = TRANSCRIPT[incoming].start_ms;
            tx.animated();
        });
        for _ in 0..90 {
            rt.frame(STEP);
            let y = local_element(&rt, &survivor).rect[1];
            worst_step = worst_step.max((y - previous_y).abs());
            worst_reverse = worst_reverse.max(y - previous_y);
            previous_y = y;
            for (key, expected) in [
                ("transient-speech-1", viewport),
                ("recording-section-1", active),
            ] {
                let actual = local_element(&rt, key).rect;
                assert!(
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(a, e)| (*a - e).abs() < 0.5)
                );
            }
        }
    }
    assert!(
        worst_step < 8.0,
        "speech jumped {worst_step} points in one frame; reverse {worst_reverse}"
    );
    assert!(
        worst_reverse < 0.5,
        "speech reversed by {worst_reverse} points"
    );
}

#[test]
fn saved_recorder_plays_pauses_seeks_and_changes_speed_without_touching_capture() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = runtime("Playback", false);
    let live = live_snapshot(&rt.state);
    let captured = fixture(&rt).clock_ms;
    assert_eq!(fixture(&rt).audio.position_ms(), 163_000);
    let hero = element(&rt, "recording-hero").rect;
    click(&mut rt, "recording-card-play");
    advance(&mut rt, 1.0);
    assert!(fixture(&rt).audio.playing());
    assert!((164_000..=164_200).contains(&fixture(&rt).audio.position_ms()));
    click(&mut rt, "recording-card-play");
    let paused = fixture(&rt).audio.position_ms();
    advance(&mut rt, 0.6);
    assert_eq!(fixture(&rt).audio.position_ms(), paused);
    click(&mut rt, "recording-card-forward");
    assert_eq!(fixture(&rt).audio.position_ms(), paused + 15_000);
    click(&mut rt, "recording-card-back");
    assert_eq!(fixture(&rt).audio.position_ms(), paused);
    click(&mut rt, "recording-card-rate");
    assert_eq!(fixture(&rt).audio.rate(), 1.25);
    click(&mut rt, "recording-card-wave");
    assert!((fixture(&rt).audio.position_ms() as f64 / captured as f64 - 0.5).abs() < 0.02);
    assert!(!fixture(&rt).audio.playing());
    for (key, expected) in [(Key::End, captured), (Key::Home, 0)] {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(STEP);
        assert_eq!(fixture(&rt).audio.position_ms(), expected);
    }
    assert_eq!(element(&rt, "recording-hero").rect, hero);
    assert_eq!(fixture(&rt).clock_ms, captured);
    assert_eq!(live_snapshot(&rt.state), live);
    rt.open_playground(INVENTORY[0].0, Some("Listening"));
    assert!(!fixture(&rt).audio.playing());
    assert_eq!(fixture(&rt).audio.position_ms(), 0);
}

#[test]
fn cancelling_a_seek_restores_playback_and_live_capture_has_no_hidden_preview() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = runtime("Playback", false);
    click(&mut rt, "recording-card-play");
    let initial = fixture(&rt).audio.position_ms();
    let wave = element(&rt, "recording-card-wave").rect;
    let y = wave[1] + wave[3] * 0.5;
    rt.pointer_down(wave[0] + wave[2] * 0.3, y);
    rt.pointer_move(wave[0] + wave[2] + 10.0, y);
    rt.frame(STEP);
    assert!(!fixture(&rt).audio.playing());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(STEP);
    assert!(fixture(&rt).audio.playing());
    assert!((fixture(&rt).audio.position_ms() as i64 - initial as i64).abs() < 100);
    rt.open_playground(INVENTORY[0].0, Some("Next section"));
    click(&mut rt, "section-source-0");
    assert!(!element(&rt, "section-listen-0").focusable);
    click(&mut rt, "section-listen-0");
    assert!(fixture(&rt).recording);
    assert!(!fixture(&rt).audio.playing());
    assert_eq!(fixture(&rt).playback, None);
}
