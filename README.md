# Savit Offline

Savit Offline is a native Mac app built with [Rune](https://github.com/anomalyco/rune). Keep what you find on the web, the files you work with, and the meetings you record in one searchable library on your Mac. No Savit account is required.

![Savit Offline in Dark Mode showing saved articles, transcripts, notes, and recordings in the Gallery](docs/screenshots/gallery-dark.png)

## What you can save and read

| Source | What Savit does |
| --- | --- |
| **Images** | Import or paste an image. Savit keeps the original and makes text it recognizes on your Mac searchable. |
| **Files** | Import Markdown, plain text, Word (`.docx`), and PowerPoint (`.pptx`). Read text files or preview Word and PowerPoint in the Reader. Text extraction runs locally. |
| **Web articles** | Extract the article into a searchable reading copy you can open offline. |
| **Web URLs** | Bookmark a page and keep its title, description, and preview image when the site provides them. |
| **X Articles** | Import public long-form articles from X and read them in the Reader. |
| **X Tweets** | Save an individual public tweet with its text and available author and media details. |
| **X Threads** | Import a public thread and read the captured posts in order. |
| **PDF files** | Keep the original PDF and search its extracted text. Savit reads embedded text and uses on-device OCR for scanned pages by default. |
| **YouTube** | Save a searchable transcript with a personal Supadata API key. |
| **Meeting recordings** | Record and keep audio on your Mac. Use an available on-device model or your own provider key for transcription and insights. |

## Gallery and Reader walkthrough

Open a saved link from the Gallery, zoom into an article, and hover over a link to see its preview. Drag the Reader minimap to move through the article, then zoom back out to the Gallery.

![Dark Mode walkthrough showing Gallery zoom navigation, a saved link with artwork, a hover preview, and the Reader minimap moving through an article](docs/screenshots/reader-walkthrough-dark.webp)

[Download the full-resolution recording (MP4, 13 seconds)](https://raw.githubusercontent.com/JSzesze/savit-offline/main/docs/screenshots/reader-walkthrough-dark.mp4)

## Long Form PDF Reader

Read a book or report as one continuous, reflowable document. Search the reading copy, jump to matching passages, and open the original PDF to see its page layout.

Organize sources into workspaces and attach notes to highlights as you read.

![The Savit Offline Reader in Dark Mode with a highlighted passage and an attached note in the Notebook](docs/screenshots/reader-dark.png)

The screenshots and walkthrough show a sample local library. The Webb image is credited to NASA, ESA, CSA, and STScI. [Image credits](https://science.nasa.gov/asset/webb/pillars-of-creation-nircam-image/)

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
