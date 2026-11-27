//! Capability-driven content controls shared by every document.
use crate::{State, ai::AiView, theme::ResolvedTheme};
use rune::{El, el, row};
use rune_kit::SegmentedControl;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Content {
    Document,
    Insights,
    Transcript,
    Summary,
}
impl Content {
    fn label(self) -> &'static str {
        match self {
            Self::Document => "Document",
            Self::Insights => "Insights",
            Self::Transcript => "Transcript",
            Self::Summary => "Summary",
        }
    }
}

pub(super) fn has_insights(state: &State) -> bool {
    state.recording_document_selected()
        || (state.reader.selected.is_some()
            && state.reader.selected == state.meeting.document_id
            && state.meeting.displayed_note().is_some())
}

fn choices(state: &State) -> Vec<Content> {
    let Some(document) = state
        .library
        .documents
        .iter()
        .find(|d| Some(&d.id) == state.reader.selected.as_ref())
    else {
        return Vec::new();
    };
    let mut choices = Vec::new();
    let transcript = document.is_transcript();
    if has_insights(state) {
        choices.push(Content::Insights);
    } else if !transcript {
        choices.push(Content::Document);
    }
    let audio_only = state.is_local_library() && state.recording_document_selected();
    if (transcript && !audio_only)
        || (state.reader.selected == state.meeting.document_id
            && (!state.meeting.transcript.is_empty() || !state.meeting.transcript_text.is_empty()))
    {
        choices.push(Content::Transcript);
    }
    if !state.library.trash && !state.is_local_library()
        && (state.ai.can_summarize
            || state.ai.summary.is_some()
            || state.ai.summary_working()
            || transcript
            || state.reader.source.is_some()
            || state.ai.view == AiView::Summary)
    {
        choices.push(Content::Summary);
    }
    choices
}

pub(super) fn controls(state: &State, theme: &ResolvedTheme, actions: El) -> El {
    let choices = choices(state);
    let active = if state.ai.view == AiView::Summary {
        Content::Summary
    } else if (state.meeting.show_transcript || state.ai.show_cleaned)
        && choices.contains(&Content::Transcript)
    {
        Content::Transcript
    } else {
        choices.first().copied().unwrap_or(Content::Document)
    };
    let labels: Vec<_> = choices.iter().map(|c| c.label()).collect();
    let selected = choices.iter().position(|c| *c == active);
    row()
        .key("document-content-controls")
        .w_full()
        .min_w(0.0)
        .center_y()
        .flex_wrap()
        .gap(6.0)
        .children((choices.len() > 1).then(|| {
            SegmentedControl::new(&labels, selected)
                .label("Document content")
                .fit()
                .on_pick(move |s: &mut State, index, tx| {
                    let Some(choice) = choices.get(index) else {
                        return;
                    };
                    s.set_ai_view(
                        if *choice == Content::Summary {
                            AiView::Summary
                        } else {
                            AiView::Source
                        },
                        tx,
                    );
                    s.meeting.show_transcript = *choice == Content::Transcript;
                    if *choice == Content::Transcript && !s.recording_document_selected() {
                        s.open_transcript(tx);
                    }
                    tx.keep_on_screen("document-content-controls");
                    tx.instant();
                })
                .build(&theme.kit)
                .key("document-content-switch")
        }))
        .child(el().grow(1.0))
        .child(actions)
}
