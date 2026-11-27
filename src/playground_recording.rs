//! Playground-only direction study. Owns no account, microphone, transcript archive or AI client.
use crate::theme::{Appearance, ResolvedTheme, ThemeSettings};
use rune::{
    Color, Cx, El, GrowthSpec, Icon, LoopSpec, Play, Playground, ScrollSpec, Spring, Stage, Story,
    TextStyle, Transition, col, el, icon, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
#[path = "playground_recording_playback.rs"]
mod playback;
use playback::Playback;
#[path = "playground_recording_notes.rs"]
mod notes;
use notes::SectionNotes;
#[path = "playground_recording_composer.rs"]
mod composer;

pub(crate) const INVENTORY: &[(&str, &[&str])] = &[(
    "Meetings/Recording card",
    &[
        "Listening",
        "Section ready",
        "Next section",
        "Several notes",
        "Source evidence",
        "Finished",
        "Reduced motion",
        "Playback",
        "Personal notes",
    ],
)];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Listening,
    Ready,
}

#[derive(serde::Deserialize)]
struct TranscriptLine {
    source: String,
    start_ms: u64,
    end_ms: u64,
    text: String,
}
#[derive(serde::Deserialize)]
struct Note {
    kind: String,
    text: String,
    owner: Option<String>,
    lines: Vec<usize>,
}
#[derive(serde::Deserialize)]
struct Topic {
    id: usize,
    title: String,
    first_line: usize,
    notes: Vec<Note>,
}
#[derive(serde::Deserialize)]
struct Seed {
    title: String,
    topics: Vec<Topic>,
}
struct Section {
    id: usize,
    title: String,
    start: String,
    end: String,
    first_line: usize,
    notes: Vec<Note>,
}
static TRANSCRIPT: std::sync::LazyLock<Vec<TranscriptLine>> = std::sync::LazyLock::new(|| {
    include_str!("../fixtures/recording-card/lantern-transcript.ndjson")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("the Hex sample transcript parses"))
        .collect()
});
static SEED: std::sync::LazyLock<Seed> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../fixtures/recording-card/lantern-notes.json"
    ))
    .expect("the Hex sample notes parse")
});
static SECTIONS: std::sync::LazyLock<Vec<Section>> = std::sync::LazyLock::new(|| {
    let seed: Seed = serde_json::from_str(include_str!(
        "../fixtures/recording-card/lantern-notes.json"
    ))
    .unwrap();
    let boundaries: Vec<_> = seed.topics.iter().map(|t| t.first_line).collect();
    seed.topics
        .into_iter()
        .enumerate()
        .map(|(index, topic)| Section {
            id: topic.id,
            start: clock(TRANSCRIPT[topic.first_line].start_ms),
            end: clock(
                boundaries
                    .get(index + 1)
                    .map(|next| TRANSCRIPT[*next].start_ms)
                    .unwrap_or_else(end_ms),
            ),
            title: topic.title,
            first_line: topic.first_line,
            notes: topic.notes,
        })
        .collect()
});
// A compact application scale; full document-reading typography overwhelms this surface.
const NOTE_TEXT: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
const SECTION_TITLE: TextStyle = TextStyle::new(13.0, 560.0).lh(18.0);
const HERO_TITLE: TextStyle = TextStyle::new(20.0, 550.0).lh(26.0);
const NOTE_RAIL: f32 = 24.0;
// Pinned Rune motion-bento default roles (chaos/src/look.rs). Streaming keeps Rune's
// dedicated growth follower; layout and controls have explicit, non-bouncy springs.
const LAYOUT_MOTION: Spring = Spring::new(0.40, 0.0);
const CONTROL_MOTION: Spring = Spring::new(0.25, 0.0);
static PLAY: Icon = Icon {
    name: "recording-play",
    view: 16.0,
    body: r#"<path d="M5 3.4a.6.6 0 0 1 .9-.52l7 4.08a1.2 1.2 0 0 1 0 2.08l-7 4.08a.6.6 0 0 1-.9-.52z" fill="currentColor"/>"#,
};
static PAUSE: Icon = Icon {
    name: "recording-pause",
    view: 16.0,
    body: r#"<g fill="currentColor"><rect x="4" y="3" width="3" height="10" rx=".7"/><rect x="9" y="3" width="3" height="10" rx=".7"/></g>"#,
};
static SOURCE: Icon = Icon {
    name: "recording-note-source",
    view: 16.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.1" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="2.5" width="10" height="11" rx="1.5"/><path d="M5.5 6h5M5.5 8.5h5M5.5 11h2.5"/></g>"#,
};
// Small semantic markers stay distinct even when the app's accent is monochrome.
fn kind_color(kind: &str, t: &ResolvedTheme) -> Color {
    let hex = match (kind, t.kit.dark) {
        ("Decision", false) => "#43836e",
        ("Decision", true) => "#7eb49e",
        ("Action", false) => "#587fa9",
        ("Action", true) => "#8daed3",
        ("Question", false) => "#a17b3e",
        ("Question", true) => "#cbae73",
        _ => return t.colors.muted.alpha(0.65),
    };
    rune::color::hex(hex).unwrap()
}

fn transcript_ink(t: &ResolvedTheme) -> Color {
    t.colors.muted.mix(t.surface.panel, 0.25)
}

const MS_PER_SECOND: f64 = 30_000.0;
fn end_ms() -> u64 {
    TRANSCRIPT.last().unwrap().end_ms + 4_000
}
fn duration() -> f64 {
    end_ms() as f64 / MS_PER_SECOND
}
fn note_ready(note: &Note, clock_ms: u64) -> bool {
    note.lines
        .iter()
        .all(|&line| TRANSCRIPT[line].end_ms <= clock_ms)
}
fn clock(ms: u64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1_000 % 60)
}

