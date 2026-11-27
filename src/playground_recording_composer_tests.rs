//! Attachment ownership and native composer interaction regressions.
use super::*;
use rune::{App, AppSpec, ElementInfo, Env, Ime, Key, KeyEvent, Mods, Runtime, TextEdit};

const STEP: f64 = 1.0 / 60.0;

fn sample() -> Fixture {
    Fixture::from_app(&crate::State::default())
}

fn settle<S: 'static>(rt: &mut Runtime<S>) {
    rt.frame(0.0);
    for _ in 0..30 {
        rt.frame(STEP);
    }
}

fn element<S: 'static>(rt: &Runtime<S>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|node| !node.exiting && node.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let path = element(rt, key).path;
    rt.update(move |_, tx| tx.scroll_into_view(path));
    settle(rt);
    let [x, y, w, h] = element(rt, key).rect;
    rt.pointer_move(x + w * 0.5, y + h * 0.5);
    rt.pointer_down(x + w * 0.5, y + h * 0.5);
    rt.pointer_up(x + w * 0.5, y + h * 0.5);
    settle(rt);
}

fn key<S: 'static>(rt: &mut Runtime<S>, value: Key, mods: Mods) {
    rt.key(KeyEvent { key: value, mods });
    settle(rt);
}

fn type_text<S: 'static>(rt: &mut Runtime<S>, text: &str) {
    key(rt, Key::Text(text.into()), Mods::default());
}

