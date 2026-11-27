# Savit Offline

Savit Offline is a native Mac app built with [Rune](https://github.com/anomalyco/rune). Save articles, documents, transcripts, and recordings in a searchable library on your Mac. No Savit account is required.

![Savit Offline in Dark Mode showing saved articles, transcripts, notes, and recordings in the Gallery](docs/screenshots/gallery-dark.png)

## What you can do

- **Save and read.** Save a link or import the article to read later. Open PDFs, Word documents, and PowerPoint presentations in the Reader and search their extracted text.
- **Organize and annotate.** Organize sources into workspaces, find passages in your library, and attach notes to highlights.
- **Record meetings.** Save meeting audio on your Mac. Use an available on-device model or your own provider key for transcription and insights.

![The Savit Offline Reader in Dark Mode with a highlighted passage and an attached note in the Notebook](docs/screenshots/reader-dark.png)

The screenshots show a sample local library. The Webb image is credited to NASA, ESA, CSA, and STScI. [Image credits](https://science.nasa.gov/asset/webb/pillars-of-creation-nircam-image/)

## Local processing and provider keys

Your saved library stays on your Mac and remains readable offline. Fetching new web content, downloading models, and using a provider need internet access.

- **Articles and public X posts** use [Repruv](https://github.com/JSzesze/repruv), an MIT-licensed Markdown extractor.
- **YouTube transcripts** use a personal API key from the [Supadata dashboard](https://dash.supadata.ai/). Supadata offers a [free plan](https://supadata.ai/pricing).
- **PDFs and meetings** can use on-device processing where available. Add a Mistral key for PDF OCR or meeting insights and a Soniox key for meeting transcription.

Enter provider keys in Settings. Savit Offline stores them in the macOS Keychain and sends requests directly to the selected provider.

## Build from source

With Xcode command-line tools and the Rust toolchain pinned in `rust-toolchain.toml`, run:

```sh
bash scripts/build-macos.sh
open "target/Savit Offline.app"
```