#[derive(Clone, Copy, Debug)]
struct DraftMedia {
    capture: bool,
    position_ms: u64,
}

struct Fixture {
    theme: ThemeSettings,
    index: usize,
    phase: Phase,
    words: usize,
    line: usize,
    clock_ms: u64,
    capture_ms: u64,
    capture_anchor: Option<(f64, u64, f64)>,
    browsing_history: bool,
    unseen_sections: usize,
    follow_repaint: bool,
    recording: bool,
    replaying: bool,
    generation: u64,
    evidence: Option<(usize, usize)>,
    playback: Option<usize>,
    audio: Playback,
    scrub_was_playing: bool,
    personal_notes: SectionNotes,
    composer_target: Option<usize>,
    draft_section: Option<usize>,
    note_drafts: std::collections::BTreeMap<usize, rune::TextEdit>,
    empty_note_draft: rune::TextEdit,
    editing_note: Option<u64>,
    edit_drafts: std::collections::BTreeMap<u64, rune::TextEdit>,
    draft_media: std::collections::BTreeMap<usize, DraftMedia>,
    transient_reveals: std::collections::HashMap<usize, usize>,
    expanded_note_sections: std::collections::HashSet<usize>,
    expanded_note_text: std::collections::HashSet<u64>,
    last_deleted_note: Option<u64>,
    reduced_motion: bool,
    motion_held: bool,
    expanded_sections: std::collections::HashSet<usize>,
    collapsed_sections: std::collections::HashSet<usize>,
}

impl Fixture {
    fn from_app(app: &crate::State) -> Self {
        Self {
            theme: ThemeSettings {
                appearance: Appearance::System,
                ..app.appearance.settings
            },
            index: 0,
            phase: Phase::Listening,
            words: 11,
            line: 4,
            clock_ms: TRANSCRIPT[4].start_ms,
            capture_ms: TRANSCRIPT[4].start_ms,
            capture_anchor: None,
            browsing_history: false,
            unseen_sections: 0,
            follow_repaint: false,
            recording: true,
            replaying: false,
            generation: 0,
            evidence: None,
            playback: None,
            audio: Playback::default(),
            scrub_was_playing: false,
            personal_notes: SectionNotes::for_recording("lantern-design-call-v1"),
            composer_target: None,
            draft_section: None,
            note_drafts: Default::default(),
            empty_note_draft: Default::default(),
            editing_note: None,
            edit_drafts: Default::default(),
            draft_media: Default::default(),
            transient_reveals: Default::default(),
            expanded_note_sections: Default::default(),
            expanded_note_text: Default::default(),
            last_deleted_note: None,
            reduced_motion: false,
            motion_held: false,
            expanded_sections: Default::default(),
            collapsed_sections: Default::default(),
        }
    }
    fn reset(&mut self) {
        self.generation += 1;
        self.index = 0;
        self.phase = Phase::Listening;
        self.words = 0;
        self.line = 0;
        self.clock_ms = 0;
        self.capture_ms = 0;
        self.capture_anchor = None;
        self.browsing_history = false;
        self.unseen_sections = 0;
        self.follow_repaint = false;
        self.recording = true;
        self.motion_held = false;
        self.replaying = true;
        self.evidence = None;
        self.playback = None;
        self.audio = Playback::default();
        self.personal_notes.clear();
        self.composer_target = None;
        self.draft_section = None;
        self.note_drafts.clear();
        self.editing_note = None;
        self.edit_drafts.clear();
        self.draft_media.clear();
        self.transient_reveals.clear();
        self.expanded_note_sections.clear();
        self.expanded_note_text.clear();
        self.last_deleted_note = None;
        self.expanded_sections.clear();
        self.collapsed_sections.clear();
    }
    fn capture_position_ms(&self) -> u64 {
        self.capture_ms
    }
    fn media_duration_ms(&self) -> u64 {
        self.capture_ms.max(self.clock_ms)
    }
    fn tick_capture(&mut self, now: f64) -> bool {
        let Some((started, position, rate)) = self.capture_anchor.filter(|_| self.recording) else {
            return false;
        };
        if !now.is_finite() || now < started {
            return false;
        }
        let next = (position as f64 + (now - started) * rate).min(end_ms() as f64) as u64;
        let changed = self.capture_ms != next;
        self.capture_ms = next;
        changed
    }
    fn follows_live(&self) -> bool {
        !self.browsing_history
            && self.composer_target.is_none()
            && self.draft_section.is_none()
            && self.editing_note.is_none()
    }
    fn finish(&mut self) {
        // The audio clock survives the live-to-saved handoff, independently of ASR.
        self.capture_ms = self.capture_ms.max(self.clock_ms);
        if self.recording {
            for (&section, draft) in &self.note_drafts {
                if !draft.text.trim().is_empty() || draft.preedit().is_some() {
                    let media = self.draft_media.entry(section).or_insert(DraftMedia {
                        capture: true,
                        position_ms: self.capture_ms,
                    });
                    if media.capture {
                        media.position_ms = self.capture_ms;
                    }
                }
            }
        }
        self.capture_anchor = None;
        self.generation += 1;
        self.replaying = false;
        self.recording = false;
        self.phase = Phase::Ready;
        self.words = 0;
        self.playback = None;
        self.audio = Playback::default();
    }
    fn seek_topic(&mut self, index: usize, offset: usize) {
        self.index = index;
        self.line = (SECTIONS[index].first_line + offset).min(TRANSCRIPT.len() - 1);
        self.words = 14;
        self.clock_ms = TRANSCRIPT[self.line].start_ms;
        self.capture_ms = self.clock_ms;
    }
    fn snippet(&self) -> String {
        let words: Vec<_> = TRANSCRIPT[self.line]
            .text
            .split_whitespace()
            .take(self.words)
            .collect();
        words[words.len().saturating_sub(17)..].join(" ")
    }
    fn completed_count(&self) -> usize {
        self.index + usize::from(self.phase == Phase::Ready)
    }
    fn section_expanded(&self, index: usize) -> bool {
        !self.collapsed_sections.contains(&index)
            && (self.expanded_sections.contains(&index)
                || index + 2 >= self.completed_count()
                || self
                    .transient_reveals
                    .get(&index)
                    .is_some_and(|&at| self.completed_count() < at + 2))
    }
    fn toggle_section(&mut self, index: usize) {
        if self.section_expanded(index) {
            self.expanded_sections.remove(&index);
            self.collapsed_sections.insert(index);
        } else {
            self.collapsed_sections.remove(&index);
            self.expanded_sections.insert(index);
        }
    }
    fn toggle_audio(&mut self, now: f64) {
        self.audio.toggle(now, self.media_duration_ms());
        self.playback = self.audio.playing().then_some(self.index);
    }
    fn skip_audio(&mut self, seconds: f64, now: f64) {
        let position = (self.audio.position_ms() as f64 + seconds * 1000.0)
            .clamp(0.0, self.media_duration_ms() as f64) as u64;
        self.audio.seek(position, now, self.media_duration_ms());
    }
}

