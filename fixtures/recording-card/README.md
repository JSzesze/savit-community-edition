# Recording card seed

Adapted from the MIT-licensed Hex playground at commit `64234cc2e5bb5a27df6501062b4ebc7a3647698d`.

- Transcript: `tests/fixtures/live-notes-replay.ndjson` (copied unchanged).
- Topics, note text, owners and exact evidence indices: `src/rune_ui/live_notes/script.rs` (transformed into `lantern-notes.json`).
- 79 utterances, four sections and 12 notes from a canned Lantern game-studio call.

These are sample fixtures, not user recordings or generated provider output. Only the active utterance window is shown during replay. Source disclosure uses each note's explicit line indices, not an entire section transcript.

Copyright and MIT permission notice are retained in [LICENSE.hex](LICENSE.hex). Upstream: https://github.com/anomalyco/hex/tree/64234cc2e5bb5a27df6501062b4ebc7a3647698d .

Each topic also has an explicit stable `id` for the recording playground’s
personal-note attachments. This ID is independent of its heading and first
transcript-line position, so changing display text or evidence boundaries does
not change attachment identity.
