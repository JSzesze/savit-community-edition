# Savit Offline

Savit Offline is a standalone macOS library built with Rune. It stores imported documents, workspaces, notes, highlights, and recordings on this Mac. The app opens straight into the library and requires no Savit sign-in.

Local files can be opened and searched without internet access. Fetching a web page, downloading a model, or using a provider requires an internet connection.

## Processing

| Job | Options |
| --- | --- |
| Saved links | Fetch metadata and artwork from the source site. |
| Article and public X imports | Extract through Repruv. |
| YouTube transcripts | Use a personal Supadata key. |
| PDFs | Extract text on-device or opt into Mistral OCR with a personal key. |
| Meetings | Record audio locally and choose an available on-device transcriber or Soniox. Generate insights with Apple Intelligence where available or with a personal Mistral key. |

Provider keys are entered in **Settings** and stored in the macOS Keychain under **Savit Offline Processing**. Provider features send the data needed for that job directly to the selected service.

## Build and run

Install Xcode command-line tools and the Rust toolchain pinned in `rust-toolchain.toml`. A first build may fetch the pinned Rune and Swift dependencies. Then run:

```sh
bash scripts/build-macos.sh
open "target/Savit Offline.app"
```

For development, run `SAVIT_BUILD_PROFILE=debug bash scripts/run.sh`. To run the Rust tests, use `cargo test --locked`.

Savit Offline uses the bundle identifier `now.savit.offline` and stores its library and preferences under `~/Library/Application Support/Savit Offline`. Set `SAVIT_OFFLINE_DATA_DIR` to use a separate temporary library for testing. Existing Savit Desktop libraries and Keychain entries have their own locations.