pub(crate) fn register(p: Playground<crate::State>) -> Playground<crate::State> {
    p.story(
        Story::from_real(INVENTORY[0].0, Fixture::from_app, view)
            .variant("Listening", |_| {})
            .variant("Section ready", |s| {
                s.phase = Phase::Ready;
                s.clock_ms = TRANSCRIPT[19].start_ms;
                s.capture_ms = s.clock_ms;
            })
            .variant("Next section", |s| s.seek_topic(1, 3))
            .variant("Several notes", |s| s.seek_topic(3, 7))
            .variant("Source evidence", |s| {
                s.seek_topic(1, 3);
                s.evidence = Some((0, 0));
            })
            .variant("Finished", |s| {
                s.seek_topic(3, 19);
                s.clock_ms = end_ms();
                s.finish();
            })
            .variant("Reduced motion", |s| {
                s.seek_topic(2, 4);
                s.reduced_motion = true;
            })
            .variant("Playback", |s| {
                s.seek_topic(3, 19);
                s.clock_ms = end_ms();
                s.finish();
                s.audio.seek(163_000, 0.0, s.clock_ms);
            })
            .variant("Personal notes", |s| {
                s.seek_topic(3, 7);
                s.personal_notes.append(
                    SECTIONS[0].id,
                    "Ask Maya to review the first-room tutorial before Friday.",
                    54_000,
                    1_800_000_000_000,
                );
                s.personal_notes.append(
                    SECTIONS[1].id,
                    "Run recovery on the Deck too, before calling this done.",
                    196_000,
                    1_800_000_020_000,
                );
                s.personal_notes.append(
                    SECTIONS[3].id,
                    "Confirm the trailer owner before sending dates.",
                    s.clock_ms,
                    1_800_000_050_000,
                );
            })
            .poll(|s, now, tx| {
                let capture_changed = s.tick_capture(now);
                let repaint = std::mem::take(&mut s.follow_repaint);
                let changed =
                    s.audio.tick(now, s.media_duration_ms()) || capture_changed || repaint;
                if s.audio.playing() || (s.recording && s.capture_anchor.is_some()) {
                    tx.wake_after(std::time::Duration::from_millis(16));
                } else {
                    s.playback = None;
                }
                // Progress has its own unsmoothed geometry; don't settle other
                // motion (such as live credits) on each playback tick.
                changed
            })
            .stage(Stage::Center)
            .side(side)
            .trigger('p', "Play conversation", |s, play| replay(s, play, 1.0))
            .trigger('s', "Play slowly", |s, play| replay(s, play, 2.0))
            .trigger('x', "Hold this moment", |s, play| {
                play.clear();
                s.replaying = false;
                s.motion_held = true;
                s.audio.pause(play.now(), s.clock_ms);
                s.capture_anchor = None;
                s.playback = None;
                play.instant();
            }),
    )
}

fn replay(s: &mut Fixture, play: &mut Play<'_, Fixture>, speed: f64) {
    play.clear();
    s.reset();
    s.capture_anchor = Some((play.now(), 0, MS_PER_SECOND / speed));
    play.animated();
    let generation = s.generation;
    for (index, section) in SECTIONS.iter().enumerate() {
        let at = TRANSCRIPT[section.first_line].start_ms as f64 / MS_PER_SECOND * speed;
        play.after(at, move |s, play| {
            if s.generation != generation || !s.recording {
                return;
            }
            let is_new = index > s.index;
            let following = s.follows_live();
            s.index = index;
            s.line = SECTIONS[index].first_line;
            s.words = 0;
            s.clock_ms = TRANSCRIPT[s.line].start_ms;
            play.animated();
            if following {
                s.unseen_sections = 0;
                play.scroll_into_view(format!("recording-section-{index}"));
            } else if is_new {
                s.unseen_sections += 1;
            }
        });
    }
    for (line_index, line) in TRANSCRIPT.iter().enumerate() {
        let count = line.text.split_whitespace().count();
        for word in 1..=count {
            let timestamp =
                line.start_ms + (line.end_ms - line.start_ms) * word as u64 / count as u64;
            play.after(timestamp as f64 / MS_PER_SECOND * speed, move |s, play| {
                if s.generation != generation || !s.recording {
                    return;
                }
                s.line = line_index;
                s.words = word;
                s.clock_ms = timestamp;
                play.animated();
            });
        }
    }
    play.after(duration() * speed, move |s, play| {
        if s.generation != generation {
            return;
        }
        s.clock_ms = end_ms();
        s.finish();
        play.animated();
    });
}

