//! Production component stories. Only fresh, disposable demo states enter a stage.
use crate::{State, ai::AiView, theme::ResolvedTheme};
use rune::{Cx, El, Play, Playground, Stage, Story, Tx, col, text};
use std::time::Instant;

/// The registry is also consumed by native acceptance tests and the inventory guide.
pub(crate) const INVENTORY: &[(&str, &[&str])] = &[
    (
        "Sources/Source rows",
        &[
            "Types",
            "Selected",
            "Long titles",
            "Queued",
            "Extracting",
            "Completed",
            "Failed",
            "Cancelled",
            "Unavailable",
        ],
    ),
    (
        "Sources/Source list",
        &["Populated", "Empty", "Search", "No matches", "Workspace"],
    ),
    ("Sources/Original file", &["Remote", "Cached", "Pinned", "Downloading", "Offline", "Failure"]),
    ("Sources/Navigation", &["Library", "Collections", "Trash"]),
    (
        "Sources/Gallery",
        &["Default", "Empty", "Processing", "Long titles"],
    ),
    (
        "Reader/Source",
        &[
            "Readable",
            "Empty",
            "Not downloaded",
            "Unavailable",
            "Preview",
        ],
    ),
    (
        "Reader/Overview",
        &[
            "Ready",
            "Empty",
            "Creating",
            "Collapsed",
            "Updating",
            "Failed",
            "Offline",
        ],
    ),
    (
        "Reader/Summary",
        &["Ready", "Empty", "Generating", "Failed", "Offline"],
    ),
    (
        "Reader/Transcript cleanup",
        &[
            "Closed",
            "Original",
            "Cleaning",
            "Loading cleaned",
            "Cleaned",
            "Failed",
            "Offline",
        ],
    ),
    (
        "Reader/Reading controls",
        &["Default", "Larger text", "Narrow width"],
    ),
    (
        "Reader/Related links",
        &["Expanded", "Collapsed", "Context preview"],
    ),
    (
        "Notes/Selection actions",
        &["New selection", "Existing highlight", "Colored highlight"],
    ),
    (
        "Notes/Attached note",
        &["Existing", "New", "Multiline", "Offline", "Failure"],
    ),
    ("Notes/Margin notes", &["One note", "Multiple notes"]),
    (
        "Notes/Notebook",
        &["Populated", "Empty", "Offline", "Draft"],
    ),
    ("Overlays/Document info", &["Default", "Rename", "Error"]),
    ("Overlays/Tags", &["Catalog", "Search", "No matches"]),
    ("Overlays/Document menu", &["Default", "Trash"]),
    (
        "Overlays/Link capture",
        &["Empty", "Valid link", "Invalid link", "Saving", "Error"],
    ),
    ("Overlays/Link preview", &["Ready", "Unavailable"]),
    ("Feedback/Import intake", &["Saving", "Queued", "Error"]),
    (
        "Feedback/Processing status",
        &["Creating", "Ready", "Failed", "Offline"],
    ),
    (
        "Feedback/Trash and Undo",
        &["Ready", "Pending", "Failed", "Restored"],
    ),
    ("Screens/Library", &["List", "Gallery", "Empty", "Offline"]),
    ("Screens/Settings", &["Default", "Disconnected", "Offline"]),
];

/// Only stories with a visible interaction sequence offer Play/Slow/Stop.
pub(crate) const PLAYABLE: &[&str] = &[
    "Sources/Source rows",
    "Sources/Source list",
    "Sources/Navigation",
    "Sources/Gallery",
    "Reader/Overview",
    "Reader/Summary",
    "Reader/Transcript cleanup",
    "Reader/Reading controls",
    "Reader/Related links",
    "Notes/Selection actions",
    "Notes/Attached note",
    "Notes/Margin notes",
    "Notes/Notebook",
    "Overlays/Document info",
    "Overlays/Tags",
    "Overlays/Document menu",
    "Overlays/Link capture",
    "Feedback/Import intake",
    "Feedback/Processing status",
    "Feedback/Trash and Undo",
];

