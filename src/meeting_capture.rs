//! Native capture is a long-lived helper, never a reader-view resource. Audio
//! checkpoints live beside the account's durable recording receipt, not in RAM.
use serde::Deserialize;
pub(crate) use crate::meeting_format::Turn as TranscriptTurn;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum CaptureEvent {
    Started {
        path: PathBuf,
        duration: f64,
        microphone: String,
        system_audio: String,
    },
    Progress {
        duration: f64,
        microphone: String,
        system_audio: String,
        mic_level: f64,
        system_level: f64,
    },
    Stopped {
        path: PathBuf,
        duration: f64,
        interrupted: bool,
    },
    Recovered {
        path: PathBuf,
        duration: f64,
    },
    Snapshot {
        path: PathBuf,
        start: f64,
        duration: f64,
    },
    Playback {
        position: f64,
        duration: f64,
        playing: bool,
        #[serde(default)]
        level: f64,
        #[serde(default)]
        seek_id: u64,
    },
    Transcript {
        text: String,
        turns: Vec<TranscriptTurn>,
        complete: bool,
    },
    TranscriptionError {
        message: String,
    },
    Insights {
        response: serde_json::Value,
    },
    ProcessingError {
        message: String,
    },
    LiveTurn {
        turn: TranscriptTurn,
    },
    LiveSpeechSnapshot {
        turns: Vec<TranscriptTurn>,
        #[serde(default)]
        sealed_turns: Option<usize>,
    },
    LiveSpeechFinished {
        turns: Vec<TranscriptTurn>,
    },
    Error {
        message: String,
    },
}

pub(crate) struct MeetingCapture {
    child: Child,
    input: Option<ChildStdin>,
    events: Arc<Mutex<VecDeque<CaptureEvent>>>,
}
impl MeetingCapture {
    pub fn spawn() -> Result<Self, String> {
        Self::spawn_at(&helper_path()?)
    }
    pub(crate) fn spawn_at(path: &Path) -> Result<Self, String> {
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| {
                "The meeting recorder could not start. Rebuild or reinstall Savit Offline."
                    .to_owned()
            })?;
        let input = child
            .stdin
            .take()
            .ok_or("The meeting recorder command pipe is unavailable.")?;
        let output = child
            .stdout
            .take()
            .ok_or("The meeting recorder status pipe is unavailable.")?;
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let output_events = events.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        // A transcript may be large, but a corrupt helper must
                        // not make an unlimited protocol frame a UI allocation.
                        if line.len() > 16 * 1024 * 1024 {
                            continue;
                        }
                        if let Ok(event) = serde_json::from_str::<CaptureEvent>(&line) {
                            enqueue(&output_events, event);
                        }
                    }
                }
            }
            enqueue(&output_events, CaptureEvent::Error { message:
                "The recording helper disconnected. Captured audio remains on disk and can be recovered.".into() });
        });
        Ok(Self {
            child,
            input: Some(input),
            events,
        })
    }
    fn send(&mut self, value: serde_json::Value) -> Result<(), String> {
        if self
            .child
            .try_wait()
            .map_err(|_| "Could not check the recording helper.")?
            .is_some()
        {
            return Err(
                "The recording helper stopped. Recover the saved recording before retrying.".into(),
            );
        }
        let input = self
            .input
            .as_mut()
            .ok_or("The recording helper is disconnected.")?;
        serde_json::to_writer(&mut *input, &value)
            .map_err(|_| "Could not send the recorder command.")?;
        input
            .write_all(b"\n")
            .and_then(|_| input.flush())
            .map_err(|_| "The recording helper is disconnected.".into())
    }
    pub fn start(&mut self, directory: &Path) -> Result<(), String> {
        self.send(serde_json::json!({"command":"start","directory":directory}))
    }
    pub fn stop(&mut self) -> Result<(), String> {
        self.send(serde_json::json!({"command":"stop"}))
    }
    pub fn recover(&mut self, directory: &Path) -> Result<(), String> {
        self.send(serde_json::json!({"command":"recover","directory":directory}))
    }
    pub fn play(&mut self, path: &Path, position: f64, seek_id: u64) -> Result<(), String> {
        self.send(serde_json::json!({"command":"play","path":path,"position":position.max(0.0),"seek_id":seek_id}))
    }
    pub fn pause(&mut self) -> Result<(), String> {
        self.send(serde_json::json!({"command":"pause"}))
    }
    pub fn seek(&mut self, position: f64, seek_id: u64) -> Result<(), String> {
        self.send(
            serde_json::json!({"command":"seek","position":position.max(0.0),"seek_id":seek_id}),
        )
    }
    /// The ephemeral provider key travels only over the private stdin pipe. It
    /// is never an argv item, environment setting, log or persisted preference.
    pub fn transcribe(&mut self, path: &Path, api_key: &str, model: &str) -> Result<(), String> {
        self.send(
            serde_json::json!({"command":"transcribe","path":path,"api_key":api_key,"model":model}),
        )
    }
    pub fn transcribe_saved(&mut self, path: &Path, api_key: &str) -> Result<(), String> {
        self.send(serde_json::json!({
            "command":"transcribe", "path":path, "api_key":api_key, "model":"stt-rt-v6", "checkpoint":false
        }))
    }
    pub fn transcribe_on_device(&mut self, path: &Path) -> Result<(), String> {
        self.send(serde_json::json!({"command":"local_speech", "path":path}))
    }
    pub fn start_live_speech(&mut self, path: &Path) -> Result<(), String> {
        self.send(serde_json::json!({"command":"local_live_speech", "path":path}))
    }
    pub fn start_live_soniox(&mut self, path: &Path, api_key: &str) -> Result<(), String> {
        self.send(serde_json::json!({
            "command":"transcribe", "path":path, "api_key":api_key, "model":"stt-rt-v6",
            "checkpoint":false, "follow_recording":true
        }))
    }
    pub fn finish_live_speech(&mut self) -> Result<(), String> {
        self.send(serde_json::json!({"command":"finish_live_speech"}))
    }
    pub fn transcribe_fluid(&mut self, path: &Path, model: &Path) -> Result<(), String> {
        self.send(serde_json::json!({"command":"transcribe_fluid", "path":path, "model":model}))
    }
    pub fn insights_on_device(&mut self, prompt: &str, instructions: &str) -> Result<(), String> {
        self.send(serde_json::json!({"command":"local_insights", "prompt":prompt, "instructions":instructions}))
    }
    pub fn drain(&self) -> Vec<CaptureEvent> {
        self.events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .drain(..)
            .collect()
    }
}