fn view(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = ResolvedTheme::get(s.theme, cx.system_dark());
    let reduced = s.reduced_motion || s.motion_held || cx.is_reduced_motion();
    cx.foreground(t.colors.text);
    cx.reduced_motion(reduced);
    let wide = rune::memo::layout_size("recording-card-study").is_some_and(|[w, _]| w >= 920.0);
    let mut sections = col()
        .key("recording-note-sections")
        .w_full()
        .min_w(0.0)
        .gap(14.0)
        .motion(LAYOUT_MOTION)
        .growth(GrowthSpec {
            spring: LAYOUT_MOTION,
            edge: rune::growth::edge::NO_MASK,
        });
    for index in 0..=s.index {
        let card = if index < s.index || s.phase == Phase::Ready {
            // Settled sections don't rebuild as transcript words or the player
            // clock advance. Include every input they actually display.
            let version = (
                s.theme.appearance as u8,
                s.theme.variant as u8,
                s.theme.accent as u8,
                s.recording,
                reduced,
                s.note_target() == index,
                s.section_expanded(index),
                s.evidence.filter(|(section, _)| *section == index),
                SECTIONS[index]
                    .notes
                    .iter()
                    .map(|n| note_ready(n, s.clock_ms))
                    .collect::<Vec<_>>(),
            );
            rune::memo(format!("recording-section-{index}"), version, || {
                section(s, index, t, reduced)
            })
        } else {
            section(s, index, t, reduced)
        };
        let margin = composer::margin(s, index, t);
        let mut section_row = row()
            .key(format!("recording-section-row-{index}"))
            .w_full()
            .min_w(0.0)
            .gap(24.0)
            .items_start()
            .fold_glide(CONTROL_MOTION)
            .fold_feather(0.0)
            .on_background_press(move |s: &mut Fixture| s.select_note_section(index));
        if wide {
            section_row = section_row
                .child(card.w(0.0).grow(1.0).max_w(600.0))
                .child(margin.w(248.0));
        } else {
            section_row = section_row.child(
                col().w_full().min_w(0.0).gap(12.0).child(card).children(
                    s.personal_notes
                        .notes()
                        .iter()
                        .any(|n| n.section_id == SECTIONS[index].id)
                        .then(|| margin.pl(24.0)),
                ),
            );
        }
        sections = sections.child(section_row);
    }
    let max_width = if wide { 872.0 } else { 600.0 };
    let mut hero_row = row()
        .w_full()
        .min_w(0.0)
        .gap(24.0)
        .child(hero(s, t, reduced).w(0.0).grow(1.0).max_w(600.0));
    if wide {
        hero_row = hero_row.child(el().w(248.0));
    }
    hero_row = hero_row.sticky_top_showing(94.0);
    col()
        .key("recording-card-study")
        .motion(LAYOUT_MOTION)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.colors.page)
        .child(
            col()
                .key("recording-section-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_anchor()
                .on_pointer_down_capture(|s: &mut Fixture, _, _| {
                    // Reading, manipulating the scrollbar, and interacting with
                    // earlier content all put browsing under the user's control.
                    s.browsing_history = true;
                })
                .on_key(|s: &mut Fixture, event, tx| {
                    if matches!(event.key, rune::Key::PageUp | rune::Key::Home) {
                        s.browsing_history = true;
                        s.follow_repaint = true;
                        tx.wake_after(std::time::Duration::ZERO);
                    }
                    false
                })
                .on_wheel(|s: &mut Fixture, event, tx| {
                    if event.dy.abs() > 0.1 && !s.browsing_history {
                        s.browsing_history = true;
                        s.follow_repaint = true;
                        tx.wake_after(std::time::Duration::ZERO);
                    }
                    false // Keep Rune's native scrolling and momentum.
                })
                .child(
                    row().w_full().justify_center().padding(24.0).child(
                        col()
                            .key("recording-card-column")
                            .w_full()
                            .max_w(max_width)
                            .min_w(0.0)
                            .gap(18.0)
                            .child(hero_row)
                            .child(sections),
                    ),
                ),
        )
        .child(composer::bar(s, t, wide))
}

