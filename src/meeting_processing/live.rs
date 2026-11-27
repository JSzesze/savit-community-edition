//! Live analysis for local recordings. Capture, speech recognition, and
//! insight generation are independent so model work cannot stall the WAV.
use super::{
    Card, Engine, Model, Transcript, analyze_window, card_note, encode, read, read_key,
    save_transcript, windows,
};
use crate::{
    Cache, Event, State, Tx, Worker,
    meeting::write_private,
    meeting_capture::{CaptureEvent, MeetingCapture, TranscriptTurn},
    meeting_format::{Note, Notes, Version},
    meeting_view::MeetingNote,
    processing_keys::ProcessingKey,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

const DRAFT: &str = "live-insights.json";
const CARD_INTERVAL: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Speech {
    #[default]
    Apple,
    Soniox,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Providers {
    pub speech: Speech,
    pub insights: Engine,
}

impl Providers {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn status(self) -> &'static str {
        match (self.speech, self.insights) {
            (Speech::Apple, Engine::OnDevice) => {
                "Apple Speech and Apple Intelligence · On this Mac"
            }
            (Speech::Soniox, Engine::OnDevice) => "Soniox receives audio · Insights on this Mac",
            (Speech::Apple, Engine::Byok) => {
                "Transcribed on this Mac · Mistral receives transcript excerpts"
            }
            (Speech::Soniox, Engine::Byok) => {
                "Soniox receives audio · Mistral receives transcript excerpts"
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    #[serde(default)]
    pub(super) engine: Engine,
    pub(super) turns: Vec<TranscriptTurn>,
    pub(super) cards: Vec<Vec<Card>>,
    published: Option<Notes>,
}

impl Checkpoint {
    pub(super) fn published_note(&self) -> Note {
        self.published
            .as_ref()
            .and_then(|notes| notes.live_note.clone())
            .unwrap_or_else(|| card_note(self.cards.iter().flatten(), "chunk"))
    }
}

pub(super) fn checkpoint(directory: &Path) -> Option<Checkpoint> {
    read(directory, DRAFT)
}

pub(crate) fn read_note(directory: &Path) -> Option<MeetingNote> {
    let draft = checkpoint(directory)?;
    let note = draft.published_note();
    (!note.sections.is_empty()).then(|| note.reader_note(&draft.turns))
}

pub(crate) struct Session {
    stopped: Sender<bool>,
    pub providers: Providers,
}

pub(crate) enum Update {
    Draft(String, MeetingNote),
    Warning(String, String),
    Finished(String, Result<Option<String>, String>),
}

#[derive(Clone)]
struct Recording {
    id: String,
    directory: PathBuf,
    cache: Cache,
    worker: Worker,
    providers: Providers,
}

struct Batch {
    turns: Vec<TranscriptTurn>,
    cards: Vec<Vec<Card>>,
}

struct Analysis {
    send: Sender<Vec<TranscriptTurn>>,
    replies: Receiver<Result<Batch, String>>,
    cancelled: Arc<AtomicBool>,
}

impl Analysis {
    fn start(recording: Recording) -> Self {
        let (send, windows_in) = mpsc::channel::<Vec<TranscriptTurn>>();
        let (replies_out, replies) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let closed = cancelled.clone();
        std::thread::spawn(move || {
            let active = || !closed.load(Ordering::Relaxed) && recording.active();
            if !active() {
                return;
            }
            let mut model = match Model::start(recording.providers.insights) {
                Ok(model) => model,
                Err(error) => {
                    let _ = replies_out.send(Err(error));
                    return;
                }
            };
            for turns in windows_in {
                let mut respond = |prompt: &str| model.response(prompt, &active);
                let result = windows(&turns)
                    .iter()
                    .map(|window| analyze_window(window, &mut respond))
                    .collect::<Result<Vec<_>, _>>()
                    .map(|cards| Batch { turns, cards });
                if replies_out.send(result).is_err() || !active() {
                    break;
                }
            }
        });
        Self {
            send,
            replies,
            cancelled,
        }
    }
}

impl Drop for Analysis {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn receive_speech(event: CaptureEvent, turns: &mut Vec<TranscriptTurn>) -> Result<bool, String> {
    match event {
        CaptureEvent::LiveTurn { turn } => turns.push(turn),
        CaptureEvent::LiveSpeechFinished { turns: complete } => {
            *turns = complete;
            return Ok(true);
        }
        CaptureEvent::LiveSpeechSnapshot {
            turns: mut snapshot,
            sealed_turns,
        } => {
            // The final turn needs a successor or an explicit Soniox
            // endpoint before it is eligible as stable evidence.
            snapshot.truncate(sealed_turns.unwrap_or_else(|| snapshot.len().saturating_sub(1)));
            if snapshot.len() >= turns.len() {
                *turns = snapshot;
            }
        }
        CaptureEvent::Error { message }
        | CaptureEvent::ProcessingError { message }
        | CaptureEvent::TranscriptionError { message } => return Err(message),
        _ => {}
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(index: u32, text: &str) -> TranscriptTurn {
        TranscriptTurn {
            id: format!("turn-{index}"),
            speaker: "Speaker 1".into(),
            start: f64::from(index),
            end: f64::from(index + 1),
            text: text.into(),
        }
    }

    fn soniox(turns: Vec<TranscriptTurn>, complete: bool) -> CaptureEvent {
        if complete {
            CaptureEvent::LiveSpeechFinished { turns }
        } else {
            CaptureEvent::LiveSpeechSnapshot {
                turns,
                sealed_turns: None,
            }
        }
    }

    #[test]
    fn soniox_only_offers_sealed_turns_until_its_final_reply() {
        let mut received = Vec::new();
        let first = turn(0, "We agreed to ship Thursday.");
        let draft = turn(1, "Taylor will");
        let sealed = turn(1, "Taylor will send the release notes.");
        assert!(!receive_speech(soniox(vec![first.clone()], false), &mut received).unwrap());
        assert!(received.is_empty());
        assert!(
            !receive_speech(
                CaptureEvent::LiveSpeechSnapshot {
                    turns: vec![first.clone()],
                    sealed_turns: Some(1),
                },
                &mut received
            )
            .unwrap()
        );
        assert_eq!(received, vec![first.clone()]);
        assert!(!receive_speech(soniox(vec![first.clone(), draft], false), &mut received).unwrap());
        assert_eq!(received, vec![first.clone()]);
        assert!(
            !receive_speech(
                soniox(vec![first.clone(), sealed.clone()], false),
                &mut received
            )
            .unwrap()
        );
        assert_eq!(received, vec![first.clone()]);
        assert!(
            receive_speech(
                soniox(vec![first.clone(), sealed.clone()], true),
                &mut received
            )
            .unwrap()
        );
        assert_eq!(received, vec![first, sealed]);
    }

    #[test]
    fn live_speech_reports_provider_failures_without_returning_partial_audio_as_complete() {
        let mut received = vec![turn(0, "Existing transcript")];
        let error = receive_speech(
            CaptureEvent::TranscriptionError {
                message: "Key rejected".into(),
            },
            &mut received,
        );
        assert_eq!(error, Err("Key rejected".into()));
        assert_eq!(received.len(), 1);
    }
}

impl Recording {
    fn active(&self) -> bool {
        self.worker.active() && self.directory.is_dir() && !self.directory.is_symlink()
    }

    fn persist(&self, draft: &Checkpoint) -> Result<(), String> {
        let bytes = encode(draft)?;
        self.cache
            .access(&|| self.active(), |_| {
                write_private(&self.directory.join(DRAFT), &bytes)
            })
            .map_err(|error| error.message())?
            .ok_or("The recording is no longer available.".into())
    }

    fn run(&self, stopped: Receiver<bool>) -> Result<Option<String>, String> {
        let active = || self.active();
        let mut speech = MeetingCapture::spawn()?;
        let audio = self.directory.join("audio.wav");
        match self.providers.speech {
            Speech::Apple => speech.start_live_speech(&audio)?,
            Speech::Soniox => {
                speech.start_live_soniox(&audio, &read_key(ProcessingKey::Soniox)?)?
            }
        }
        let mut draft = Checkpoint {
            engine: self.providers.insights,
            ..Default::default()
        };
        let mut turns = Vec::new();
        let mut finalized = false;
        let mut deadline = None;
        let mut due = None;
        let mut analysis: Option<Analysis> = None;
        let mut pending = false;
        let mut markdown = None;
        let mut insights_available = true;
        while active() {
            match stopped.try_recv() {
                Ok(true) => {
                    speech.finish_live_speech()?;
                    deadline = Some(Instant::now() + Duration::from_secs(180));
                }
                Ok(false) => return Ok(None),
                Err(TryRecvError::Disconnected) if deadline.is_none() => return Ok(None),
                _ => {}
            }
            if !finalized {
                for event in speech.drain() {
                    if receive_speech(event, &mut turns)? {
                        if deadline.is_none() {
                            return Err("Live transcription ended before Stop. You can transcribe the saved recording.".into());
                        }
                        finalized = true;
                        if !turns.is_empty() {
                            let text = turns
                                .iter()
                                .map(|turn| turn.text.trim())
                                .collect::<Vec<_>>()
                                .join(" ");
                            let transcript = Transcript {
                                version: Version,
                                text,
                                turns: turns.clone(),
                                complete: true,
                            };
                            markdown = Some(save_transcript(
                                &self.cache,
                                &self.id,
                                &self.directory,
                                &transcript,
                                &active,
                            )?);
                        }
                        break;
                    }
                }
            }

            if pending && let Some(runner) = &analysis {
                let result = match runner.replies.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("Live insight generation stopped.".into()))
                    }
                    Err(TryRecvError::Empty) => None,
                };
                if let Some(result) = result {
                    pending = false;
                    let result = result.and_then(|batch| {
                        if turns.starts_with(&draft.turns)
                            && turns[draft.turns.len()..].starts_with(&batch.turns)
                        {
                            let previous = draft.published.take().and_then(|notes| notes.live_note);
                            draft.cards.extend(batch.cards);
                            draft.turns.extend(batch.turns);
                            let note = card_note(draft.cards.iter().flatten(), "chunk")
                                .reconcile(previous.as_ref());
                            let reader = note.reader_note(&draft.turns);
                            draft.published = Some(Notes {
                                version: Version,
                                live_note: Some(note),
                                final_note: None,
                            });
                            self.persist(&draft)?;
                            if !reader.sections.is_empty() {
                                self.worker
                                    .send(Event::LiveMeeting(Update::Draft(self.id.clone(), reader)));
                            }
                        }
                        Ok(())
                    });
                    if let Err(error) = result {
                        self.worker
                            .send(Event::LiveMeeting(Update::Warning(self.id.clone(), error)));
                        insights_available = false;
                    }
                }
            }
            if insights_available
                && !pending
                && turns.len() > draft.turns.len()
                && turns.starts_with(&draft.turns)
            {
                let due_at = *due.get_or_insert_with(|| Instant::now() + CARD_INTERVAL);
                if finalized || Instant::now() >= due_at {
                    due = None;
                    let runner = analysis.get_or_insert_with(|| Analysis::start(self.clone()));
                    // If model setup already failed, its reply contains the
                    // actual error. Poll it even if the request channel closed.
                    let _ = runner.send.send(turns[draft.turns.len()..].to_vec());
                    pending = true;
                }
            }
            if finalized {
                if !pending {
                    return Ok(markdown);
                }
            } else if deadline.is_some_and(|end| Instant::now() >= end) {
                return Err(
                    "Live transcription couldn’t finish. You can transcribe the saved recording."
                        .into(),
                );
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(markdown)
    }
}

impl State {
    pub(crate) fn start_local_live(&mut self, id: String, directory: PathBuf) {
        if self.demo
            || self.appearance.live_insights_off
            || self.meeting_processing.live.contains_key(&id)
        {
            return;
        }
        let providers = self.appearance.live_providers;
        if providers.speech == Speech::Apple
            && !crate::fluid_speech::macos_major().is_some_and(|major| major >= 26)
        {
            self.meeting.ai_error = Some("Apple Speech live transcription requires macOS 26. You can choose Soniox in Meeting processing.".into());
            return;
        }
        let Some(cache) = self.local_library.clone() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        self.meeting_processing.live.insert(
            id.clone(),
            Session {
                stopped: sender,
                providers,
            },
        );
        let recording = Recording {
            id,
            directory,
            cache,
            worker: self.worker(),
            providers,
        };
        std::thread::spawn(move || {
            let result = recording.run(receiver);
            recording.worker.send(Event::LiveMeeting(Update::Finished(
                recording.id.clone(),
                result,
            )));
        });
    }

    pub(crate) fn stop_local_live(&self, id: &str, saved: bool) {
        if let Some(session) = self.meeting_processing.live.get(id) {
            let _ = session.stopped.send(saved);
        }
    }

    pub(crate) fn local_live_received(&mut self, update: Update, tx: &mut Tx) {
        match update {
            Update::Draft(id, note) => {
                if self.meeting.document_id.as_ref() == Some(&id) {
                    self.meeting.live_note = Some(note);
                }
            }
            Update::Warning(id, error) => {
                if self.meeting.document_id.as_ref() == Some(&id) {
                    self.meeting.ai_error = Some(error);
                }
            }
            Update::Finished(id, result) => {
                self.meeting_processing.live.remove(&id);
                match result {
                    Ok(Some(markdown)) => {
                        self.source_received(
                            id.clone(),
                            format!("local-recording:{id}"),
                            markdown,
                            tx,
                        );
                        self.reload_local_meeting_processing(&id);
                    }
                    Err(error) if self.meeting.document_id.as_ref() == Some(&id) => {
                        self.meeting.ai_error = Some(error);
                    }
                    _ => {}
                }
            }
        }
    }
}