pub(crate) fn register(mut playground: Playground<State>) -> Playground<State> {
    for &(path, variants) in INVENTORY {
        let mut story = Story::from_real(
            path,
            move |real: &State| {
                let mut state = seed(path, variants[0]);
                state.appearance.settings = crate::theme::ThemeSettings {
                    appearance: crate::theme::Appearance::System,
                    ..real.appearance.settings
                };
                state
            },
            move |s, cx| view(path, s, cx),
        )
        .stage(
            if matches!(
                path,
                "Sources/Source rows"
                    | "Reader/Overview"
                    | "Reader/Reading controls"
                    | "Reader/Related links"
                    | "Feedback/Processing status"
                    | "Feedback/Import intake"
            ) {
                Stage::Scroll
            } else {
                Stage::Center
            },
        )
        .poll(crate::poll)
        .side(move |s, cx| side(path, s, cx));
        if PLAYABLE.contains(&path) {
            story = story
                .trigger('p', "Play interaction", move |s, play| {
                    play_story(path, s, play, 1.0)
                })
                .trigger('s', "Play slowly", move |s, play| {
                    play_story(path, s, play, 2.5)
                })
                .trigger('x', "Stop playback", |_, play| play.clear());
        }
        for &variant in variants {
            story = story.variant(variant, move |s| {
                let settings = s.appearance.settings;
                *s = seed(path, variant);
                s.appearance.settings = settings;
            });
        }
        playground = playground.story(story);
    }
    playground
}

fn scene(name: &str) -> State {
    let mut s = State::default();
    let (_, apply) = crate::scenes::SCENES
        .iter()
        .find(|(scene, _)| *scene == name)
        .unwrap_or_else(|| panic!("unknown component fixture scene {name}"));
    apply(&mut s);
    s.demo = true;
    s.ai.loaded = true;
    s.appearance.settings.appearance = crate::theme::Appearance::System;
    s
}

fn reader_context(s: &mut State) {
    // Inspect the reader itself; app navigation has its own stories.
    s.shell.sources.set_open(false);
}