fn hero(s: &Fixture, t: &ResolvedTheme, reduced: bool) -> El {
    let compact = rune::memo::layout_size("recording-hero").is_some_and(|[w, _]| w < 420.0);
    let ink = rune::color::hex("#f5f3ee").unwrap();
    let faint = rune::color::hex("#aeb7b3").unwrap();
    let base = rune::color::hex("#202825").unwrap();
    let position = s.audio.position_ms();
    let progress = (position as f64 / s.media_duration_ms().max(1) as f64).clamp(0.0, 1.0) as f32;
    let mut top = row()
        .w_full()
        .h(22.0)
        .gap(7.0)
        .center_y()
        .child(
            el().size(5.0, 5.0)
                .radius(2.5)
                .fill(if s.recording {
                    rune::color::hex("#e78c81").unwrap()
                } else {
                    faint.alpha(0.7)
                })
                .a11y_hidden(),
        )
        .child(
            text(if s.recording {
                "Recording"
            } else {
                "Saved recording"
            })
            .font(TextStyle::new(12.0, 500.0).lh(16.0))
            .color(ink),
        )
        .child(el().grow(1.0));
    if !s.recording {
        top = top.child(
            row()
                .key("recording-card-rate")
                .role("button")
                .label("Change playback speed")
                .help("Playback speed")
                .a11y_value(format!("{} times", s.audio.rate()))
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .h(26.0)
                .px(8.0)
                .radius(6.0)
                .fill(ink.alpha(0.06))
                .hover(ink.alpha(0.12))
                .press(ink.alpha(0.18))
                .token_motion(CONTROL_MOTION)
                .focus_ring(2.0, 2.0, ink.alpha(0.8))
                .on_press_tx(|s: &mut Fixture, tx| {
                    s.audio.cycle_rate(tx.clock(), s.media_duration_ms());
                    tx.instant();
                })
                .child(
                    text(format!("{}×", s.audio.rate()))
                        .font(TextStyle::new(11.0, 500.0).lh(15.0).features("'tnum' 1"))
                        .color(faint),
                ),
        );
    } else {
        top = top.child(
            text("Microphone + Mac audio")
                .font(t.type_.caption)
                .color(faint),
        );
    }
    let transport = row()
        .key(if s.recording {
            "recording-card-stop"
        } else {
            "recording-card-play"
        })
        .role("button")
        .label(if s.recording {
            "Stop recording"
        } else if s.audio.playing() {
            "Pause sample recording"
        } else {
            "Play sample recording"
        })
        .help(if s.recording {
            "Stop recording"
        } else if s.audio.playing() {
            "Pause"
        } else {
            "Play"
        })
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .size(42.0, 42.0)
        .radius(21.0)
        .fill(ink)
        .hover(ink.alpha(0.9))
        .press(ink.alpha(0.8))
        .press_scale(0.96)
        .token_motion(CONTROL_MOTION)
        .focus_ring(2.0, 3.0, ink.alpha(0.8))
        .center()
        .on_press_tx(|s: &mut Fixture, tx| {
            if s.recording {
                s.finish();
            } else {
                s.toggle_audio(tx.clock());
                tx.wake_after(std::time::Duration::from_millis(16));
            }
            tx.instant();
        })
        .child(if s.recording {
            el().size(12.0, 12.0).radius(3.0).fill(base).a11y_hidden()
        } else {
            icon(if s.audio.playing() { &PAUSE } else { &PLAY }, 18.0)
                .color(base)
                .a11y_hidden()
        });
    // The waveform geometry is independent of transcript words and timer ticks.
    // Only crossing a bar boundary changes its played/unplayed tint.
    let played = if s.recording {
        72
    } else {
        (progress * 96.0).floor() as usize
    };
    let bars = rune::memo(
        "recording-wave-bars",
        (s.recording, reduced, compact, played),
        || {
            let mut bars = row()
                .key("recording-wave-bars")
                .w_full()
                .min_w(0.0)
                .h(48.0)
                .gap(if compact { 1.2 } else { 2.5 })
                .center_y()
                .a11y_hidden();
            for n in 0..96 {
                let envelope =
                    ((n as f32 * 0.37).sin().abs() * (n as f32 * 0.13).cos().abs()).max(0.05);
                let mut bar = el()
                    .key(format!("wave-{n}"))
                    .w(0.0)
                    .grow(1.0)
                    .h(3.0 + 35.0 * envelope)
                    .radius(1.25)
                    .fill(ink.alpha(if n < played { 0.72 } else { 0.20 }));
                if s.recording && !reduced {
                    bar = bar.looping(LoopSpec::opacity(
                        1.7 + (n % 5) as f64 * 0.15,
                        (n % 9) as f64 * 0.08,
                        0.55,
                        1.0,
                    ));
                }
                bars = bars.child(bar);
            }
            bars
        },
    );
    let mut waveform = col()
        .key("recording-card-wave")
        .w_full()
        .min_w(0.0)
        .h(48.0)
        .child(bars);
    if !s.recording {
        let width = rune::memo::layout_size("recording-card-wave").map_or(300.0, |[w, _]| w);
        waveform = waveform
            .role("slider")
            .label("Recording playback position")
            .a11y_value(format!(
                "{} of {}",
                clock(position),
                clock(s.media_duration_ms())
            ))
            .range_value(
                position as f64 / 1000.0,
                0.0,
                s.media_duration_ms() as f64 / 1000.0,
            )
            .range_step(5.0)
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .radius(4.0)
            .focus_ring(2.0, 3.0, ink.alpha(0.8))
            .on_drag(|s: &mut Fixture, drag, tx| {
                if drag.phase == rune::Phase::Down {
                    drag.data = s.audio.position_ms() as f32;
                    s.scrub_was_playing = s.audio.playing();
                    s.audio.pause(tx.clock(), s.media_duration_ms());
                }
                let position = if drag.cancelled() {
                    drag.data as u64
                } else {
                    (f64::from((drag.x / drag.w.max(1.0)).clamp(0.0, 1.0))
                        * s.media_duration_ms() as f64) as u64
                };
                s.audio.seek(position, tx.clock(), s.media_duration_ms());
                if drag.phase == rune::Phase::Up
                    && s.scrub_was_playing
                    && position < s.media_duration_ms()
                {
                    s.audio
                        .play_from(position, tx.clock(), s.media_duration_ms());
                    s.playback = Some(s.index);
                    tx.wake_after(std::time::Duration::from_millis(16));
                }
                tx.instant();
            })
            .on_step(|s: &mut Fixture, steps, tx| {
                s.skip_audio(f64::from(steps) * 5.0, tx.clock());
                tx.instant();
            })
            .on_step_limit(|s: &mut Fixture, end, tx| {
                s.audio.seek(
                    if end { s.media_duration_ms() } else { 0 },
                    tx.clock(),
                    s.media_duration_ms(),
                );
                tx.instant();
            })
            .child(
                el().key("recording-card-playhead")
                    .absolute((progress * (width - 1.0)).max(0.0), 2.0)
                    .size(1.0, 44.0)
                    .radius(0.5)
                    .fill(ink.alpha(0.85))
                    .motion(Spring::NONE)
                    .a11y_hidden(),
            );
    }
    let mut times = row()
        .w_full()
        .min_w(0.0)
        .h(24.0)
        .gap(8.0)
        .center_y()
        .child(
            text(clock(if s.recording {
                s.capture_position_ms()
            } else {
                position
            }))
            .key("recording-card-time")
            .font(t.type_.small.features("'tnum' 1"))
            .color(ink),
        )
        .child(el().grow(1.0));
    if s.recording {
        times = times.child(text("Live audio").font(t.type_.caption).color(faint));
    } else {
        times = times
            .child(skip_button("recording-card-back", "−15", -15.0, ink, faint))
            .child(skip_button(
                "recording-card-forward",
                "+15",
                15.0,
                ink,
                faint,
            ))
            .child(el().grow(1.0))
            .child(
                text(clock(s.media_duration_ms()))
                    .key("recording-card-duration")
                    .font(t.type_.small.features("'tnum' 1"))
                    .color(faint),
            );
    }
    col()
        .key("recording-hero")
        .role("group")
        .label("Lantern design call recording")
        .w_full()
        .min_w(0.0)
        .aspect_ratio(2.65)
        .min_h(if compact { 190.0 } else { 210.0 })
        .radius(18.0)
        .fill(base)
        .border(0.5, ink.alpha(0.07))
        .padding(18.0)
        .gap(if compact { 8.0 } else { 12.0 })
        .transition(Transition::none())
        .child(top)
        .child(
            text(&SEED.title)
                .key("recording-card-title")
                .font(HERO_TITLE)
                .color(ink)
                .truncate(),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .key("recording-card-transport")
                .w_full()
                .min_w(0.0)
                .gap(14.0)
                .center_y()
                .child(transport)
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(waveform)
                        .child(times),
                ),
        )
}

