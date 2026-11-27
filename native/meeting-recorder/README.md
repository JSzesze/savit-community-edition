# Savit meeting recorder helper

Savit Offline owns the local library, destination, provider selection, and UI.
This helper handles microphone and Mac-audio capture, PCM WAV checkpoints,
playback, and recording recovery. Its lifetime is independent of reader
views and floating widgets. It does not contain provider credentials or access
the document database.

Build with `bash scripts/build-recorder.sh`. The desktop bundle
places the result beside its main binary as `Savit Meeting Recorder`. The app's
Info.plist must include `NSMicrophoneUsageDescription` and
`NSScreenCaptureUsageDescription`. Real capture requires macOS 13 or later and
the user's microphone and Screen & System Audio Recording permission. A denied
Mac-audio source leaves microphone capture running with explicit degraded
health; it does not pretend both sides of a meeting are captured.

## JSON-lines protocol

Send one JSON object per stdin line. Replies are JSON objects with an `event`
field on stdout. Never print protocol commands: `transcribe` contains an
ephemeral credential. Keys are held only by the in-memory WebSocket request.

| Command | Fields | Result |
| --- | --- | --- |
| `start` | absolute `directory` | `started`, then `progress` with elapsed duration, source statuses and RMS levels |
| `stop` | none | `stopped` with finalized WAV path/duration/interrupted flag |
| `snapshot` | absolute child `path`, `from_seconds` | `snapshot` with playable WAV path/start/duration |
| `recover` | absolute `directory` | `recovered` using actual PCM bytes rather than a stale WAV header |
| `play` | `path`, `position` in seconds | `playback` with position/duration/playing |
| `pause` | none | paused `playback` |
| `seek` | `position` | updated `playback` |
| `transcribe` | recorded WAV `path`, temporary `api_key`, realtime `model` | `transcript` or `transcription_error` |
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
`transcript.json` atomically checkpoints finalized recognized text. All files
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
labels. Both modes avoid devices, permission prompts and provider requests.
The protocol smoke covers stop, snapshot, duplicate prevention, SIGKILL recovery,
EOF shutdown, playable WAV lengths and the finalized/provisional transcript
reducer. These tests do not establish real microphone, system audio, permission,
sleep/wake or Soniox delivery acceptance.

Protocol reference: [Soniox WebSocket API](https://docs.soniox.com/api-reference/stt/websocket-api),
[authentication](https://docs.soniox.com/authentication/websocket-authentication),
[models](https://docs.soniox.com/stt/models).
