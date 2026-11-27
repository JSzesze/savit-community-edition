//! Presentation state for meeting capture and review. No recorder or document writer lives here.
use rune::TextEdit;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MeetingPhase {
    #[default]
    Idle,
    Preparing,
    Recording,
    Stopping,
    Uploading,
    Transcribing,
    Ready,
    Interrupted,
    Failed,
}
impl MeetingPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Ready to record",
            Self::Preparing => "Preparing recording…",
            Self::Recording => "Recording",
            Self::Stopping => "Saving recording…",
            Self::Uploading => "Uploading saved audio…",
            Self::Transcribing => "Transcribing saved audio…",
            Self::Ready => "Recording saved",
            Self::Interrupted => "Recording interrupted · saved audio retained",
            Self::Failed => "Recording needs attention",
        }
    }
    /// Stop remains reachable during startup; the service retains that intent.
    pub fn can_stop(self) -> bool {
        matches!(self, Self::Preparing | Self::Recording)
    }
    pub fn capturing(self) -> bool {
        matches!(self, Self::Preparing | Self::Recording | Self::Stopping)
    }
    pub fn working(self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Stopping | Self::Uploading | Self::Transcribing
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SourceHealth {
    pub label: String,
    pub available: bool,
    pub level: f32,
}
impl Default for SourceHealth {
    fn default() -> Self {
        Self {
            label: "Not recording".into(),
            available: false,
            level: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MeetingEvidence {
    pub quote: String,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct MeetingPoint {
    pub id: String,
    pub text: String,
    pub kind: Option<String>,
    pub evidence: Vec<MeetingEvidence>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct MeetingSection {
    pub id: String,
    pub heading: String,
    pub start_seconds: Option<f64>,
    pub points: Vec<MeetingPoint>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct MeetingNote {
    pub title: String,
    pub sections: Vec<MeetingSection>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct TranscriptTurn {
    pub id: String,
    pub speaker: String,
    pub start_seconds: f64,
    pub text: String,
}

#[derive(Default)]
pub(crate) struct MeetingView {
    pub recorder_motion: crate::recorder_motion::RecorderMotion,
    pub phase: MeetingPhase,
    pub widget_dismissed: bool,
    pub document_id: Option<String>,
    pub title: String,
    pub destination: String,
    pub elapsed: f64,
    pub microphone: SourceHealth,
    pub system_audio: SourceHealth,
    pub error: Option<String>,
    /// A failed transcript provider must not be presented as failed audio capture.
    pub transcription_error: Option<String>,
    /// Presentation failure only; recording and transcription remain independent.
    pub overlay_error: Option<String>,
    pub playback_available: bool,
    pub playing: bool,
    pub playback_loading: bool,
    pub playback_position: f64,
    pub playback_seek_id: u64,
    pub playback_level: f32,
    pub duration: f64,
    pub notes_open: bool,
    pub show_live_insights: bool,
    /// The transcript archive is an explicit reading action, not the live workspace.
    pub show_transcript: bool,
    pub transcript: Vec<TranscriptTurn>,
    pub transcript_text: String,
    pub live_note: Option<MeetingNote>,
    pub final_note: Option<MeetingNote>,
    pub ai_working: bool,
    pub ai_error: Option<String>,
    pub ai_stale: bool,
    pub notes: TextEdit,
    pub saved_notes: String,
    pub notes_saving: bool,
    pub notes_error: Option<String>,
    pub collapsed_sections: HashSet<String>,
    pub expanded_sections: HashSet<String>,
    pub expanded_evidence: Option<String>,
}
impl MeetingView {
    /// The global control follows capture/work, not the lifetime of a saved
    /// recording. An acknowledged recovery notice stays out of the reader.
    pub fn global_widget_visible(&self) -> bool {
        match self.phase {
            MeetingPhase::Idle | MeetingPhase::Ready => false,
            MeetingPhase::Interrupted | MeetingPhase::Failed => !self.widget_dismissed,
            _ => true,
        }
    }

    /// Explicit review scenes only; never used to infer real recorder health.
    pub fn preview_scene(phase: MeetingPhase) -> Self {
        let live_note = MeetingNote {
            title: "Design sync".into(),
            sections: vec![MeetingSection {
                id: "capture".into(),
                heading: "Keep recording clear and reachable".into(),
                start_seconds: Some(12.0),
                points: vec![MeetingPoint {
                    id: "stop".into(),
                    text: "Keep Stop, elapsed time, and both audio sources visible while the meeting continues.".into(),
                    kind: Some("decision".into()),
                    evidence: vec![MeetingEvidence {
                        quote: "I should be able to stop recording without returning to the document.".into(),
                        start_seconds: Some(12.0),
                        end_seconds: Some(19.0),
                    }],
                }],
            }],
        };
        Self {
            phase,
            document_id: Some("meeting-preview".into()),
            title: "Design sync".into(),
            destination: "Work".into(),
            elapsed: 535.0,
            duration: 535.0,
            microphone: SourceHealth { label: "Capturing".into(), available: true, level: 0.3 },
            system_audio: SourceHealth { label: "Capturing".into(), available: true, level: 0.16 },
            playback_available: !phase.capturing(),
            transcript: vec![
                TranscriptTurn { id: "one".into(), speaker: "You".into(), start_seconds: 12.0,
                    text: "I should be able to stop recording without returning to the document.".into() },
                TranscriptTurn { id: "two".into(), speaker: "Them".into(), start_seconds: 19.0,
                    text: "We can keep a small recording indicator visible and put the full transcript in the reader.".into() },
            ],
            final_note: (phase == MeetingPhase::Ready).then(|| live_note.clone()),
            live_note: Some(live_note),
            notes: TextEdit::new("Ask about the follow-up review."),
            saved_notes: "Ask about the follow-up review.".into(),
            ..Default::default()
        }
    }

    pub fn final_insights(&self) -> bool {
        !self.phase.capturing()
            && !self.show_live_insights
            && (self.final_note.is_some() || self.live_note.is_none())
    }

    pub fn displayed_note(&self) -> Option<&MeetingNote> {
        if self.final_insights() {
            self.final_note.as_ref()
        } else {
            self.live_note.as_ref()
        }
    }

    /// Keep disclosure overrides scoped to the generated draft and stable section ID.
    pub fn section_key(&self, index: usize) -> String {
        let id = self.displayed_note()
            .and_then(|note| note.sections.get(index))
            .map(|section| section.id.as_str())
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| index.to_string());
        format!("{}-{id}", if self.final_insights() { "final" } else { "live" })
    }

    /// The provider does not publish a settled flag: a new section settles the
    /// preceding one. Audio capture ending settles the last section as well.
    pub fn active_section_index(&self) -> Option<usize> {
        if !self.phase.capturing() {
            return None;
        }
        self.displayed_note()?.sections.len().checked_sub(1)
    }

    /// Give each completed section room for the next two sections before folding.
    /// A reader's explicit disclosure choice always takes precedence.
    pub fn section_expanded(&self, index: usize) -> bool {
        let Some(note) = self.displayed_note() else { return false };
        if index >= note.sections.len() { return false; }
        let key = self.section_key(index);
        if self.collapsed_sections.contains(&key) { return false; }
        if self.expanded_sections.contains(&key) { return true; }
        let completed = note.sections.len() - usize::from(self.active_section_index().is_some());
        index.saturating_add(2) >= completed
    }

    /// Prefer cited evidence times, including overlapping overview sections.
    /// Older drafts without evidence ends fall back to the next section.
    pub fn section_span(&self, index: usize) -> Option<(f64, f64)> {
        let note = self.displayed_note()?;
        let section = note.sections.get(index)?;
        let start = section_start(section)?;
        let evidence_end = section.points.iter().flat_map(|point| &point.evidence)
            .filter_map(|evidence| evidence.end_seconds)
            .filter(|end| end.is_finite() && *end > start)
            .max_by(f64::total_cmp);
        let end = evidence_end.or_else(|| note.sections[index + 1..].iter()
            .filter_map(section_start)
            .find(|next| *next > start))
            .unwrap_or_else(|| {
                [self.duration, self.elapsed].into_iter()
                    .filter(|value| value.is_finite() && *value >= 0.0)
                    .fold(start, f64::max)
            });
        Some((start, end.max(start)))
    }

    pub fn notes_dirty(&self) -> bool {
        self.notes.text != self.saved_notes
    }
    pub fn display_title(&self) -> &str {
        if self.title.trim().is_empty() {
            "Meeting recording"
        } else {
            &self.title
        }
    }
    pub fn preview(&self) -> Option<&str> {
        self.live_note
            .as_ref()?
            .sections
            .iter()
            .flat_map(|s| &s.points)
            .find(|p| !p.text.trim().is_empty())
            .map(|p| p.text.as_str())
    }
}

fn section_start(section: &MeetingSection) -> Option<f64> {
    section.start_seconds
        .filter(|value| value.is_finite() && *value >= 0.0)
        .or_else(|| section.points.iter()
            .flat_map(|point| &point.evidence)
            .filter_map(|evidence| evidence.start_seconds)
            .filter(|value| value.is_finite() && *value >= 0.0)
            .min_by(f64::total_cmp))
}

pub(crate) fn clock(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0) as u64
    } else {
        0
    };
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Native capture health already includes the source name in several failure
/// messages; retain it without repeating the label in every presentation.
pub(crate) fn source_label(name: &str, status: &str) -> String {
    let status = status.trim();
    if status.to_lowercase().starts_with(&name.to_lowercase()) {
        status.to_owned()
    } else if status.is_empty() {
        format!("{name}: Checking…")
    } else {
        format!("{name}: {status}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section_view(phase: MeetingPhase) -> MeetingView {
        MeetingView {
            phase,
            elapsed: 90.0,
            live_note: Some(MeetingNote {
                sections: (0..5).map(|index| MeetingSection {
                    id: format!("section-{index}"),
                    heading: format!("Section {index}"),
                    start_seconds: Some(index as f64 * 15.0),
                    ..Default::default()
                }).collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn sections_breathe_for_two_completions_and_preserve_reader_disclosure_choices() {
        let mut view = section_view(MeetingPhase::Recording);
        assert_eq!(view.active_section_index(), Some(4));
        assert!(!view.section_expanded(0));
        assert!(!view.section_expanded(1));
        assert!(view.section_expanded(2));
        assert!(view.section_expanded(3));
        assert!(view.section_expanded(4));
        view.expanded_sections.insert(view.section_key(0));
        view.collapsed_sections.insert(view.section_key(3));
        assert!(view.section_expanded(0));
        assert!(!view.section_expanded(3));

        view.phase = MeetingPhase::Ready;
        assert_eq!(view.active_section_index(), None);
        assert!(!view.section_expanded(2));
        assert!(view.section_expanded(0));
        assert!(!view.section_expanded(3));
        assert!(view.section_expanded(4));
        assert!(!view.section_expanded(5));
    }

    #[test]
    fn a_new_section_keeps_prior_time_spans_stable_as_capture_continues() {
        let mut view = section_view(MeetingPhase::Recording);
        assert_eq!(view.section_span(1), Some((15.0, 30.0)));
        assert_eq!(view.section_span(4), Some((60.0, 90.0)));
        view.elapsed = 120.0;
        assert_eq!(view.section_span(1), Some((15.0, 30.0)));
        assert_eq!(view.section_span(4), Some((60.0, 120.0)));
        view.duration = 130.0;
        view.phase = MeetingPhase::Ready;
        assert_eq!(view.section_span(4), Some((60.0, 130.0)));
    }

    #[test]
    fn overlapping_summary_sections_use_their_cited_evidence_span() {
        let mut view = section_view(MeetingPhase::Ready);
        view.live_note.as_mut().unwrap().sections[0].points.push(MeetingPoint {
            evidence: vec![MeetingEvidence {start_seconds:Some(0.0), end_seconds:Some(80.0), ..Default::default()}],
            ..Default::default()
        });
        assert_eq!(view.section_span(0),Some((0.0,80.0)));
    }

    #[test]
    fn section_intervals_use_evidence_and_reject_invalid_provider_times() {
        let mut view = section_view(MeetingPhase::Recording);
        let sections = &mut view.live_note.as_mut().unwrap().sections;
        sections[1].start_seconds = Some(f64::NAN);
        sections[1].points.push(MeetingPoint {
            evidence: vec![
                MeetingEvidence { start_seconds: Some(-4.0), ..Default::default() },
                MeetingEvidence { start_seconds: Some(18.0), ..Default::default() },
                MeetingEvidence { start_seconds: Some(16.0), ..Default::default() },
            ],
            ..Default::default()
        });
        sections[2].start_seconds = Some(f64::INFINITY);
        assert_eq!(view.section_span(1), Some((16.0, 45.0)));
        assert_eq!(view.section_span(2), None);
        view.elapsed = f64::NAN;
        view.duration = -10.0;
        assert_eq!(view.section_span(4), Some((60.0, 60.0)));
        assert_eq!(view.section_span(5), None);
    }

    #[test]
    fn saved_summary_and_live_draft_have_independent_section_disclosure() {
        let mut view = section_view(MeetingPhase::Ready);
        assert_eq!(view.section_key(0), "live-section-0");
        view.final_note = view.live_note.clone();
        assert_eq!(view.section_key(0), "final-section-0");
        view.expanded_sections.insert("live-section-0".into());
        assert!(!view.section_expanded(0));
        view.show_live_insights = true;
        assert_eq!(view.section_key(0), "live-section-0");
        assert!(view.section_expanded(0));
        assert!(MeetingView::default().displayed_note().is_none());
    }

    #[test]
    fn startup_retains_a_stop_action_and_finishing_does_not_offer_another_start() {
        assert!(MeetingPhase::Preparing.can_stop());
        assert!(MeetingPhase::Recording.can_stop());
        assert!(!MeetingPhase::Stopping.can_stop());
        assert!(MeetingPhase::Stopping.capturing());
        assert!(!MeetingPhase::Transcribing.capturing());
    }
    #[test]
    fn time_handles_long_meetings_and_invalid_provider_values() {
        assert_eq!(clock(3601.0), "1:00:01");
        assert_eq!(clock(125.4), "2:05");
        assert_eq!(clock(f64::NAN), "0:00");
        assert_eq!(clock(-1.0), "0:00");
    }
    #[test]
    fn personal_draft_dirty_state_is_independent_of_ai_updates() {
        let mut view = MeetingView {
            notes: TextEdit::new("My observation"),
            saved_notes: "Old note".into(),
            ..Default::default()
        };
        view.live_note = Some(MeetingNote {
            title: "Generated title".into(),
            ..Default::default()
        });
        assert!(view.notes_dirty());
        assert_eq!(view.notes.text, "My observation");
    }

    #[test]
    fn source_health_preserves_named_warnings_without_duplicate_prefixes() {
        assert_eq!(
            source_label("Mac audio", "Mac audio unavailable · microphone only"),
            "Mac audio unavailable · microphone only"
        );
        assert_eq!(
            source_label("Microphone", "Capturing"),
            "Microphone: Capturing"
        );
        assert_eq!(
            source_label("Microphone", "Microphone stopped"),
            "Microphone stopped"
        );
    }
}