fn skip_button(
    key: &'static str,
    title: &'static str,
    seconds: f64,
    ink: Color,
    faint: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(if seconds < 0.0 {
            "Back 15 seconds"
        } else {
            "Forward 15 seconds"
        })
        .help(if seconds < 0.0 {
            "Back 15 seconds"
        } else {
            "Forward 15 seconds"
        })
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .h(24.0)
        .px(5.0)
        .radius(4.0)
        .hover(ink.alpha(0.10))
        .press(ink.alpha(0.18))
        .token_motion(CONTROL_MOTION)
        .focus_ring(2.0, 2.0, ink.alpha(0.8))
        .center()
        .on_press_tx(move |s: &mut Fixture, tx| {
            s.skip_audio(seconds, tx.clock());
            tx.instant();
        })
        .child(
            text(title)
                .font(TextStyle::new(10.0, 500.0).lh(14.0).features("'tnum' 1"))
                .color(faint),
        )
}

const CREDITS_HEIGHT: f32 = 112.0;
const CREDITS_FADE: f32 = 22.0;

fn credits(s: &Fixture, index: usize, t: &ResolvedTheme, reduced: bool) -> El {
    let viewport = col()
        .key(format!("transient-speech-{index}"))
        .w_full()
        .min_w(0.0)
        .h(CREDITS_HEIGHT)
        .min_h(CREDITS_HEIGHT)
        .max_h(CREDITS_HEIGHT)
        .inert()
        .a11y_hidden();
    if reduced {
        return viewport.center_y().child(
            text(s.snippet())
                .key("credits-still-text")
                .font(NOTE_TEXT)
                .color(transcript_ink(t))
                .max_lines(3),
        );
    }
    let mut stream = col()
        .key(format!("credits-stream-{index}"))
        .w_full()
        .min_w(0.0)
        .gap(0.0)
        .growth(GrowthSpec {
            edge: rune::growth::edge::NO_MASK,
            ..Default::default()
        })
        // Empty space lets the first words arrive through the lower edge too.
        .child(
            el().key("credits-lead-in")
                .h(CREDITS_HEIGHT)
                .transition(Transition::none()),
        );
    // Keep this section's layout extent stable until it resolves. Removing old
    // rows mid-stream shrinks the pinned scroll range and snaps surviving words.
    // The fixed, inert viewport clips them away; the whole stream is discarded
    // when the section becomes a note, so earlier sections are never retained.
    for line_index in SECTIONS[index].first_line..=s.line {
        let line = &TRANSCRIPT[line_index];
        let phrase = if line_index == s.line {
            line.text
                .split_whitespace()
                .take(s.words)
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            line.text.clone()
        };
        if phrase.is_empty() {
            continue;
        }
        stream = stream.child(
            col()
                .key(format!("credit-line-{line_index}"))
                .w_full()
                .min_w(0.0)
                // Include turn spacing in the animated row height. A stack gap
                // appears at full size on insertion and kicks the pinned scroll.
                .pt(12.0)
                .streaming(line_index == s.line)
                .transition(Transition::none())
                .child(
                    text(phrase)
                        .key(format!("credit-words-{line_index}"))
                        .font(NOTE_TEXT)
                        .color(transcript_ink(t))
                        .wrap(),
                ),
        );
    }
    viewport
        .scroll(ScrollSpec { stick_bottom: true })
        // Always-on masks: the bottom edge also feathers while following the stream.
        .clip_fade(0.0, CREDITS_FADE, 0.0, CREDITS_FADE)
        .child(stream.pb(CREDITS_FADE + 4.0))
}