fn seed(path: &str, variant: &str) -> State {
    let mut s = match path {
        "Reader/Overview" => scene(match variant {
            "Empty" => "overview-empty",
            "Creating" => "overview-running",
            "Failed" => "overview-failed",
            "Offline" => "overview-offline",
            _ => "overview-ready",
        }),
        "Reader/Summary" => scene(match variant {
            "Empty" => "ai-empty",
            "Generating" => "ai-running",
            "Failed" => "ai-failed",
            "Offline" => "ai-offline",
            _ => "ai-ready",
        }),
        "Reader/Source" => scene(match variant {
            "Empty" => "source-empty",
            "Not downloaded" => "source-not-downloaded",
            "Unavailable" => "source-unavailable",
            "Preview" => "source-preview",
            _ => "library",
        }),
        "Notes/Selection actions" => scene("annotations-selection"),
        "Notes/Attached note" => scene(if variant == "New" {
            "attached-compose"
        } else {
            "attached-reading"
        }),
        "Notes/Margin notes" | "Notes/Notebook" => scene("annotations"),
        "Overlays/Document info" => scene(if variant == "Rename" {
            "document-info-rename"
        } else {
            "document-info"
        }),
        "Overlays/Tags" => scene("document-info-tags"),
        "Feedback/Import intake" => scene("processing-intake"),
        "Sources/Navigation" => scene("collections"),
        "Screens/Settings" => scene("settings"),
        _ => scene("library"),
    };
    let mut tx = Tx::default();
    match path {
        "Sources/Source rows" => {
            // All actual source identities, not a second set of fixture icons.
            let templates = s.library.documents.clone();
            for (index, kind) in ["github", "pdf", "image", "markdown"].iter().enumerate() {
                let mut d = templates[0].clone();
                d.id = format!("fixture-type-{index}");
                d.kind = (*kind).into();
                d.title = format!(
                    "{} source",
                    match *kind {
                        "github" => "GitHub",
                        "pdf" => "PDF",
                        "image" => "Image",
                        _ => "Markdown",
                    }
                );
                s.library.documents.push(d);
            }
            if variant == "Types" {
                s.reader.selected = None;
            }
            if variant == "Long titles" {
                s.library.documents[0].title = "A quieter place to read: preserving the original context and the unexpected connections that make a source worth keeping".into();
            }
            if let Some(stage) = import_stage(variant) {
                set_import(&mut s, stage);
            }
        }
        "Sources/Source list" => match variant {
            "Empty" => {
                s.library.documents.clear();
                s.reader.selected = None;
            }
            "Search" => s.search.edit = rune::TextEdit::new("calmer"),
            "No matches" => s.search.edit = rune::TextEdit::new("no matching document"),
            "Workspace" => s.switch_workspace(Some("research".into()), &mut tx),
            _ => {}
        },
        "Sources/Navigation" => {
            if variant == "Collections" {
                s.switch_collection(Some("ideas".into()), &mut tx);
            }
            s.library.trash = variant == "Trash";
        }
        "Sources/Original file" => {
            let id=s.library.documents[0].id.clone();
            s.original_snapshots(vec![crate::originals::Snapshot{
                file:crate::client::OriginalFile{document_id:id.clone(),id:"fixture-original".into(),version:"a".repeat(64),file_name:"Research notes.pdf".into(),mime_type:"application/pdf".into(),size:Some(2_400_000),sha256:None},
                revision:s.library.documents[0].sidecar_revision.clone(),sequence:0,pinned:variant=="Pinned",local_path:matches!(variant,"Cached"|"Pinned").then(||std::path::PathBuf::from("/fixture/Research notes.pdf")),
                preview_path: None,
            }]);
            let entry=s.originals.entries.get_mut(&id).unwrap();
            if variant=="Downloading" {entry.busy=true;entry.received=1_200_000;entry.total=Some(2_400_000);}
            if variant=="Offline" {s.sync.offline=true;entry.snapshot.pinned=true;}
            if variant=="Failure" {entry.error=Some("The download was interrupted. Try again.".into());}
        }
        "Sources/Gallery" => {
            s.shell.library_view = crate::layout::LibraryView::Gallery;
            if variant == "Empty" {
                s.library.documents.clear();
                s.reader.selected = None;
            }
            if variant == "Processing" {
                set_import(&mut s, "processing");
            }
            if variant == "Long titles" {
                s.library.documents[0].title = "A long source title that wraps across multiple lines while preserving the gallery card's shared rhythm".into();
            }
        }
        "Reader/Overview" => {
            s.ai.overview_expanded = variant != "Collapsed";
            if variant == "Updating" {
                s.ai.status = Some("running".into());
            }
        }
        "Reader/Transcript cleanup" => {
            s.select("three".into());
            if variant != "Closed" && variant != "Loading cleaned" {
                s.open_transcript(&mut rune::Tx::default());
            }
            s.ai.loaded = true;
            s.ai.can_clean = true;
            s.ai.view = AiView::Source;
            match variant {
                "Closed" => s.ai.has_cleaned_transcript = true,
                "Loading cleaned" => {
                    s.reader.transcript_open = true;
                    s.ai.has_cleaned_transcript = true;
                    s.ai.show_cleaned = true;
                    s.ai.loading = true;
                }
                "Cleaning" => s.ai.cleanup_status = Some("running".into()),
                "Cleaned" => {
                    s.ai.cleanup_status = Some("ready".into());
                    s.ai.cleaned_transcript = Some("A cleaned transcript is a separate derivative. The original recording and published source remain available.\n\nWe keep the useful ideas close and return to the original for context.".into());
                    s.ai.show_cleaned = true;
                }
                "Failed" => {
                    s.ai.cleanup_status = Some("failed".into());
                    s.ai.cleanup_error = Some(
                        "Cleanup could not finish. Your original transcript is unchanged.".into(),
                    );
                }
                "Offline" => s.ai.offline = true,
                _ => {}
            }
        }
        "Reader/Reading controls" => {
            if variant == "Larger text" {
                s.appearance.reader.text_size = crate::reader_settings::TextSize::Large;
            }
            if variant == "Narrow width" {
                s.appearance.reader.width = crate::reader_settings::ReadingWidth::Narrow;
            }
        }
        "Reader/Related links" => {
            s.reader.related_for = Some(("one".into(), "preview".into()));
            s.reader.related = crate::related_links::extract(
                "A useful [guide to reading](https://example.com/guide) and a [research notebook](https://example.com/research).",
                None,
            );
            s.reader.related_collapsed = variant == "Collapsed";
            if variant == "Context preview" {
                s.reader.related_preview = Some(0);
            }
        }
        "Notes/Selection actions" => {
            if variant != "New selection" {
                s.open_highlight_actions("mark-one".into(), &mut tx);
                if variant == "Colored highlight" {
                    s.set_annotation_color("mark-one".into(), "pink", &mut tx);
                }
            }
        }
        "Notes/Attached note" => {
            match variant {
                "Multiline" => {
                    s.annotations.draft = rune::TextEdit::new(
                        "This connects capture with review.\n\nKeep the original passage close.\nAdd a second thought without leaving the source.\nLet the native editor grow with the text.",
                    )
                }
                "Offline" => s.annotations.offline = true,
                "Failure" => s.annotations.error = Some(
                    "This note could not be saved. Your draft is still here; try keeping it again."
                        .into(),
                ),
                _ => {}
            }
        }
        "Notes/Margin notes" => {
            s.annotations.open = false;
            s.annotations.selected = None;
            if variant == "Multiple notes" {
                let mut note = s.annotations.items[0].notes[0].clone();
                note.id = "note-two".into();
                note.client_id = "fixture-note-two".into();
                note.text = "Making connections turns collecting into something useful.".into();
                s.annotations.items[1].notes.push(note);
            }
        }
        "Notes/Notebook" => match variant {
            "Empty" => {
                s.annotations.items.clear();
                s.annotations.selected = None;
            }
            "Offline" => s.annotations.offline = true,
            "Draft" => {
                s.annotations.draft = rune::TextEdit::new("A thought to keep beside this passage.");
                s.annotations.composing = true;
            }
            _ => {}
        },
        "Overlays/Document info" => {
            if variant == "Error" {
                s.info.error =
                    Some("Couldn’t save these details. Your changes are still available.".into());
            }
        }
        "Overlays/Tags" => {
            if variant == "Search" {
                s.info.tag = rune::TextEdit::new("read");
            }
            if variant == "No matches" {
                s.info.tag = rune::TextEdit::new("A new tag");
            }
        }
        "Overlays/Document menu" => {
            if variant == "Trash" {
                s.library.trash = true;
                s.library.documents[0].trashed_at = Some(1794705000000);
            }
            s.document_menu = Some(crate::menus::DocumentMenu {
                id: "one".into(),
                origin: "doc-one".into(),
                point: rune::PointerPress { x: 300.0, y: 130.0 },
            });
        }
        "Overlays/Link capture" => {
            s.capture.open = true;
            s.capture.workspace = Some("personal".into());
            s.capture.url = rune::TextEdit::new(match variant {
                "Empty" => "",
                "Invalid link" => "not a web address",
                _ => "https://example.com/reading",
            });
            if variant == "Saving" {
                s.capture.busy = true;
            }
            if variant == "Error" {
                s.capture.error =
                    Some("This link could not be saved. Check the address and try again.".into());
            }
        }
        "Overlays/Link preview" => {
            let url = "https://example.com/guide".to_owned();
            let rect = [48.0, 120.0, 140.0, 22.0];
            s.shell.width = 720.0;
            s.shell.height = 650.0;
            s.unfurls.hover = Some(crate::unfurl::Hover {
                url: url.clone(),
                document: "one".into(),
                anchor: rune::TextRangeAnchor {
                    path: "fixture-link-anchor".into(),
                    range: 0..14,
                    rects: vec![rect],
                },
                hit_rect: rect,
                due: Instant::now(),
                shown: true,
            });
            s.unfurls.entries.insert(url.clone(), crate::unfurl::Entry {
                value: (variant == "Ready").then(|| crate::unfurl::Preview {
                    title: "A guide to calmer reading".into(),
                    description: Some("Return to the source with enough context to make the connection useful.".into()),
                    site: "Example".into(), final_url: url, image: None,
                }), at: Instant::now(),
            });
        }
        "Feedback/Import intake" => {
            if variant == "Queued" {
                s.capture.queued.push_back((
                    "https://example.com/another".into(),
                    "personal".into(),
                    false,
                    crate::capture::LinkAction::Import,
                ));
            }
            if variant == "Error" {
                s.capture.busy = false;
                s.capture.error = Some(
                    "Couldn’t save the link. Your other queued items are still available.".into(),
                );
            }
        }
        "Feedback/Processing status" => {
            s.ai.status = Some(
                match variant {
                    "Ready" => "ready",
                    "Failed" => "failed",
                    "Offline" => "offline",
                    _ => "running",
                }
                .into(),
            );
        }
        "Feedback/Trash and Undo" => {
            s.change_trash("two", true, &mut tx);
            // Pending is an inspectable phase, not a receipt that auto-settles
            // during the first stage poll. Playback supplies later receipts.
            while s.receiver.try_recv().is_ok() {}
            if variant != "Pending" {
                if variant == "Failed" {
                    s.trash_failed(
                        "two".into(),
                        crate::ApiError::Other(
                            "Couldn’t move the source to Trash. Try again.".into(),
                        ),
                        &mut tx,
                    );
                } else {
                    let document = s
                        .library
                        .documents
                        .iter()
                        .find(|d| d.id == "two")
                        .unwrap()
                        .clone();
                    s.trash_saved(document, None, &mut tx);
                    if variant == "Restored" {
                        s.undo_trash("two", &mut tx);
                    }
                }
            }
        }
        "Screens/Library" => match variant {
            "Gallery" => s.shell.library_view = crate::layout::LibraryView::Gallery,
            "Empty" => {
                s.library.documents.clear();
                s.reader.source = None;
                s.reader.selected = None;
            }
            "Offline" => s.sync.offline = true,
            _ => {}
        },
        "Screens/Settings" => match variant {
            "Disconnected" => s.connection.session = None,
            "Offline" => s.sync.offline = true,
            _ => {}
        },
        _ => {}
    }
    if path.starts_with("Reader/") || path.starts_with("Notes/") || path.starts_with("Overlays/") {
        reader_context(&mut s);
    }
    // The stage always starts without pending receipts from setup or real handles.
    // Demo writes (Info/Trash/annotations) use the existing in-memory adapters.
    s
}

