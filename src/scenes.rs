//! Deterministic preview scenes; no authentication or network work.
use crate::state::Page;
use crate::{
    AppearanceState, Document, Session, State, capture, client, layout, performance, theme,
};
use rune::Tx;

pub(crate) fn library_scene(state: &mut State) {
    state.demo = true;
    state.page = Page::Library;
    state.shell.library_view = layout::LibraryView::List;
    state.appearance = AppearanceState::default();
    state.sync.sync_status = "Saved locally · up to date".into();
    state.connection.session = Some(Session {
        access_token: String::new(),
        api_base_url: String::new(),
        user: client::User {
            id: Some("preview".into()),
            name: Some("Preview".into()),
            email: Some("Sample library".into()),
        },
    });
    state.library.workspaces = vec![
        client::Workspace {
            id: "personal".into(),
            name: "Personal".into(),
            is_default: true,
            icon: Some("folder".into()),
            color: Some("#3b82f6".into()),
        },
        client::Workspace {
            id: "research".into(),
            name: "Research".into(),
            is_default: false,
            icon: Some("book-open".into()),
            color: Some("#a855f7".into()),
        },
    ];
    state.library.documents = [
        ("one", "A place for the things worth keeping", "web_article"),
        ("two", "Designing a calmer digital life", "youtube"),
        ("three", "Thoughts from the morning walk", "audio_recording"),
        ("four", "The art of paying attention", "text_document"),
    ]
    .into_iter()
    .map(|(id, title, kind)| Document {
        id: id.into(),
        title: title.into(),
        kind: kind.into(),
        source_key: "preview".into(),
        workspace_id: Some(
            if id == "two" || id == "four" {
                "research"
            } else {
                "personal"
            }
            .into(),
        ),
        created_at: 1794488400000,
        updated_at: 1794488400000,
        source_url: Some("https://example.com/reading".into()),
        ..Default::default()
    })
    .collect();
    for doc in &state.library.documents {
        state.reader.sources.insert(doc.id.clone(), (doc.source_key.clone(), format!("# {}\n\nGood ideas arrive throughout the day: a sentence in an article, a conversation, a thought on a walk. Savit gives them a home.\n\n## The useful part\n\n- Capture without interrupting what you’re doing.\n- Return to the source when the details matter.\n- Keep your own thinking alongside it.\n\n> Collecting is the beginning. Making connections is where it becomes useful.\n\nYour saved sources are available immediately, even when you’re offline.", doc.title)));
    }
    state.select("one".into());
    state.restore_reading(&mut Tx::default());
}
pub(crate) fn organization_scene(state: &mut State) {
    library_scene(state);
    state.library.documents[0].tags = vec!["Ideas".into(), "Reading".into()];
    state.library.documents[2].tags = vec!["Ideas".into(), "Meeting".into()];
    state.library.collections = vec![
        crate::collections::Collection {
            id: "ideas".into(),
            workspace_id: "personal".into(),
            name: "Ideas to revisit".into(),
            query: crate::collections::Query {
                types: vec!["web_article".into(), "audio_recording".into()],
                tags: vec!["ideas".into()],
                tag_match: "all".into(),
                source_domain: None,
                ..Default::default()
            },
            updated_at: 1,
        },
        crate::collections::Collection {
            id: "meetings".into(),
            workspace_id: "personal".into(),
            name: "Team conversations".into(),
            query: crate::collections::Query {
                types: vec!["audio_recording".into()],
                tags: vec!["meeting".into()],
                tag_match: "all".into(),
                source_domain: None,
                ..Default::default()
            },
            updated_at: 1,
        },
    ];
    state.switch_workspace(Some("personal".into()), &mut Tx::default());
}

// Sample import states for native loader previews; no Keychain or network work.
fn processing_scene(state: &mut State) {
    library_scene(state);
    let document = state
        .library
        .documents
        .iter()
        .find(|d| d.id == "one")
        .unwrap()
        .clone();
    state.reader.source = None;
    state.reader.sources.remove(&document.id);
    state.capture.imports.insert(
        document.id.clone(),
        capture::Import {
            document,
            stage: "processing".into(),
            error: None,
        },
    );
}