fn section(s: &Fixture, index: usize, t: &ResolvedTheme, reduced: bool) -> El {
    let data = &SECTIONS[index];
    let settled = index < s.index || s.phase == Phase::Ready;
    let compact = rune::memo::layout_size(&format!("recording-section-{index}"))
        .is_some_and(|[w, _]| w < 480.0);
    let mut body = col()
        .key(format!("recording-section-{index}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0);
    if settled {
        let expanded = s.section_expanded(index);
        let mut title = row()
            .key(format!("section-title-{index}"))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .role("button")
            .label(format!(
                "{} {}",
                if expanded { "Collapse" } else { "Expand" },
                data.title
            ))
            .expanded(expanded)
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .radius(4.0)
            .hover(t.colors.hover)
            .press(t.colors.pressed)
            .token_motion(CONTROL_MOTION)
            .focus_ring(2.0, 2.0, t.colors.focus)
            .on_press(move |s: &mut Fixture| {
                s.select_note_section(index);
                s.toggle_section(index);
            })
            .child(
                row().w(16.0).h(20.0).center().child(
                    icon(t.kit.glyph.chevron_down, 14.0)
                        .rotate(if expanded {
                            0.0
                        } else {
                            -std::f32::consts::FRAC_PI_2
                        })
                        .rotate_motion(CONTROL_MOTION)
                        .color(t.colors.muted)
                        .a11y_hidden(),
                ),
            )
            .child(
                text(&data.title)
                    .font(SECTION_TITLE)
                    .color(t.colors.heading)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
            );
        if !compact || !expanded {
            title = title.child(
                text(format!("{}–{}", data.start, data.end))
                    .key(format!("section-time-{index}"))
                    .font(t.type_.caption.features("'tnum' 1"))
                    .color(t.colors.muted),
            );
        }
        if expanded {
            title = title.child(
                IconButton::new(&SOURCE)
                    .variant(IconButtonVariant::Ghost)
                    .label(format!("Source for {}", data.title))
                    .help("View supporting transcript")
                    .disabled(!data.notes.iter().any(|note| note_ready(note, s.clock_ms)))
                    .on_press(move |s: &mut Fixture| {
                        s.evidence = if s.evidence.is_some_and(|(section, _)| section == index) {
                            None
                        } else {
                            Some((index, 0))
                        }
                    })
                    .build(&t.kit)
                    .key(format!("section-source-{index}")),
            );
        }
        body = body.child(title);
        if expanded {
            let mut detail = col()
                .key(format!("settled-note-{index}"))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .transition(if reduced {
                    Transition::none()
                } else {
                    Transition::opacity()
                });
            if compact {
                detail = detail.child(
                    text(format!("{}–{}", data.start, data.end))
                        .key(format!("section-time-{index}"))
                        .font(t.type_.caption.features("'tnum' 1"))
                        .color(t.colors.muted)
                        .pl(NOTE_RAIL),
                );
            }
            for (n, note) in data
                .notes
                .iter()
                .enumerate()
                .filter(|(_, note)| note_ready(note, s.clock_ms))
            {
                let color = kind_color(&note.kind, t);
                let label = match &note.owner {
                    Some(owner) => format!("{} · {owner}", note.kind),
                    None => note.kind.clone(),
                };
                let mut line = row()
                    .key(format!("note-{index}-{n}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_start()
                    .role("button")
                    .label(format!("{label}. {}. Show source", note.text))
                    .help(&label)
                    .focusable(true)
                    .cursor(rune::Cursor::Pointer)
                    .radius(4.0)
                    .hover(t.colors.hover)
                    .press(t.colors.pressed)
                    .token_motion(CONTROL_MOTION)
                    .focus_ring(2.0, 2.0, t.colors.focus)
                    .py(3.0)
                    .on_press(move |s: &mut Fixture| {
                        s.evidence = if s.evidence == Some((index, n)) {
                            None
                        } else {
                            Some((index, n))
                        }
                    })
                    .child(
                        row()
                            .w(16.0)
                            .h(20.0)
                            .center()
                            .child(el().size(5.0, 5.0).radius(2.5).fill(color).a11y_hidden()),
                    )
                    .child(
                        text(&note.text)
                            .key(format!("insight-{index}-{n}"))
                            .font(NOTE_TEXT)
                            .color(t.colors.text)
                            .wrap()
                            .selectable(true)
                            .grow(1.0)
                            .min_w(0.0),
                    );
                if let Some(owner) = &note.owner {
                    line = line.child(
                        text(owner)
                            .font(t.type_.caption)
                            .color(t.colors.muted)
                            .pt(3.0),
                    );
                }
                detail = detail.child(line);
            }

            if !data.notes.iter().any(|note| note_ready(note, s.clock_ms)) {
                detail = detail.child(
                    text("No completed notes in this section yet.")
                        .font(NOTE_TEXT)
                        .color(t.colors.muted)
                        .wrap(),
                );
            }
            if let Some((section_index, note_index)) = s.evidence
                && section_index == index
                && note_ready(&data.notes[note_index], s.clock_ms)
            {
                let note = &data.notes[note_index];
                let mut quotes = col()
                    .key(format!("section-evidence-{index}"))
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(10.0)
                    .radius(6.0)
                    .fill(t.colors.code_bg)
                    .child(
                        text("Supporting source")
                            .font(t.type_.caption_medium)
                            .color(t.colors.muted),
                    );
                for &line_index in &note.lines {
                    let line = &TRANSCRIPT[line_index];
                    quotes = quotes.child(
                        col()
                            .key(format!("evidence-line-{line_index}"))
                            .w_full()
                            .min_w(0.0)
                            .gap(4.0)
                            .child(
                                text(format!(
                                    "{} · {}",
                                    if line.source == "microphone" {
                                        "You"
                                    } else {
                                        "Them"
                                    },
                                    clock(line.start_ms)
                                ))
                                .font(t.type_.caption_medium)
                                .color(t.colors.muted),
                            )
                            .child(
                                text(&line.text)
                                    .font(NOTE_TEXT)
                                    .color(t.colors.text)
                                    .wrap()
                                    .selectable(true),
                            ),
                    );
                }
                detail = detail.child(
                    quotes.child(
                        Button::new(format!(
                            "Listen from {}",
                            clock(TRANSCRIPT[note.lines[0]].start_ms)
                        ))
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .disabled(s.recording)
                        .on_press_tx(move |s: &mut Fixture, tx| {
                            if s.recording {
                                return;
                            }
                            s.playback = Some(index);
                            s.audio.play_from(
                                TRANSCRIPT[SECTIONS[index].notes[note_index].lines[0]].start_ms,
                                tx.clock(),
                                s.media_duration_ms(),
                            );
                            tx.wake_after(std::time::Duration::from_millis(16));
                            tx.instant();
                        })
                        .build(&t.kit)
                        .key(format!("section-listen-{index}")),
                    ),
                );
            }
            body = body.child(detail);
        }
    } else {
        body = body
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(format!("{} — now", data.start))
                            .key(format!("section-time-{index}"))
                            .font(t.type_.small.features("'tnum' 1"))
                            .color(t.colors.muted)
                            .grow(1.0),
                    )
                    .child(activity(t, reduced)),
            )
            .child(
                col()
                    .key(format!("section-activity-{index}"))
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                row().w(16.0).h(20.0).center().child(
                                    icon(&rune_kit::glyphs::MIC, 14.0)
                                        .color(t.colors.muted)
                                        .a11y_hidden(),
                                ),
                            )
                            .child(
                                text("Live note")
                                    .font(SECTION_TITLE)
                                    .color(t.colors.heading)
                                    .grow(1.0),
                            )
                            .child(
                                text(format!(
                                    "{} · {}",
                                    if TRANSCRIPT[s.line].source == "microphone" {
                                        "You"
                                    } else {
                                        "Them"
                                    },
                                    clock(s.clock_ms)
                                ))
                                .key(format!("active-speaker-{index}"))
                                .font(t.type_.caption.features("'tnum' 1"))
                                .color(t.colors.muted),
                            ),
                    )
                    .child(credits(s, index, t, reduced).pl(NOTE_RAIL)),
            );
    }

    body.fold_glide(CONTROL_MOTION)
        .fold_feather(0.0)
        .px(18.0)
        .py(if settled && !s.section_expanded(index) {
            10.0
        } else {
            14.0
        })
        .radius(10.0)
        .fill(t.surface.panel)
        .border(
            0.5,
            if s.note_target() == index {
                t.colors.focus.alpha(0.55)
            } else {
                t.surface.border.alpha(0.55)
            },
        )
}