fn runtime(state: Fixture, size: (f32, f32)) -> Runtime<Fixture> {
    let mut rt = Runtime::new(state, view, size, Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

#[test]
fn submit_snapshots_capture_or_playback_time_independently_of_the_target_section() {
    let mut s = sample();
    s.seek_topic(2, 4);
    s.clock_ms = 312_345;
    s.capture_ms = 312_345;
    s.select_note_section(0);
    s.note_drafts
        .insert(0, TextEdit::new("Earlier topic, captured now"));
    let live_id = s.keep_note_at(1_800_000_000_000).unwrap();
    let live_note = s.personal_notes.get(live_id).unwrap();
    assert_eq!(live_note.section_id, SECTIONS[0].id);
    assert_eq!(live_note.media_time_ms, 312_345);
    assert_eq!(live_note.created_at_ms, 1_800_000_000_000);

    s.finish();
    s.audio.seek(84_321, 0.0, s.clock_ms);
    s.select_note_section(1);
    s.note_drafts.insert(
        1,
        TextEdit::new("Playback thought about the previous topic"),
    );
    let replay_id = s.keep_note_at(1_800_000_010_000).unwrap();
    let replay_note = s.personal_notes.get(replay_id).unwrap();
    assert_eq!(replay_note.section_id, SECTIONS[1].id);
    assert_eq!(replay_note.media_time_ms, 84_321);
    assert_eq!(replay_note.created_at_ms, 1_800_000_010_000);
    s.audio.seek(200_000, 1.0, s.clock_ms);
    assert_eq!(
        s.personal_notes.get(replay_id).unwrap().media_time_ms,
        84_321
    );
    assert_eq!(
        s.personal_notes.get(live_id).unwrap().media_time_ms,
        312_345
    );
}

#[test]
fn manually_targeted_old_section_survives_new_live_sections_and_manual_collapse_wins() {
    let mut s = sample();
    s.seek_topic(2, 1);
    s.select_note_section(0);
    s.note_drafts
        .insert(0, TextEdit::new("Keep this on onboarding"));
    s.seek_topic(3, 3);
    s.collapsed_sections.insert(0);
    assert_eq!(s.note_target(), 0);
    assert!(!s.section_expanded(0));
    let id = s.keep_note_at(123_000).unwrap();
    assert_eq!(s.personal_notes.get(id).unwrap().section_id, SECTIONS[0].id);
    assert_eq!(
        s.note_target(),
        0,
        "manual targeting remains sticky after a save"
    );
    assert!(
        !s.section_expanded(0),
        "saving must respect a deliberate manual collapse"
    );
    assert!(s.collapsed_sections.contains(&0));
    assert!(
        !s.expanded_sections.contains(&0),
        "saving cannot silently pin a card"
    );
}

#[test]
fn typing_freezes_the_auto_target_and_each_section_keeps_its_own_draft() {
    let mut rt = runtime(sample(), (1100.0, 900.0));
    click(&mut rt, "recording-note-input");
    type_text(&mut rt, "First section draft");
    assert_eq!(rt.state.draft_section, Some(0));
    rt.update(|s, tx| {
        s.seek_topic(1, 3);
        tx.animated();
    });
    settle(&mut rt);
    assert_eq!(
        rt.state.note_target(),
        0,
        "new speech cannot steal a typed draft"
    );
    assert_eq!(rt.state.note_drafts[&0].text, "First section draft");

    click(&mut rt, "recording-note-follow-live");
    assert_eq!(rt.state.note_target(), 1);
    click(&mut rt, "recording-note-input");
    type_text(&mut rt, "Second section draft");
    assert_eq!(rt.state.note_drafts[&1].text, "Second section draft");
    click(&mut rt, "section-title-0");
    assert_eq!(rt.state.composer_target, Some(0));
    assert_eq!(rt.state.note_target(), 0);
    assert_eq!(rt.state.note_drafts[&0].text, "First section draft");
    assert_eq!(rt.state.note_drafts[&1].text, "Second section draft");
    click(&mut rt, "recording-note-keep");
    assert_eq!(rt.state.personal_notes.notes().len(), 1);
    assert_eq!(
        rt.state.personal_notes.notes()[0].section_id,
        SECTIONS[0].id
    );
    assert_eq!(
        rt.state.personal_notes.notes()[0].text,
        "First section draft"
    );
    assert!(
        rt.state
            .note_drafts
            .get(&0)
            .is_none_or(|draft| draft.text.is_empty())
    );
    assert_eq!(rt.state.note_drafts[&1].text, "Second section draft");
}

#[test]
fn editing_a_margin_note_preserves_its_original_attachment_and_timestamps() {
    let mut s = sample();
    s.seek_topic(3, 7);
    s.expanded_sections.insert(0);
    let id = s
        .personal_notes
        .append(SECTIONS[0].id, "Original text", 54_000, 1_000)
        .unwrap();
    let original = s.personal_notes.get(id).unwrap().clone();
    let mut rt = runtime(s, (1100.0, 900.0));
    click(&mut rt, &format!("recording-personal-note-{id}"));
    assert_eq!(rt.state.editing_note, Some(id));
    assert_eq!(rt.state.edit_drafts[&id].text, "Original text");
    assert!(element(&rt, "recording-note-input").focused);
    rt.update(move |s, _| {
        s.edit_drafts
            .insert(id, TextEdit::new("Revised after listening later"));
        s.clock_ms = 500_000;
    });
    settle(&mut rt);
    assert_eq!(rt.state.keep_note_at(9_000), Some(id));
    let edited = rt.state.personal_notes.get(id).unwrap();
    assert_eq!(edited.section_id, original.section_id);
    assert_eq!(edited.media_time_ms, original.media_time_ms);
    assert_eq!(edited.created_at_ms, original.created_at_ms);
    assert_eq!(edited.updated_at_ms, 9_000);
    assert_eq!(edited.text, "Revised after listening later");
    assert_eq!(rt.state.personal_notes.notes().len(), 1);
}

fn contained(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.5
        && inner[1] >= outer[1] - 0.5
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
}

#[test]
fn composer_stays_at_the_bottom_as_content_scrolls_and_capture_advances() {
    for size in [(1100.0, 900.0), (360.0, 640.0)] {
        let mut s = sample();
        s.seek_topic(3, 7);
        let mut rt = runtime(s, size);
        let footer = element(&rt, "recording-note-footer").rect;
        let composer = element(&rt, "recording-note-composer").rect;
        let scroll = element(&rt, "recording-section-scroll").rect;
        let hero_before = element(&rt, "recording-hero").rect;
        assert!(contained(footer, [0.0, 0.0, size.0, size.1]));
        assert!(contained(composer, footer));
        assert!((footer[1] + footer[3] - size.1).abs() < 0.5);
        assert!(scroll[1] + scroll[3] <= footer[1] + 0.5);
        for key in ["recording-note-input", "recording-note-keep"] {
            assert!(
                contained(element(&rt, key).rect, composer),
                "{key} overflows at {size:?}"
            );
        }
        rt.update(|_, tx| tx.scroll_to_bottom("recording-section-scroll"));
        settle(&mut rt);
        assert!(
            element(&rt, "recording-hero").rect[1] < hero_before[1] - 1.0,
            "fixture must actually scroll"
        );
        rt.update(|s, tx| {
            s.line += 1;
            s.words = 5;
            s.clock_ms += 1_000;
            tx.animated();
        });
        settle(&mut rt);
        assert_eq!(element(&rt, "recording-note-footer").rect, footer);
        assert_eq!(element(&rt, "recording-note-composer").rect, composer);
        assert!(element(&rt, "recording-note-keep").visible[2] > 0.0);
    }
}

#[test]
fn return_keeps_shift_return_adds_a_line_and_ime_composition_cannot_submit() {
    let mut rt = runtime(sample(), (1100.0, 900.0));
    click(&mut rt, "recording-note-input");
    type_text(&mut rt, "First line");
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    type_text(&mut rt, "Second line");
    assert!(rt.state.personal_notes.notes().is_empty());
    assert_eq!(rt.state.note_drafts[&0].text, "First line\nSecond line");
    rt.ime(Ime::Enabled);
    rt.ime(Ime::Preedit("か".into(), Some((0, 3)), Vec::new()));
    settle(&mut rt);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state.personal_notes.notes().is_empty(),
        "Return during preedit must not keep a partial note"
    );
    rt.ime(Ime::Commit("家".into()));
    settle(&mut rt);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.personal_notes.notes().len(), 1);
    assert_eq!(
        rt.state.personal_notes.notes()[0].text,
        "First line\nSecond line家"
    );
    assert!(
        rt.state
            .note_drafts
            .get(&0)
            .is_none_or(|draft| draft.text.is_empty())
    );
}

