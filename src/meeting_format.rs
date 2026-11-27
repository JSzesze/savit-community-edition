//! Published meeting results shared with Convex. Provider responses and
//! in-progress jobs use their own private formats.
use crate::meeting_view::{MeetingEvidence, MeetingNote, MeetingPoint, MeetingSection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub(crate) const FORMAT_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub(crate) struct Version;

impl TryFrom<u8> for Version {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        (value == FORMAT_VERSION)
            .then_some(Self)
            .ok_or("Unsupported meeting result format")
    }
}

impl From<Version> for u8 {
    fn from(_: Version) -> Self {
        FORMAT_VERSION
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Turn {
    pub id: String,
    pub speaker: String,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Transcript {
    // Older captures omitted this or carried a helper-specific version.
    #[serde(rename = "formatVersion", default)]
    pub version: Version,
    pub text: String,
    pub turns: Vec<Turn>,
    pub complete: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Note {
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Section {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub heading: String,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Paragraph {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub annotation: Option<Annotation>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Annotation {
    pub kind: String,
    pub why: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notes {
    #[serde(rename = "formatVersion", default)]
    pub version: Version,
    pub live_note: Option<Note>,
    pub final_note: Option<Note>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Analysis {
    #[serde(flatten)]
    pub notes: Notes,
    #[serde(default)]
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub complete: bool,
}

impl Section {
    fn evidence(&self) -> HashSet<&str> {
        self.paragraphs
            .iter()
            .flat_map(|paragraph| paragraph.source_ids.iter().map(String::as_str))
            .collect()
    }

    fn seed(&self) -> String {
        let mut ids = self.evidence().into_iter().collect::<Vec<_>>();
        // Match JavaScript's UTF-16 sort and charCodeAt in the hosted format.
        ids.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
        let input = serde_json::to_string(&ids).expect("serializing string evidence IDs");
        let hash = input.encode_utf16().fold(2166136261u32, |hash, code| {
            (hash ^ u32::from(code)).wrapping_mul(16777619)
        });
        format!("section-{hash:08x}")
    }
}

fn fresh_id(section: &Section, used: &mut HashSet<String>) -> String {
    let seed = section.seed();
    let mut id = seed.clone();
    let mut suffix = 2;
    while !used.insert(id.clone()) {
        id = format!("{seed}-{suffix}");
        suffix += 1;
    }
    id
}

impl Note {
    pub(crate) fn identify(mut self) -> Self {
        let mut used = HashSet::new();
        for section in &mut self.sections {
            let id = section
                .id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty() && used.insert((*id).to_owned()))
                .map(str::to_owned)
                .unwrap_or_else(|| fresh_id(section, &mut used));
            section.id = Some(id);
        }
        self
    }

    pub(crate) fn reconcile(mut self, previous: Option<&Self>) -> Self {
        let old = previous.cloned().unwrap_or_default().identify();
        let evidence = self
            .sections
            .iter()
            .map(Section::evidence)
            .collect::<Vec<_>>();
        let old_evidence = old
            .sections
            .iter()
            .map(Section::evidence)
            .collect::<Vec<_>>();
        let old_paragraphs = old
            .sections
            .iter()
            .map(|section| {
                section
                    .paragraphs
                    .iter()
                    .map(|paragraph| paragraph.id.as_str())
                    .collect::<HashSet<_>>()
            })
            .collect::<Vec<_>>();
        let mut matches = Vec::new();
        for (next, sources) in evidence.iter().enumerate() {
            for (prior, old_sources) in old_evidence.iter().enumerate() {
                let shared = sources.intersection(old_sources).count();
                if shared == 0 {
                    continue;
                }
                let union = sources.len() + old_sources.len() - shared;
                let same = self.sections[next]
                    .paragraphs
                    .iter()
                    .filter(|paragraph| old_paragraphs[prior].contains(paragraph.id.as_str()))
                    .count();
                matches.push((
                    next,
                    prior,
                    shared as f64 / union as f64 + same as f64 / 10_000.0,
                ));
            }
        }
        matches.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
        let mut assignments = vec![None; self.sections.len()];
        let mut claimed = HashSet::new();
        for (next, prior, _) in matches {
            if assignments[next].is_none() && claimed.insert(prior) {
                assignments[next] = old.sections[prior].id.clone();
            }
        }
        let mut used = old
            .sections
            .into_iter()
            .filter_map(|section| section.id)
            .collect();
        for (section, previous_id) in self.sections.iter_mut().zip(assignments) {
            section.id = Some(previous_id.unwrap_or_else(|| fresh_id(section, &mut used)));
        }
        self
    }

    pub(crate) fn reader_note(&self, turns: &[Turn]) -> MeetingNote {
        let sources = turns
            .iter()
            .map(|turn| (turn.id.as_str(), turn))
            .collect::<HashMap<_, _>>();
        MeetingNote {
            title: String::new(),
            sections: self
                .sections
                .iter()
                .map(|section| {
                    let points: Vec<_> = section
                        .paragraphs
                        .iter()
                        .map(|paragraph| {
                            let evidence = paragraph
                                .source_ids
                                .iter()
                                .filter_map(|id| sources.get(id.as_str()))
                                .map(|turn| MeetingEvidence {
                                    quote: turn.text.clone(),
                                    start_seconds: Some(turn.start),
                                    end_seconds: Some(turn.end),
                                })
                                .collect();
                            MeetingPoint {
                                id: paragraph.id.clone(),
                                text: paragraph.text.clone(),
                                kind: paragraph
                                    .annotation
                                    .as_ref()
                                    .map(|annotation| annotation.kind.clone())
                                    .or_else(|| paragraph.kind.clone()),
                                evidence,
                            }
                        })
                        .collect();
                    MeetingSection {
                        // Existing cached cloud notes used this ID before the
                        // server backfilled section identities.
                        id: section.id.clone().unwrap_or_else(|| {
                            format!(
                                "topic-{}",
                                points
                                    .first()
                                    .map(|point| point.id.as_str())
                                    .unwrap_or(&section.heading)
                            )
                        }),
                        heading: section.heading.clone(),
                        start_seconds: points
                            .iter()
                            .flat_map(|point| &point.evidence)
                            .filter_map(|item| item.start_seconds)
                            .filter(|time| time.is_finite() && *time >= 0.0)
                            .min_by(f64::total_cmp),
                        points,
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        transcript: Value,
        snapshot: Value,
        reordered: Note,
        reordered_ids: Vec<String>,
        merged: Note,
        merged_ids: Vec<String>,
        backfill: Note,
        backfill_ids: Vec<String>,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(include_str!("../fixtures/meetings/format-v1.json")).unwrap()
    }

    #[test]
    fn shared_format_round_trips_and_resolves_transcript_evidence() {
        let fixture = fixture();
        let schema: Value =
            serde_json::from_str(include_str!("../contracts/meeting/v1.schema.json"))
                .unwrap();
        assert_eq!(
            schema["$defs"]["transcript"]["properties"]["formatVersion"]["const"],
            FORMAT_VERSION
        );
        assert_eq!(
            schema["$defs"]["notes"]["properties"]["formatVersion"]["const"],
            FORMAT_VERSION
        );
        let transcript: Transcript = serde_json::from_value(fixture.transcript.clone()).unwrap();
        let analysis: Analysis = serde_json::from_value(fixture.snapshot.clone()).unwrap();
        assert_eq!(transcript.turns, analysis.turns);
        assert_eq!(transcript.complete, analysis.complete);
        assert_eq!(
            serde_json::to_value(&transcript).unwrap(),
            fixture.transcript
        );
        assert_eq!(serde_json::to_value(&analysis).unwrap(), fixture.snapshot);
        let reader = analysis
            .notes
            .live_note
            .unwrap()
            .reader_note(&analysis.turns);
        let section = &reader.sections[0];
        assert_eq!(section.id, "local-chunk-turn-1-decision-0");
        assert_eq!(section.start_seconds, Some(1.25));
        let point = &section.points[0];
        assert_eq!(point.kind.as_deref(), Some("decision"));
        assert_eq!(point.evidence[0].quote, "Ship Thursday.");
        assert_eq!(point.evidence[0].end_seconds, Some(3.5));
    }

    #[test]
    fn shared_revisions_preserve_legacy_ids_and_disambiguate_collisions() {
        let fixture = fixture();
        let snapshot: Analysis = serde_json::from_value(fixture.snapshot).unwrap();
        let previous = snapshot.notes.live_note.as_ref();
        let ids = |note: Note| {
            note.sections
                .into_iter()
                .map(|section| section.id.unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(fixture.reordered.reconcile(previous)),
            fixture.reordered_ids
        );
        assert_eq!(ids(fixture.merged.reconcile(previous)), fixture.merged_ids);
        assert_eq!(ids(fixture.backfill.identify()), fixture.backfill_ids);
    }

    #[test]
    fn unversioned_results_reopen_and_unknown_versions_are_rejected() {
        let fixture = fixture();
        let mut transcript = fixture.transcript;
        let mut snapshot = fixture.snapshot;
        transcript.as_object_mut().unwrap().remove("formatVersion");
        snapshot.as_object_mut().unwrap().remove("formatVersion");
        snapshot["liveNote"]["sections"][0]
            .as_object_mut()
            .unwrap()
            .remove("id");
        assert!(serde_json::from_value::<Transcript>(transcript.clone()).is_ok());
        let analysis: Analysis = serde_json::from_value(snapshot.clone()).unwrap();
        let note = analysis
            .notes
            .live_note
            .unwrap()
            .reader_note(&analysis.turns);
        assert_eq!(note.sections[0].id, "topic-p1");
        transcript["formatVersion"] = json!(2);
        snapshot["formatVersion"] = json!(2);
        assert!(serde_json::from_value::<Transcript>(transcript).is_err());
        assert!(serde_json::from_value::<Analysis>(snapshot).is_err());
    }
}
