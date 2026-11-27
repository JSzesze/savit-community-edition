//! Transient speech inside the active note card. The saved transcript is never
//! rendered here: only turns belonging to this section take part in the stream.
use crate::{State, meeting_view::TranscriptTurn, theme::ResolvedTheme};
use rune::{El, GrowthSpec, ScrollSpec, TextStyle, Transition, col, el, text};

const HEIGHT: f32 = 112.0;
const FADE: f32 = 22.0;
const TYPE: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);

fn section_turns(state: &State, start: f64, end: Option<f64>) -> Vec<&TranscriptTurn> {
    let start = if start.is_finite() {
        start.max(0.0)
    } else {
        0.0
    };
    let end = end.filter(|end| end.is_finite() && *end > start);
    state
        .meeting
        .transcript
        .iter()
        .filter(|turn| {
            turn.start_seconds.is_finite()
                && turn.start_seconds >= start
                && end.is_none_or(|end| turn.start_seconds < end)
                && !turn.text.trim().is_empty()
        })
        .collect()
}

/// Rune's growth follower paces new words and moves them through permanently
/// feathered viewport edges. Keep this section's rows until handoff: pruning
/// earlier turns would shrink the scroll range and make surviving words jump.
/// `reduced` comes from the host Cx, so the static alternative follows macOS.
pub(super) fn credits(
    state: &State,
    theme: &ResolvedTheme,
    section_id: &str,
    start: f64,
    end: Option<f64>,
    reduced: bool,
) -> El {
    let turns = section_turns(state, start, end);
    let ink = theme.colors.muted;
    let viewport = col()
        .key(format!("meeting-speech-{section_id}"))
        .w_full()
        .min_w(0.0)
        .h(HEIGHT)
        .min_h(HEIGHT)
        .max_h(HEIGHT)
        .inert()
        .a11y_hidden();
    if turns.is_empty() {
        return viewport.center_y().child(
            text("Waiting for speech…")
                .key(format!("meeting-speech-waiting-{section_id}"))
                .font(TYPE)
                .color(ink),
        );
    }
    if reduced {
        // The newest words remain readable without scroll or reveal travel.
        let words = turns
            .iter()
            .flat_map(|turn| turn.text.split_whitespace())
            .collect::<Vec<_>>();
        let tail = words[words.len().saturating_sub(48)..].join(" ");
        return viewport.center_y().child(
            text(tail)
                .key(format!("meeting-speech-still-{section_id}"))
                .font(TYPE)
                .color(ink)
                .max_lines(3),
        );
    }
    let latest = turns.len() - 1;
    let mut stream = col()
        .key(format!("meeting-speech-stream-{section_id}"))
        .w_full()
        .min_w(0.0)
        .gap(0.0)
        .growth(GrowthSpec {
            edge: rune::growth::edge::NO_MASK,
            ..Default::default()
        })
        // The lead-in lets the first words enter through the lower edge too.
        .child(
            el().key(format!("meeting-speech-lead-{section_id}"))
                .h(HEIGHT)
                .transition(Transition::none()),
        );
    for (index, turn) in turns.iter().enumerate() {
        stream = stream.child(
            col()
                .key(format!("meeting-speech-turn-{section_id}-{}", turn.id))
                .w_full()
                .min_w(0.0)
                // Spacing must grow with its turn; a stack gap appears at full
                // height immediately and kicks the bottom-pinned follower.
                .pt(12.0)
                .streaming(index == latest)
                .transition(Transition::none())
                .child(
                    text(&turn.text)
                        .key(format!("meeting-speech-words-{section_id}-{}", turn.id))
                        .font(TYPE)
                        .color(ink)
                        .wrap(),
                ),
        );
    }
    viewport
        .scroll(ScrollSpec { stick_bottom: true })
        .clip_fade(0.0, FADE, 0.0, FADE)
        .child(stream.pb(FADE + 4.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    fn view(state: &State, cx: &mut Cx<State>) -> El {
        credits(
            state,
            ResolvedTheme::get(state.appearance.settings, cx.system_dark()),
            "current",
            0.0,
            None,
            cx.is_reduced_motion(),
        )
    }

    #[test]
    fn reduced_motion_uses_a_static_excerpt_in_the_same_fixed_viewport() {
        let mut state = State::default();
        state.meeting.transcript.push(TranscriptTurn {
            id: "one".into(),
            text: "Words arriving during this section.".into(),
            ..Default::default()
        });
        let mut runtime = Runtime::new(state, view, (400.0, 200.0), Env::new(false, 1.0));
        runtime.set_system_reduced_motion(true);
        runtime.frame(0.0);
        let elements = runtime.elements();
        let viewport = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("meeting-speech-current"))
            .unwrap();
        assert_eq!(viewport.rect[3], HEIGHT);
        assert!(viewport.inert && !viewport.focusable);
        assert!(
            elements
                .iter()
                .any(|el| el.key.as_deref() == Some("meeting-speech-still-current"))
        );
        assert!(
            !elements
                .iter()
                .any(|el| el.key.as_deref() == Some("meeting-speech-stream-current"))
        );
    }

    #[test]
    fn speech_is_scoped_to_the_requested_section_interval() {
        let mut state = State::default();
        state.meeting.transcript = [0.0, 10.0, 20.0, 30.0]
            .into_iter()
            .enumerate()
            .map(|(index, start_seconds)| TranscriptTurn {
                id: index.to_string(),
                start_seconds,
                text: format!("Turn {index}"),
                ..Default::default()
            })
            .collect();
        let ids = section_turns(&state, 10.0, Some(30.0))
            .iter()
            .map(|turn| turn.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["1", "2"]);
        assert_eq!(section_turns(&state, 30.0, None).len(), 1);
    }

    #[test]
    fn appending_speech_moves_existing_words_up_through_a_fixed_viewport() {
        let mut state = State::default();
        state.meeting.transcript.push(TranscriptTurn {
            id: "one".into(),
            text: "A few words arriving".into(),
            ..Default::default()
        });
        let mut runtime = Runtime::new(state, view, (400.0, 200.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
            rt.elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
        }
        let viewport = element(&runtime, "meeting-speech-current").rect;
        let initial = element(&runtime, "meeting-speech-turn-current-one");
        let mut previous_y = initial.rect[1];
        runtime.update(|state, tx| {
            state.meeting.transcript[0].text = "The conversation continues with enough words to wrap through several lines while the active note keeps listening and shaping this section. ".repeat(3);
            tx.animated();
        });
        for _ in 0..120 {
            runtime.frame(1.0 / 120.0);
            let row = element(&runtime, "meeting-speech-turn-current-one");
            assert_eq!(row.path, initial.path);
            assert!(
                row.rect[1] <= previous_y + 0.5,
                "credits reversed direction"
            );
            previous_y = row.rect[1];
            assert_eq!(element(&runtime, "meeting-speech-current").rect, viewport);
        }
        assert!(
            previous_y < initial.rect[1] - 10.0,
            "new words should carry earlier words upward"
        );
    }
}