#[test]
fn registered_composer_clicks_and_keep_do_not_modify_the_live_app() {
    fn live_state() -> crate::State {
        let mut state = crate::State::default();
        crate::scenes::library_scene(&mut state);
        state.library.documents[0].title = "Unchanged live document".into();
        state.capture.url = TextEdit::new("https://example.test/private-live-draft");
        state
    }
    let state = live_state();
    let snapshot = |s: &crate::State| {
        serde_json::json!({
            "documents": s.library.documents,
            "session": s.connection.session,
            "draft": s.capture.url.text,
            "annotations": s.annotations.items,
            "selected": s.reader.selected,
            "epoch": s.epoch.load(std::sync::atomic::Ordering::SeqCst),
        })
    };
    let original = snapshot(&state);
    let mut rt = App::new(AppSpec::new(
        "Composer isolation",
        (1440.0, 960.0),
        live_state,
        crate::ui::view,
    ))
    .playground(crate::playground::build())
    .headless_runtime((1440.0, 960.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.open_playground(INVENTORY[0].0, Some("Several notes"));
    click(&mut rt, "section-title-0");
    click(&mut rt, "recording-note-input");
    type_text(&mut rt, "Only this earlier fixture section");
    key(&mut rt, Key::Enter, Mods::default());
    let fixture = rt.playground_state::<Fixture>().unwrap();
    assert_eq!(fixture.personal_notes.notes().len(), 1);
    assert_eq!(fixture.personal_notes.notes()[0].section_id, SECTIONS[0].id);
    assert_eq!(
        fixture.personal_notes.notes()[0].text,
        "Only this earlier fixture section"
    );
    assert_eq!(snapshot(&rt.state), original);
}

#[test]
fn unfinished_edits_survive_browsing_and_cancel_discards_only_the_chosen_revision() {
    let mut s = sample();
    s.seek_topic(3, 7);
    s.expanded_sections.insert(0);
    s.expanded_sections.insert(1);
    let first = s
        .personal_notes
        .append(SECTIONS[0].id, "First saved note", 20_000, 1_000)
        .unwrap();
    let second = s
        .personal_notes
        .append(SECTIONS[1].id, "Second saved note", 160_000, 2_000)
        .unwrap();
    let mut rt = runtime(s, (1100.0, 900.0));
    click(&mut rt, &format!("recording-personal-note-{first}"));
    key(&mut rt, Key::End, Mods::default());
    type_text(&mut rt, " + unkept first edit");
    let unfinished = rt.state.edit_drafts[&first].text.clone();
    assert!(unfinished.contains("unkept first edit"));
    click(&mut rt, "section-title-2");
    assert_eq!(rt.state.editing_note, None);
    click(&mut rt, &format!("recording-personal-note-{first}"));
    assert_eq!(rt.state.edit_drafts[&first].text, unfinished);
    click(&mut rt, &format!("recording-personal-note-{first}"));
    assert_eq!(
        rt.state.edit_drafts[&first].text, unfinished,
        "reopening the same note must not reset its edit"
    );
    click(&mut rt, "recording-note-follow-live");
    click(&mut rt, &format!("recording-personal-note-{second}"));
    key(&mut rt, Key::End, Mods::default());
    type_text(&mut rt, " + independent second edit");
    let other = rt.state.edit_drafts[&second].text.clone();
    click(&mut rt, &format!("recording-personal-note-{first}"));
    assert_eq!(rt.state.edit_drafts[&first].text, unfinished);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.edit_drafts.contains_key(&first));
    assert_eq!(rt.state.edit_drafts[&second].text, other);
    assert_eq!(
        rt.state.personal_notes.get(first).unwrap().text,
        "First saved note"
    );
    click(&mut rt, &format!("recording-personal-note-{first}"));
    assert_eq!(rt.state.edit_drafts[&first].text, "First saved note");
}

#[test]
fn stopping_with_a_live_draft_retains_its_capture_timestamp_and_new_saved_drafts_use_playback() {
    let mut s = sample();
    s.seek_topic(1, 0);
    s.select_note_section(0);
    s.note_drafts
        .insert(0, TextEdit::new("Still typing when recording stops"));
    s.draft_media.insert(
        0,
        DraftMedia {
            capture: true,
            position_ms: 100_000,
        },
    );
    s.clock_ms = 110_000; // Transcript lags the independently advancing audio clock.
    s.capture_ms = 123_456;
    s.finish();
    assert_eq!(s.audio.position_ms(), 0);
    let id = s.keep_note_at(8_000).unwrap();
    let note = s.personal_notes.get(id).unwrap();
    assert_eq!(note.media_time_ms, 123_456);
    assert_eq!(note.section_id, SECTIONS[0].id);
    assert_eq!(note.created_at_ms, 8_000);
    s.select_note_section(1);
    s.audio.seek(74_321, 0.0, s.clock_ms);
    s.note_drafts
        .insert(1, TextEdit::new("A new thought during playback"));
    let playback_id = s.keep_note_at(9_000).unwrap();
    assert_eq!(
        s.personal_notes.get(playback_id).unwrap().media_time_ms,
        74_321
    );
    assert_eq!(s.personal_notes.get(id).unwrap().media_time_ms, 123_456);
}

#[test]
fn saving_reveals_a_note_for_two_completions_without_permanently_pinning_the_section() {
    let mut s = sample();
    s.seek_topic(2, 0);
    s.select_note_section(0);
    s.note_drafts
        .insert(0, TextEdit::new("A note that deserves a brief reveal"));
    s.keep_note_at(5_000).unwrap();
    assert!(!s.expanded_sections.contains(&0));
    assert!(s.section_expanded(0));
    s.seek_topic(3, 0);
    assert!(
        s.section_expanded(0),
        "one newer completion keeps the reveal open"
    );
    s.finish();
    assert!(
        !s.section_expanded(0),
        "two newer completions restore automatic collapse"
    );
    assert_eq!(s.personal_notes.notes().len(), 1);
}

#[test]
fn note_options_move_trash_and_undo_preserve_note_identity_timestamps_and_unsaved_text() {
    let mut s = sample();
    s.seek_topic(3, 7);
    s.expanded_sections.insert(0);
    let id = s
        .personal_notes
        .append(SECTIONS[0].id, "Keep this identity", 42_000, 1_000)
        .unwrap();
    let original = s.personal_notes.get(id).unwrap().clone();
    let mut rt = runtime(s, (1100.0, 900.0));
    click(&mut rt, &format!("recording-personal-note-{id}"));
    key(&mut rt, Key::End, Mods::default());
    type_text(&mut rt, " + unfinished");
    let edit = rt.state.edit_drafts[&id].text.clone();
    click(&mut rt, "recording-note-options");
    assert!(rt.popup_menu().is_some());
    rt.resolve_popup(Some("move-1")).unwrap();
    settle(&mut rt);
    let moved = rt.state.personal_notes.get(id).unwrap();
    assert_eq!(moved.section_id, SECTIONS[1].id);
    assert_eq!(moved.id, original.id);
    assert_eq!(moved.media_time_ms, original.media_time_ms);
    assert_eq!(moved.created_at_ms, original.created_at_ms);
    assert_eq!(rt.state.edit_drafts[&id].text, edit);
    assert_eq!(rt.state.note_target(), 1);
    click(&mut rt, "recording-note-options");
    rt.resolve_popup(Some("delete")).unwrap();
    settle(&mut rt);
    assert!(rt.state.personal_notes.get(id).is_none());
    assert_eq!(rt.state.personal_notes.trash_len(), 1);
    click(&mut rt, "recording-note-undo");
    assert_eq!(
        rt.state.personal_notes.get(id).unwrap().section_id,
        SECTIONS[1].id
    );
    assert_eq!(
        rt.state.personal_notes.get(id).unwrap().media_time_ms,
        42_000
    );
    assert_eq!(rt.state.edit_drafts[&id].text, edit);
}

#[test]
fn many_margin_notes_are_bounded_and_a_long_note_can_be_read_without_entering_the_editor() {
    let mut s = sample();
    s.seek_topic(1, 4);
    let mut ids = Vec::new();
    for n in 0..5 {
        let text = if n == 4 {
            "A longer personal note that needs room to read completely. ".repeat(16)
        } else {
            format!("Attached thought {n}")
        };
        ids.push(
            s.personal_notes
                .append(SECTIONS[1].id, &text, 160_000 + n, 1_000 + n)
                .unwrap(),
        );
    }
    let mut rt = runtime(s, (1100.0, 900.0));
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some(&format!("recording-personal-note-{}", ids[0])))
    );
    assert!(element(&rt, &format!("recording-personal-note-{}", ids[4])).rect[3] < 150.0);
    let last = ids[4];
    click(&mut rt, &format!("recording-note-read-{last}"));
    assert_eq!(
        rt.state.editing_note, None,
        "reading is distinct from editing"
    );
    assert!(element(&rt, &format!("recording-personal-text-{last}")).rect[3] > 88.0);
    click(&mut rt, "recording-notes-density-1");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(&format!("recording-personal-note-{}", ids[0])))
    );
    click(&mut rt, "recording-notes-density-1");
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some(&format!("recording-personal-note-{}", ids[0])))
    );
}

#[test]
fn focusing_an_empty_live_composer_does_not_turn_a_later_playback_note_into_a_live_draft() {
    let mut s = sample();
    s.capture_ms = 80_000;
    let mut rt = runtime(s, (1100.0, 900.0));
    click(&mut rt, "recording-note-input");
    assert!(rt.state.draft_media[&0].capture);
    rt.update(|s, _| {
        s.finish();
        s.audio.seek(12_000, 0.0, s.clock_ms);
    });
    settle(&mut rt);
    click(&mut rt, "recording-note-input");
    type_text(&mut rt, "A thought begun after recording stopped");
    assert!(!rt.state.draft_media[&0].capture);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.personal_notes.notes()[0].media_time_ms, 12_000);
}
