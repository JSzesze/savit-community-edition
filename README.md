# Savit Offline

Savit Offline is the open-source Mac edition of Savit, our web and mobile app for saving articles, documents, and meeting recordings in one searchable library. It’s built with [Rune](https://github.com/anomalyco/rune) for power users and tinkerers who want to keep their library on their Mac. Highlight passages, add notes in the Reader, and find and revisit saved content offline. On supported Macs, on-device models can transcribe meetings and generate insights. No Savit account is required.

We open-sourced the standalone Mac app first because publishing the full web and mobile codebase would require separating account management and cloud services from the rest of the app.

![Savit Offline in Dark Mode showing saved articles, transcripts, notes, and recordings in the Gallery](docs/screenshots/gallery-dark.png)

## What you can save and read

| Source | What Savit does |
| --- | --- |
| **Images** | Import or paste an image. Savit keeps the original and makes text it recognizes on your Mac searchable. |
| **Files** | Import Markdown, plain text, Word (`.docx`), and PowerPoint (`.pptx`). Read text files or preview Word and PowerPoint in the Reader. Text extraction runs locally. |
| **Web articles** | Import a readable copy with Repruv. The extracted text stays searchable offline. |
| **Web URLs** | Use **Save link** to bookmark a page. Savit keeps the title, description, and preview image it can fetch from the site. |
| **X Articles** | Import public long-form articles from X and read them in the Reader. |
| **X Tweets** | Save an individual public tweet with its text and available author and media details. |
| **X Threads** | Import a public thread and read the captured posts in order. |
| **PDF files** | Keep the original PDF and search its extracted text. Savit reads embedded text and uses on-device OCR for scanned pages by default. |
| **YouTube** | Save a searchable transcript with a personal Supadata API key. |
| **Meeting recordings** | Record your microphone and Mac audio with permission. Transcribe recordings and generate insights with supported on-device models or your own API keys. |

## Gallery and Reader walkthrough

Open a saved link from the Gallery, zoom into an article, and hover over a link to see its preview. Drag the Reader minimap to move through the article, then zoom back out to the Gallery.

![Dark Mode walkthrough showing Gallery zoom navigation, a saved link with artwork, a hover preview, and the Reader minimap moving through an article](docs/screenshots/reader-walkthrough-dark.webp)

[Download the full-resolution recording (MP4, 13 seconds)](https://raw.githubusercontent.com/JSzesze/savit-offline/main/docs/screenshots/reader-walkthrough-dark.mp4)

## Long Form PDF Reader

Read the text Savit extracts from a book or report as one continuous, reflowable document. Search the reading copy, jump to matching passages, and open the original PDF to see its page layout. If some pages have no searchable text, the Reader shows the extraction coverage.

Organize sources into workspaces and attach notes to highlights as you read.

![The Savit Offline Reader in Dark Mode with a highlighted passage and an attached note in the Notebook](docs/screenshots/reader-dark.png)

The screenshots and walkthrough show a sample local library. The Webb image is credited to NASA, ESA, CSA, and STScI. [Image credits](https://science.nasa.gov/asset/webb/pillars-of-creation-nircam-image/)

## Local processing and provider keys

Your library lives **On This Mac**. Saved text and originals from local file imports remain available offline. Opening a website or playing a YouTube video needs internet access, as do new web imports, provider requests, and model downloads.

- **Link imports.** Savit sends article and public X URLs to [Repruv](https://github.com/JSzesze/repruv), an MIT-licensed Markdown extractor. YouTube transcript imports use your API key from the [Supadata dashboard](https://dash.supadata.ai/). Supadata offers a [free plan](https://supadata.ai/pricing).
- **PDF imports.** Savit uses PDFKit and Apple Vision by default. Enabling Mistral OCR in Settings sends imported PDFs directly to Mistral with your key.
- **Meeting processing.** Apple Speech and Apple Intelligence require macOS 26 or later and support on your Mac. Fluid Speech Pro is an optional download for transcribing saved recordings on supported Apple silicon Macs. With your own keys, Soniox receives audio for transcription and Mistral receives transcript excerpts for insights. Live insights have their own switch and provider choices in Settings.

Enter provider keys in Settings. Savit Offline stores them in the macOS Keychain and sends requests directly to the selected provider.

## Build from source

Install the Xcode command-line tools and [rustup](https://rustup.rs/). The first build downloads dependencies using the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml). Building the Apple Speech and Apple Intelligence features requires the macOS 26 SDK or later.

```sh
bash scripts/build-macos.sh
open "target/Savit Offline.app"
```

For development details, see the [Reader minimap sample](fixtures/reader-minimap.md), [meeting recorder helper](native/meeting-recorder/README.md), [recording demo fixtures](fixtures/recording-card/README.md), and [vendored Rune notes](vendor/README.md).

## License

Savit Offline is released under the [MIT License](LICENSE). Third-party components are covered by their respective license notices.