pub(crate) fn annotations_scene(state: &mut State) {
    use sha2::Digest;
    library_scene(state);
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    let raw = state.reader.sources["one"].1.clone();
    let source_hash: String = sha2::Sha256::digest(raw.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    state.annotations.loaded = true;
    state.annotations.source_ready = true;
    state.annotations.source_hash = source_hash.clone();
    state.annotations.items = [
        ("mark-one", "a sentence in an article", "yellow"),
        ("mark-two", "Making connections", "blue"),
    ]
    .into_iter()
    .map(|(id, quote, color)| {
        let start = raw.find(quote).unwrap();
        crate::client::Annotation {
            id: id.into(),
            client_id: format!("preview-{id}"),
            source_key: "preview".into(),
            source_hash: source_hash.clone(),
            anchor: crate::client::AnnotationAnchor {
                start,
                end: start + quote.len(),
                order: start,
                exact: quote.into(),
                quote: quote.into(),
                block_id: "source".into(),
                ..Default::default()
            },
            color: color.into(),
            revision: 1,
            notes: if id == "mark-one" {
                vec![crate::client::AnnotationNote {
                    id: "note-one".into(),
                    client_id: "preview-note-one".into(),
                    text: "This connects capture with review. Keep the original passage available."
                        .into(),
                    revision: 1,
                    ..Default::default()
                }]
            } else {
                Vec::new()
            },
            ..Default::default()
        }
    })
    .collect();
    state.annotations.open = true;
    state.annotations.selected = Some("mark-one".into());
}
type Scene = (&'static str, fn(&mut State));
fn ai_scene(state: &mut State) {
    library_scene(state);
    state.ai.view = crate::ai::AiView::Summary;
    state.ai.loaded = true;
    state.ai.can_summarize = true;
    state.ai.has_notes = true;
    state.ai.status = Some("ready".into());
    state.ai.summary_revision = "preview-summary-1".into();
    state.ai.summary = Some("## The useful ideas\n\nSavit keeps worthwhile sources close and gives you a clear way to return to them.\n\n### What matters\n\n- Capture an idea without interrupting your day.\n- Read the original whenever context matters.\n- Keep your own thinking alongside the source.\n\n### A next step\n\nChoose one saved idea and turn it into something useful this week.".into());
}
pub(crate) const SCENES: &[Scene] = &[
    ("search-palette", |s| {
        library_scene(s);
        s.quick.edit.text = "source".into();
        s.open_quick_search(&mut Tx::default());
    }),
    ("meeting-recording", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Recording,
        );
        s.meeting.document_id = Some("three".into());
    }),
    ("meeting-attached-notes", |s| {
        library_scene(s);
        s.select("three".into());
        s.shell.sources.set_open(false);
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Ready,
        );
        s.meeting.document_id = Some("three".into());
        s.meeting_notes_preview();
    }),
    ("meeting-ready", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Ready,
        );
        s.meeting.document_id = Some("three".into());
        s.ai.loaded = true;
        s.ai.can_summarize = true;
        s.ai.summary = Some("The conversation focused on keeping recording clear and making saved context easy to revisit.\n\n- Keep capture and playback controls consistent.\n- Preserve the full transcript and personal notes.".into());
    }),
    ("meeting-playing", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Ready,
        );
        s.meeting.document_id = Some("three".into());
        s.meeting.playing = true;
        s.meeting.playback_position = 163.0;
        s.meeting.playback_level = 0.3;
    }),
    ("meeting-notes", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Recording,
        );
        s.meeting.document_id = Some("three".into());
        s.meeting.notes_open = true;
    }),
    ("meeting-degraded", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Recording,
        );
        s.meeting.document_id = Some("three".into());
        s.meeting.system_audio.available = false;
        s.meeting.system_audio.label = "Mac audio unavailable · microphone only".into();
    }),
    ("meeting-interrupted", |s| {
        library_scene(s);
        s.select("three".into());
        s.meeting = crate::meeting_view::MeetingView::preview_scene(
            crate::meeting_view::MeetingPhase::Interrupted,
        );
        s.meeting.document_id = Some("three".into());
    }),
    ("library", library_scene),
    ("annotations", annotations_scene),
    ("attached-reading", |s| {
        annotations_scene(s);
        s.annotations.open = false;
        s.open_attached_annotation("mark-one".into(), &mut Tx::default());
    }),
    ("attached-compose", |s| {
        annotations_scene(s);
        s.annotations.open = false;
        s.begin_annotation_note("mark-two".into(), &mut Tx::default());
    }),
    ("attached-empty", |s| {
        annotations_scene(s);
        s.annotations.open = false;
        s.annotations.items.clear();
        s.annotations.selected = None;
    }),
    ("annotations-offline", |s| {
        annotations_scene(s);
        s.annotations.offline = true;
    }),
    ("annotations-selection", |s| {
        annotations_scene(s);
        s.annotations.open = false;
        let raw = s.reader.sources["one"].1.clone();
        let start = raw.find("Good ideas").unwrap();
        s.annotation_selection(
            Some(start..start + "Good ideas".len()),
            "Good ideas".into(),
            &mut Tx::default(),
        );
    }),
    ("annotations-cleaned", |s| {
        annotations_scene(s);
        s.select("three".into());
        s.ai.cleaned_transcript =
            Some("A separately cleaned transcript. The original stays unchanged.".into());
        s.ai.cleanup_status = Some("ready".into());
        s.show_cleaned_transcript(true, &mut Tx::default());
    }),
    ("overview-ready", |s| {
        ai_scene(s);
        s.ai.view = crate::ai::AiView::Source;
    }),
    ("overview-empty", |s| {
        library_scene(s);
        s.ai.loaded = true;
        s.ai.can_summarize = true;
        s.ai.status = Some("idle".into());
    }),
    ("overview-running", |s| {
        ai_scene(s);
        s.ai.view = crate::ai::AiView::Source;
        s.ai.summary = None;
        s.ai.status = Some("running".into());
    }),
    ("overview-failed", |s| {
        ai_scene(s);
        s.ai.view = crate::ai::AiView::Source;
        s.ai.status = Some("failed".into());
        s.ai.error = Some("The summary could not be updated.".into());
    }),
    ("overview-offline", |s| {
        ai_scene(s);
        s.ai.view = crate::ai::AiView::Source;
        s.ai.offline = true;
    }),
    ("ai-ready", ai_scene),
    ("ai-empty", |s| {
        ai_scene(s);
        s.ai.summary = None;
        s.ai.status = Some("idle".into());
    }),
    ("ai-running", |s| {
        ai_scene(s);
        s.ai.status = Some("running".into());
    }),
    ("ai-failed", |s| {
        ai_scene(s);
        s.ai.status = Some("failed".into());
        s.ai.error = Some(
            "Summary generation failed. Your previous summary is preserved. Try again.".into(),
        );
    }),
    ("ai-offline", |s| {
        ai_scene(s);
        s.ai.offline = true;
    }),
    ("ai-cleanup", |s| {
        ai_scene(s);
        s.select("three".into());
        s.open_transcript(&mut Tx::default());
        s.ai.view = crate::ai::AiView::Source;
        s.ai.loaded = true;
        s.ai.can_clean = true;
        s.ai.cleanup_status = Some("running".into());
    }),
    ("processing", processing_scene),
    ("processing-gallery", |s| {
        processing_scene(s);
        s.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
    }),
    ("processing-intake", |s| {
        library_scene(s);
        s.paste_link("https://example.com/new-article", &mut Tx::default());
    }),
    ("gallery", |s| {
        library_scene(s);
        s.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
        s.appearance.settings.accent = theme::Accent::Blue;
    }),
    ("gallery-collection", |s| {
        organization_scene(s);
        let mut tx = Tx::default();
        s.set_library_view(layout::LibraryView::Gallery, &mut tx);
        s.switch_collection(Some("ideas".into()), &mut tx);
    }),
    ("gallery-collections", |s| {
        organization_scene(s);
        s.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
    }),
    ("gallery-performance", |s| {
        performance::scene(s);
        s.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
        s.appearance.settings.accent = theme::Accent::Teal;
    }),
    ("gallery-empty", |s| {
        library_scene(s);
        s.set_library_view(layout::LibraryView::Gallery, &mut Tx::default());
        s.search.edit.text = "No matching source".into();
    }),
    ("workspace-menu", |s| {
        library_scene(s);
        s.library.workspace_open = true;
    }),
    ("collections", organization_scene),
    ("workspace-editor", |s| {
        organization_scene(s);
        let workspace = s.library.workspaces[0].clone();
        s.edit_organization(
            crate::organization::Editor::WorkspaceEdit(workspace),
            &mut Tx::default(),
        );
    }),
    ("collection-editor", |s| {
        organization_scene(s);
        let collection = s.library.collections[0].clone();
        s.edit_organization(
            crate::organization::Editor::CollectionEdit(collection),
            &mut Tx::default(),
        );
    }),
    ("workspace-delete", |s| {
        organization_scene(s);
        let workspace = s.library.workspaces[0].clone();
        s.edit_organization(
            crate::organization::Editor::WorkspaceDelete(workspace),
            &mut Tx::default(),
        );
    }),
    ("workspace-research", |s| {
        library_scene(s);
        s.switch_workspace(Some("research".into()), &mut Tx::default());
    }),
    ("themes-paper", |s| {
        library_scene(s);
        s.set_theme_variant(theme::ThemeVariant::Paper);
    }),
    ("themes-slate", |s| {
        library_scene(s);
        s.set_theme_variant(theme::ThemeVariant::Slate);
    }),
    ("appearance", |s| {
        library_scene(s);
        s.page = Page::Settings;
    }),
    ("appearance-paper", |s| {
        library_scene(s);
        s.set_theme_variant(theme::ThemeVariant::Paper);
        s.page = Page::Settings;
    }),
    ("settings", |s| {
        library_scene(s);
        s.connection.session = None;
        s.local_library = Some(crate::Cache::local());
        s.page = Page::Settings;
    }),
    ("document-info", |s| {
        library_scene(s);
        s.library.documents[0].tags = vec!["Reading".into(), "Ideas".into()];
        s.toggle_info(&mut Tx::default());
    }),
    ("document-info-tags", |s| {
        library_scene(s);
        s.library.documents[0].tags = vec!["Reading".into()];
        s.toggle_info(&mut Tx::default());
        s.info.tag_catalog.insert(
            "personal".into(),
            vec![
                "Ideas".into(),
                "Meeting".into(),
                "Reading".into(),
                "Research".into(),
                "Writing".into(),
            ],
        );
        s.toggle_info_tags(&mut Tx::default());
    }),
    ("document-info-rename", |s| {
        library_scene(s);
        s.library.documents[0].title = "The Jensen Huang scandal is hardly over".into();
        s.toggle_info(&mut Tx::default());
        s.info.title = rune::TextEdit::new("The Jensen Huang scandal is hardly over — updated");
        s.info_title_changed(&mut Tx::default());
    }),
    ("reading-controls", |s| {
        library_scene(s);
        s.toggle_info(&mut Tx::default());
        s.info.appearance_open = true;
    }),
    ("source-unavailable", |s| {
        library_scene(s);
        s.reader.source_pending.insert("one:preview".into(), false);
        s.reader.sources.remove("one");
        s.update_source();
    }),
    ("source-preview", |s| {
        library_scene(s);
        s.reader.source_pending.insert("one:preview".into(), true);
        s.reader.sources.remove("one");
        s.update_source();
    }),
    ("source-empty", |s| {
        library_scene(s);
        s.reader.source = Some(String::new());
    }),
    ("source-not-downloaded", |s| {
        library_scene(s);
        s.reader.source = None;
        s.reader.error = Some("Reconnect to download this source.".into());
        s.reader.loading_reading = false;
        s.sync.offline = true;
    }),
    ("workspace-empty", |s| {
        library_scene(s);
        s.library.workspaces.push(client::Workspace {
            id: "empty".into(),
            name: "New workspace".into(),
            is_default: false,
            ..Default::default()
        });
        s.switch_workspace(Some("empty".into()), &mut Tx::default());
    }),
    ("long-title", |s| {
        library_scene(s);
        s.library.documents[0].title = "A quieter place to read: keeping the original context, examples, and unexpected connections that make a saved source worth returning to".into();
    }),
    ("scroll-performance", performance::scene),
    ("reader-minimap", crate::ui::reader_minimap::review_scene),
    ("large-library", performance::large_library_scene),
    ("offline", |s| {
        library_scene(s);
        s.sync.offline = true;
        s.sync.sync_status = "Offline · saved library".into();
    }),
];