fn import_stage(variant: &str) -> Option<&'static str> {
    match variant {
        "Queued" => Some("queued"),
        "Extracting" => Some("processing"),
        "Completed" => Some("completed"),
        "Failed" => Some("failed"),
        "Cancelled" => Some("cancelled"),
        "Unavailable" => Some("unavailable"),
        _ => None,
    }
}
fn set_import(s: &mut State, stage: &str) {
    if !s.library.documents.iter().any(|d| d.id == "one") {
        // An empty-state story can still play the arrival of its first source.
        let document = scene("library").library.documents[0].clone();
        s.library.documents.push(document);
        s.search.edit = rune::TextEdit::default();
    }
    let document = s
        .library
        .documents
        .iter()
        .find(|d| d.id == "one")
        .unwrap()
        .clone();
    s.capture.imports.insert(
        "one".into(),
        crate::capture::Import {
            document,
            stage: stage.into(),
            error: matches!(stage, "failed" | "unavailable").then(|| {
                "The extraction service could not finish. Your saved source is unchanged.".into()
            }),
        },
    );
}

fn theme(s: &State, cx: &Cx<State>) -> &'static ResolvedTheme {
    ResolvedTheme::get(s.appearance.settings, cx.system_dark())
}

fn view(path: &'static str, s: &State, cx: &mut Cx<State>) -> El {
    let theme = theme(s, cx);
    cx.foreground(theme.colors.text);
    cx.focus_ring(2.0, 2.0, theme.colors.focus);
    let mut overlays = Vec::new();
    let body = match path {
        "Sources/Source rows" => {
            let mut rows = col().w_full().max_w(420.0).gap(4.0);
            for d in &s.library.documents {
                rows = rows.child(super::document_row::build(s, d, theme));
            }
            rows.fill(theme.colors.list_bg)
        }
        "Sources/Source list" => super::sidebar::build(s, theme).w(300.0).h_full(),
        "Sources/Navigation" => {
            let width = s.navigation_width();
            super::navigation::build(s, theme, width, &mut overlays).h_full()
        }
        "Sources/Gallery" => super::gallery::build(s, theme),
        "Sources/Original file" => super::original_file::build(s,&s.library.documents[0].id,theme).unwrap_or_else(col).w(320.0).padding(16.0).fill(theme.colors.surface),
        "Reader/Overview" => super::overview::build(s, theme).unwrap_or_else(col),
        "Reader/Reading controls" => super::reading_controls::build(s, theme),
        "Reader/Related links" => {
            super::related::build(s, theme, &mut overlays).unwrap_or_else(col)
        }
        "Feedback/Import intake" => super::capture::intake(s, theme).unwrap_or_else(col),
        "Feedback/Processing status" => {
            use super::processing::{Phase, status};
            let (label, phase) = match s.ai.status.as_deref() {
                Some("ready") => ("Ready", Phase::Ready),
                Some("failed") => ("Unavailable", Phase::Failed),
                Some("offline") => ("Offline", Phase::Offline),
                _ => ("Creating", Phase::Working),
            };
            status("fixture-processing-status", label, phase, theme)
        }
        "Overlays/Link preview" => {
            super::unfurl::overlay(s, theme, &mut overlays);
            col().w_full().h_full().padding(48.0).child(
                text("A guide to calmer reading")
                    .key("fixture-link-anchor")
                    .font(theme.type_.body)
                    .color(theme.colors.accent),
            )
        }
        _ => return super::view(s, cx),
    };
    let stage = col()
        .key("component-stage")
        .w_full()
        .h_full()
        .min_w(0.0)
        .fill(theme.colors.page)
        .child(body);
    rune_kit::root(stage, overlays)
}