fn enqueue(events: &Mutex<VecDeque<CaptureEvent>>, event: CaptureEvent) {
    let mut events = events.lock().unwrap_or_else(|poison| poison.into_inner());
    // UI stalls must never block the helper's stdout or accumulate repeated
    // copies of an entire transcript. Terminal events remain in order.
    events.retain(|old| {
        !matches!(
            (&event, old),
            (CaptureEvent::Progress { .. }, CaptureEvent::Progress { .. })
                | (CaptureEvent::Playback { .. }, CaptureEvent::Playback { .. })
                | (CaptureEvent::LiveSpeechSnapshot { .. }, CaptureEvent::LiveSpeechSnapshot { .. })
                | (
                    CaptureEvent::Transcript {
                        complete: false,
                        ..
                    },
                    CaptureEvent::Transcript {
                        complete: false,
                        ..
                    }
                )
        )
    });
    if events.len() >= 256 {
        events.pop_front();
    }
    events.push_back(event);
}
impl Drop for MeetingCapture {
    fn drop(&mut self) {
        let _ = self.send(serde_json::json!({"command":"shutdown"}));
        self.input.take();
        // Shutdown finalizes WAV independently of network. Do not leave a live
        // microphone child behind when the app signs out or closes its service.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn helper_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("SAVIT_RECORDER_HELPER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err("SAVIT_RECORDER_HELPER does not point to a recorder executable.".into());
    }
    let executable =
        std::env::current_exe().map_err(|_| "Could not locate Savit's recording helper.")?;
    let mut candidates = Vec::new();
    if let Some(directory) = executable.parent() {
        candidates.push(directory.join("Savit Meeting Recorder"));
        candidates.push(directory.join("savit-meeting-recorder"));
        if directory.file_name().is_some_and(|name| name == "deps")
            && let Some(parent) = directory.parent()
        {
            candidates.push(parent.join("savit-meeting-recorder"));
        }
    }
    candidates.into_iter().find(|path| path.is_file()).ok_or_else(||
        "Meeting recording is not installed. Build with scripts/build-recorder.sh or reinstall Savit Offline.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_decodes_source_health_and_final_transcript() {
        let value: CaptureEvent = serde_json::from_value(serde_json::json!({
            "event":"progress","duration":3.2,"microphone":"Capturing","system_audio":"Unavailable · microphone only",
            "mic_level":0.2,"system_level":0.0
        })).unwrap();
        assert!(
            matches!(value,CaptureEvent::Progress { system_audio, .. } if system_audio.contains("Unavailable"))
        );
        let value: CaptureEvent = serde_json::from_value(serde_json::json!({
            "event":"transcript","text":"Hello","turns":[{"id":"turn-0","speaker":"1","start":0.0,"end":0.4,"text":"Hello"}],"complete":true
        })).unwrap();
        assert!(
            matches!(value,CaptureEvent::Transcript { complete:true, turns,.. } if turns.len()==1)
        );
    }
    #[test]
    fn stalled_ui_coalesces_progress_without_losing_stop() {
        let events = Mutex::new(VecDeque::new());
        for second in 0..1000 {
            enqueue(
                &events,
                CaptureEvent::Progress {
                    duration: second as f64,
                    microphone: "Capturing".into(),
                    system_audio: "Unavailable".into(),
                    mic_level: 0.2,
                    system_level: 0.0,
                },
            );
        }
        enqueue(
            &events,
            CaptureEvent::Stopped {
                path: "/private/audio.wav".into(),
                duration: 999.0,
                interrupted: false,
            },
        );
        let values = events.into_inner().unwrap();
        assert_eq!(values.len(), 2);
        assert!(matches!(values.back(), Some(CaptureEvent::Stopped { .. })));
    }
}
