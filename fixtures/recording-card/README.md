# Recording card demo fixtures

This scripted Lantern game-studio call is adapted from the [MIT-licensed Hex playground](https://github.com/anomalyco/hex/tree/64234cc2e5bb5a27df6501062b4ebc7a3647698d). The demo contains 79 utterances, four sections, and 12 notes.

- [Transcript](lantern-transcript.ndjson) copied unchanged from Hex’s `tests/fixtures/live-notes-replay.ndjson`.
- [Notes and evidence](lantern-notes.json) adapted from Hex’s `src/rune_ui/live_notes/script.rs`.

Replay shows the active utterance window and uses each note's transcript line indices to display its supporting excerpt.

The copyright and permission notice are in [LICENSE.hex](LICENSE.hex).

Each topic also has an explicit stable `id` for the recording playground’s
personal-note attachments. This ID is independent of its heading and first
transcript-line position, so changing display text or evidence boundaries does
not change attachment identity.