fn source(path: &str) -> &'static str {
    match path {
        "Sources/Source rows" => "ui/document_row.rs · ui/source.rs",
        "Sources/Source list" => "ui/sidebar.rs · ui/source_list.rs",
        "Sources/Navigation" => "ui/navigation.rs",
        "Sources/Gallery" => "ui/gallery.rs · ui/gallery_preview.rs",
        "Sources/Original file" => "ui/original_file.rs · originals.rs · store/originals.rs",
        "Reader/Overview" => "ui/overview.rs · ui/processing.rs",
        "Reader/Summary" | "Reader/Transcript cleanup" => "ui/ai.rs · ui/reader.rs",
        "Reader/Reading controls" => "ui/reading_controls.rs · ui/popover_form.rs",
        "Reader/Related links" => "ui/related.rs",
        "Notes/Selection actions" => "ui/selection_lens.rs · ui/passage_lens.rs",
        "Notes/Attached note" => "ui/attached_note.rs · ui/passage_lens.rs",
        "Notes/Margin notes" => "ui/annotation_margin.rs",
        "Notes/Notebook" => "ui/annotations.rs",
        "Overlays/Document info" | "Overlays/Tags" => {
            "ui/info.rs · ui/info_tags.rs · ui/popover_form.rs"
        }
        "Overlays/Document menu" => "ui/menu.rs",
        "Overlays/Link capture" | "Feedback/Import intake" => "ui/capture.rs",
        "Overlays/Link preview" => "ui/unfurl.rs",
        "Feedback/Processing status" => "ui/processing.rs · effects.rs",
        "Feedback/Trash and Undo" => "ui/deletion.rs",
        "Screens/Settings" => "ui/settings.rs · ui/appearance.rs",
        _ => "ui/reader.rs · ui/shell.rs",
    }
}

