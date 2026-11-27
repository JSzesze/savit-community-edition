# Savit Offline meeting recorder helper

Savit Offline owns the local library, recording destination, provider selection, and UI.
This helper handles microphone and Mac audio capture, PCM WAV checkpoints,
playback, and recording recovery. It also runs Apple Speech and Apple Intelligence
requests and can stream audio to Soniox. The app stores provider keys in the
macOS Keychain and passes the Soniox key to the helper for transcription.

Build with `bash scripts/build-recorder.sh`. The desktop bundle
places the result beside its main binary as `Savit Meeting Recorder`. The app's
Info.plist must include `NSMicrophoneUsageDescription` and
`NSScreenCaptureUsageDescription`. Real capture requires macOS 13 or later and
permission to use the microphone and record screen and system audio. If system
audio permission is denied, recording can continue with the microphone and the
helper reports which source is unavailable. Build with the macOS 26 SDK or later
to include Apple Speech and Apple Intelligence. Those commands require macOS 26
or later at runtime and a supported local model.

## JSON-lines protocol

Send one JSON object with a `command` field per stdin line. The helper emits
JSON objects with an `event` field on stdout. Keep command payloads out of logs
because `transcribe` includes the Soniox API key.

| Command | Fields | Result |
| --- | --- | --- |
| `start` | absolute `directory` | `started`, then `progress` with elapsed duration, source statuses and RMS levels |
| `stop` | none | `stopped` with finalized WAV path/duration/interrupted flag |
| `snapshot` | absolute child `path`, `from_seconds` | `snapshot` with playable WAV path/start/duration |
| `recover` | absolute `directory` | `recovered` using actual PCM bytes rather than a stale WAV header |
| `play` | `path`, optional `position` in seconds and `seek_id` | `playback` with position/duration/playing |
| `pause` | none | paused `playback` |
| `seek` | `position`, optional `seek_id` | updated `playback` |
| `transcribe` | WAV `path`, Soniox `api_key`, realtime `model`, optional `checkpoint` and `follow_recording` | `transcript` or `transcription_error` |
| `local_speech` | recorded audio `path` | `transcript` or `processing_error` |
| `local_live_speech` | active WAV `path` from the recording helper | `live_turn`, then `live_speech_finished` or `processing_error` |
| `finish_live_speech` | none | asks the active Apple Speech or Soniox stream to finish |
| `local_insights` | `prompt`, `instructions` | `insights` or `processing_error` |
| `shutdown` / stdin EOF | none | finalizes active WAV without waiting for Soniox, then exits |

`transcribe` tails a currently captured WAV or replays a saved WAV for recovery.
It uses the supplied model (`stt-rt-v6` currently), 16 kHz mono signed
16-bit PCM, speaker diarization and endpoint detection. `transcript.text`
includes provisional words for display; `transcript.turns` contains finalized
tokens only, suitable for evidence. Turns have `id`, `speaker`, `start`, `end`
(seconds), and `text`. `complete` becomes true only after Soniox's `finished`
response. Capture stop closes the local audio first; the WebSocket then drains
remaining PCM and sends an empty **text** frame, with a 60-second finalization
timeout. Network failure cannot stop local capture.

Recordings are 16 kHz mono PCM WAV files (`audio.wav`) with a 44-byte header,
checkpointed every second. `capture.json` tracks source identity and completion;
`transcript.json` atomically checkpoints finalized Soniox text when checkpointing is enabled. Recording files
are private (0600) inside the 0700 recording directory. A per-directory advisory
lock rejects simultaneous writers, and start never overwrites an existing WAV.
After a crash, recovery takes the lock, verifies the PCM header, discards any
incomplete trailing sample and finalizes the WAV length. Recovery does not
restart the microphone or make a provider request.

## Offline verification

```sh
bash scripts/build-recorder.sh
target/release/savit-meeting-recorder --self-test
python3 native/meeting-recorder/test-helper.py \
  target/release/savit-meeting-recorder
```

`--self-test --directory /absolute/new/directory` retains a one-second generated
tone WAV, snapshot and recovered journal for caller tests. `--synthetic` runs
the normal stdin protocol with generated audio and explicit Synthetic source
labels. The verification commands run without recording devices, permission prompts or provider requests.
The protocol smoke covers stop, snapshot, duplicate prevention, SIGKILL recovery,
EOF shutdown, playable WAV lengths and the finalized/provisional transcript
reducer. Real microphone and system audio, permission changes, sleep and wake,
and Soniox delivery require separate testing.

See the [Soniox WebSocket API](https://docs.soniox.com/api-reference/stt/websocket-api),
[authentication](https://docs.soniox.com/authentication/websocket-authentication),
and [models](https://docs.soniox.com/stt/models) documentation.
