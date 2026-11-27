//! A deterministic, entirely local reader workload for comparing render cost.
use crate::{Document, State};

pub fn scene(state: &mut State) {
    super::library_scene(state);
    // The demo workload uses no credentials or device preferences.
    state.error = None;
    state.connection.busy = false;
    state.sync.syncing = false;
    state.sync.offline = false;
    state.reader.sources.clear();
    state.reader.source_order.clear();
    state.reader.selected = None;
    state.images = None;
    let title = "Reading well in a world of abundant information";
    let mut source =
        format!("# {title}\n\nA representative saved source for measuring reader rendering.\n\n");
    for section in 1..=24 {
        source.push_str(&format!("## {section}. Make room for a useful idea\n\n"));
        source.push_str("Good reading takes place at the meeting point of attention and curiosity. A saved article is useful when its original context remains close at hand: the example that explained an unfamiliar idea, the qualification that changed its meaning, and the question that invited a second reading. Keeping the source makes those details available without reconstructing them from memory.\n\n");
        source.push_str("A reliable library should feel quiet while it does its work. Return to a passage, follow a reference, or compare two explanations at your own pace. **Clear structure** and *comfortable typography* let the argument carry the experience, while `small technical details` remain readable alongside ordinary prose.\n\n");
        source.push_str("- Save the source with enough context to understand it later.\n- Read the example before deciding whether the claim applies.\n- Keep the distinction between an observation and an interpretation.\n\n> Attention is a practical habit: pause long enough to notice what the author actually says.\n\n");
        if section % 4 == 0 {
            source.push_str("### Compare the choices\n\n| Approach | Strength | Consideration |\n| --- | --- | --- |\n| Read locally | Immediate access | Save the source first |\n| Return to the original | Full context | A connection may be needed |\n\n```rust\nfn reading_time(words: usize) -> usize {\n    words.div_ceil(220)\n}\n```\n\nSee the [reference material](https://example.com/reference) for another example.\n\n");
        }
    }
    state.library.documents = (0..197)
        .map(|index| Document {
            id: format!("performance-{index:03}"),
            title: if index == 0 {
                title.into()
            } else {
                format!(
                    "Saved source {index:03}: observations, examples, and ideas worth returning to"
                )
            },
            kind: ["web_article", "youtube", "audio_recording", "text_document"][index % 4].into(),
            source_key: "performance-v1".into(),
            created_at: 1794488400000 - index as i64 * 86400000,
            updated_at: 1794488400000,
            source_url: Some("https://example.com/reading".into()),
            ..Default::default()
        })
        .collect();
    for document in &state.library.documents {
        let body = if document.id == "performance-000" {
            source.clone()
        } else {
            format!(
                "# {}\n\nThis source is already saved locally for this benchmark.",
                document.title
            )
        };
        state
            .reader
            .sources
            .insert(document.id.clone(), (document.source_key.clone(), body));
    }
    state.select("performance-000".into());
    state.restore_reading(&mut rune::Tx::default());
}

/// Native acceptance scene with mixed-height rows and a fully cached large library.
pub fn large_library_scene(state: &mut State) {
    scene(state);
    let first = state.library.documents[0].clone();
    for index in state.library.documents.len()..5000 {
        let document = Document {
            id: format!("performance-{index:03}"),
            title: format!(
                "Saved source {index:03}: observations, examples, and ideas worth returning to"
            ),
            source_url: Some("https://example.com/reading".into()),
            created_at: first.created_at - index as i64 * 86_400_000,
            ..first.clone()
        };
        state.reader.sources.insert(
            document.id.clone(),
            (
                document.source_key.clone(),
                format!(
                    "# {}\n\nThis source is already saved locally for this benchmark.",
                    document.title
                ),
            ),
        );
        state.library.documents.push(document);
    }
    for (index, document) in state.library.documents.iter_mut().enumerate() {
        if index % 2 == 1 {
            document.source_url = None;
        }
    }
}