fn side(path: &'static str, s: &State, cx: &mut Cx<State>) -> El {
    let theme = theme(s, cx);
    let palettes: Vec<_> = crate::theme::ThemeVariant::ALL
        .iter()
        .map(|v| v.label())
        .collect();
    let palette = rune_kit::SegmentedControl::new(
        &palettes,
        crate::theme::ThemeVariant::ALL
            .iter()
            .position(|v| *v == s.appearance.settings.variant),
    )
    .label("Fixture palette")
    .width(None)
    .on_pick(|s: &mut State, index, tx| {
        if let Some(variant) = crate::theme::ThemeVariant::ALL.get(index) {
            s.appearance.settings.variant = *variant;
        }
        tx.instant();
    })
    .build(&theme.kit)
    .key("fixture-palette");
    let mut accents = col().w_full().gap(4.0);
    for (index, chunk) in crate::theme::Accent::ALL.chunks(3).enumerate() {
        let labels: Vec<_> = chunk.iter().map(|v| v.label()).collect();
        let values = chunk.to_vec();
        accents = accents.child(
            rune_kit::SegmentedControl::new(
                &labels,
                chunk
                    .iter()
                    .position(|v| *v == s.appearance.settings.accent),
            )
            .label("Fixture accent")
            .width(None)
            .on_pick(move |s: &mut State, index, tx| {
                if let Some(accent) = values.get(index) {
                    s.appearance.settings.accent = *accent;
                }
                tx.instant();
            })
            .build(&theme.kit)
            .key(format!("fixture-accent-{index}")),
        );
    }
    let state = if s.annotations.attached_open {
        "Note editor open"
    } else if let Some(stage) = s.capture.imports.get("one") {
        stage.stage.as_str()
    } else if s.capture.busy {
        "Saving"
    } else if let Some(status) = s.ai.status.as_deref() {
        status
    } else {
        "Ready to interact"
    };
    col().w_full().gap(10.0)
        .child(text("Fixture palette").font(theme.type_.label).color(theme.colors.text))
        .child(palette)
        .child(text("Accent").font(theme.type_.label).color(theme.colors.text))
        .child(accents)
        .child(text("Production component").font(theme.type_.label).color(theme.colors.text))
        .child(text(source(path)).font(theme.type_.small).color(theme.colors.muted).wrap())
        .child(text(format!("State · {state}")).key("fixture-state").font(theme.type_.body).color(theme.colors.text).wrap())
        .child(text("Disposable sample data. Interact on the stage, select a named state, or play the sequence below. R resets this story.").font(theme.type_.small).color(theme.colors.muted).wrap())
        .children(matches!(path, "Reader/Overview" | "Reader/Summary" | "Reader/Transcript cleanup" | "Overlays/Link capture").then(|| text("AI and extraction playback is simulated locally; it does not call a provider.").font(theme.type_.small).color(theme.colors.muted).wrap()))
}