fn activity(t: &ResolvedTheme, reduced: bool) -> El {
    let mut dots = row().gap(3.0).center_y().a11y_hidden();
    for index in 0..3 {
        let mut dot = el().size(3.0, 3.0).radius(1.5).fill(t.colors.muted);
        if !reduced {
            dot = dot.looping(LoopSpec::opacity(1.4, index as f64 * 0.16, 0.25, 0.9));
        }
        dots = dots.child(dot);
    }
    row().gap(6.0).center_y().child(dots).child(
        text("Listening")
            .font(t.type_.caption_medium)
            .color(t.colors.muted),
    )
}

fn side(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = ResolvedTheme::get(s.theme, cx.system_dark());
    col().w_full().min_w(0.0).gap(12.0)
        .child(text("Recording card study").font(t.type_.label).color(t.colors.heading))
        .child(text("Play Hex’s nine-minute Lantern sample at 30× speed. Speech is temporary activity inside the forming section. It resolves into a note, then a new section begins.")
            .font(NOTE_TEXT).color(t.colors.text).wrap())
        .child(text("Add personal notes in the bottom composer. Click a section to target it; Back to live follows the forming section again. Each section keeps its own draft. Notes use the document margin style and retain media time plus creation time.")
            .font(t.type_.small).color(t.colors.muted).wrap())
        .child(text("79 transcript turns · 4 sections · 12 notes. Local fixture only; no microphone or model calls. Playback previews the timeline; this seed has no audio file.")
            .font(t.type_.caption).color(t.colors.muted).wrap())
        .child(text("Owner: playground_recording.rs").font(t.type_.caption).color(t.colors.muted).wrap())
}

#[cfg(test)]
#[path = "playground_recording_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "playground_recording_composer_tests.rs"]
mod composer_tests;

#[cfg(test)]
#[path = "playground_recording_lifecycle_tests.rs"]
mod lifecycle_tests;