fn play_story(path: &'static str, s: &mut State, play: &mut Play<'_, State>, speed: f64) {
    play.clear();
    play.animated();
    match path {
        "Reader/Overview" => {
            s.ai.status = Some("running".into());
            s.ai.error = None;
            s.ai.offline = false;
            play.after(0.65 * speed, |s, play| {
                let ready = scene("overview-ready");
                s.ai.summary = ready.ai.summary;
                s.ai.status = Some("ready".into());
                s.ai.overview_expanded = true;
                play.animated();
            });
            play.after(1.2 * speed, |s, play| {
                s.ai.overview_expanded = false;
                play.animated();
            });
            play.after(1.65 * speed, |s, play| {
                s.ai.overview_expanded = true;
                play.animated();
            });
        }
        "Reader/Summary" => {
            s.ai.status = Some("running".into());
            s.ai.error = None;
            s.ai.offline = false;
            play.after(0.9 * speed, |s, play| {
                s.ai.summary = scene("ai-ready").ai.summary;
                s.ai.status = Some("ready".into());
                play.animated();
            });
        }
        "Reader/Transcript cleanup" => {
            s.open_transcript(play);
            s.ai.cleanup_status = Some("running".into());
            s.ai.cleanup_error = None;
            s.ai.offline = false;
            play.after(0.9 * speed, |s, play| {
                s.ai.cleaned_transcript = Some("A cleaned transcript, kept separately from the original.\n\nKeep the useful ideas close and return to the source for context.".into());
                s.ai.cleanup_status = Some("ready".into());
                play.animated();
            });
        }
        "Notes/Selection actions" | "Notes/Attached note" | "Notes/Margin notes" => {
            s.annotations.offline = false;
            s.annotations.error = None;
            s.annotations.open = false;
            s.cancel_annotation_note(play);
            s.open_highlight_actions("mark-two".into(), play);
            play.animated();
            play.after(0.5 * speed, |s, play| {
                s.begin_annotation_note("mark-two".into(), play);
            });
            play.after(0.95 * speed, |s, play| {
                s.annotations.draft =
                    rune::TextEdit::new("A connection worth keeping beside the original passage.");
                play.animated();
            });
            play.after(1.5 * speed, |s, play| {
                s.keep_and_close_attached_note(play);
            });
        }
        "Notes/Notebook" => {
            s.annotations.open = true;
            if s.annotations.items.is_empty() {
                s.annotations.items = scene("annotations").annotations.items;
            }
            play.after(0.45 * speed, |s, play| {
                s.open_attached_annotation("mark-one".into(), play);
            });
        }
        "Sources/Source rows" | "Sources/Source list" | "Sources/Gallery" => {
            s.capture.open = false;
            s.capture.busy = false;
            s.capture.error = None;
            s.capture.queued.clear();
            s.search.edit = rune::TextEdit::default();
            set_import(s, "queued");
            play.after(0.35 * speed, |s, play| {
                receipt(s, "processing", play);
            });
            play.after(1.0 * speed, |s, play| {
                receipt(s, "completed", play);
            });
        }
        "Feedback/Import intake" => {
            s.capture.open = false;
            s.capture.busy = true;
            s.capture.error = None;
            s.capture.workspace = Some("personal".into());
            s.capture.queued.clear();
            play.after(0.4 * speed, |s, play| {
                s.capture.queued.push_back((
                    "https://example.com/another".into(),
                    "personal".into(),
                    false,
                    crate::capture::LinkAction::Import,
                ));
                play.animated();
            });
            play.after(1.1 * speed, |s, play| {
                s.capture.busy = false;
                s.capture.queued.clear();
                s.capture.error =
                    Some("Saving was interrupted. Retry the link when you’re ready.".into());
                play.animated();
            });
        }
        "Overlays/Link capture" => {
            s.capture.open = true;
            s.capture.busy = false;
            s.capture.error = None;
            s.capture.workspace = Some("personal".into());
            s.capture.url = rune::TextEdit::new("https://example.com/reading");
            s.capture.queued.clear();
            play.after(0.35 * speed, |s, play| {
                s.capture.busy = true;
                play.animated();
            });
            play.after(1.0 * speed, |s, play| {
                s.capture.open = false;
                s.capture.busy = false;
                set_import(s, "processing");
                s.shell.sources.set_open(true);
                play.animated();
            });
            play.after(1.6 * speed, |s, play| {
                receipt(s, "completed", play);
            });
        }
        "Reader/Reading controls" => {
            s.appearance.reader.text_size = crate::reader_settings::TextSize::Standard;
            s.appearance.reader.width = crate::reader_settings::ReadingWidth::Standard;
            play.after(0.4 * speed, |s, play| {
                s.appearance.reader.text_size = crate::reader_settings::TextSize::ExtraLarge;
                play.animated();
            });
            play.after(0.9 * speed, |s, play| {
                s.appearance.reader.width = crate::reader_settings::ReadingWidth::Narrow;
                play.animated();
            });
            play.after(1.4 * speed, |s, play| {
                s.appearance.reader.text_size = crate::reader_settings::TextSize::Standard;
                s.appearance.reader.width = crate::reader_settings::ReadingWidth::Standard;
                play.animated();
            });
        }
        "Feedback/Processing status" => {
            s.ai.status = Some("running".into());
            play.after(0.8 * speed, |s, play| {
                s.ai.status = Some("ready".into());
                play.animated();
            });
        }
        "Overlays/Document info" | "Overlays/Tags" => {
            s.info.error = None;
            s.info.open = true;
            play.after(0.3 * speed, |s, play| {
                s.info.title = rune::TextEdit::new("A quieter place to keep worthwhile ideas");
                s.info_title_changed(play);
            });
            play.after(0.9 * speed, |s, play| {
                s.rename_from_info(play);
            });
        }
        "Feedback/Trash and Undo" => {
            if s.library
                .documents
                .iter()
                .any(|d| d.id == "two" && d.trashed_at.is_none())
            {
                s.change_trash("two", true, play);
            }
            play.after(0.8 * speed, |s, play| {
                s.undo_trash("two", play);
            });
        }
        "Reader/Related links" => {
            s.reader.related_collapsed = false;
            play.after(0.45 * speed, |s, play| {
                s.reader.related_collapsed = true;
                play.animated();
            });
            play.after(0.95 * speed, |s, play| {
                s.reader.related_collapsed = false;
                play.animated();
            });
        }
        "Sources/Navigation" => {
            s.switch_collection(None, play);
            play.after(0.45 * speed, |s, play| {
                s.switch_collection(Some("ideas".into()), play);
            });
        }
        "Overlays/Document menu" => {
            s.document_menu = None;
            play.after(0.4 * speed, |s, play| {
                s.document_menu = seed(
                    "Overlays/Document menu",
                    if s.library.trash { "Trash" } else { "Default" },
                )
                .document_menu;
                play.animated();
            });
        }
        _ => {}
    }
}

fn receipt(s: &mut State, stage: &str, play: &mut Play<'_, State>) {
    let document = s
        .library
        .documents
        .iter()
        .find(|d| d.id == "one")
        .unwrap()
        .clone();
    s.capture_progress(
        crate::client::LinkStatus {
            user_id: "preview".into(),
            document,
            stage: stage.into(),
            error: None,
        },
        play,
    );
}
