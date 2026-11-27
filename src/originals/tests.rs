use super::*;
use crate::{
    Document,
    client::{AiDocument, Annotations, Sidecar},
};
use std::io::Cursor;
const CONTENT: &[u8] = b"An original PDF fixture\n";
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn fixture() -> (tempfile::TempDir, Cache, OriginalFile) {
    let root = tempfile::tempdir().unwrap();
    let cache = Cache {
        api: "https://example.convex.site".into(),
        user: "owner".into(),
        root: Some(root.path().into()),
    };
    let file = OriginalFile {
        document_id: "file-doc".into(),
        id: "source-file".into(),
        version: "a".repeat(64),
        file_name: "Report.pdf".into(),
        mime_type: "application/pdf".into(),
        size: Some(CONTENT.len() as u64),
        sha256: Some(hash(CONTENT)),
    };
    cache
        .access(&|| true, |s| {
            s.upsert_documents(&[Document {
                id: file.document_id.clone(),
                source_key: "source-1".into(),
                sidecar_revision: "r1".into(),
                ..Default::default()
            }])?;
            s.save_source(&file.document_id, "source-1", "Immutable extracted source")?;
            s.save_sidecar(&sidecar(&file, "r1"))?;
            Ok(())
        })
        .unwrap();
    (root, cache, file)
}
fn sidecar(file: &OriginalFile, revision: &str) -> Sidecar {
    Sidecar {
        id: file.document_id.clone(),
        source_key: "source-1".into(),
        revision: revision.into(),
        notes_text: "My note".into(),
        notes_html: None,
        original: Some(file.clone()),
        book_outline: Vec::new(),
        book_cover_start: None,
        pdf_reading: None,
        ai: AiDocument {
            id: file.document_id.clone(),
            source_key: "source-1".into(),
            cleaned_transcript_included: Some(true),
            ..Default::default()
        },
        annotations: Annotations {
            document_id: file.document_id.clone(),
            source_key: "source-1".into(),
            ..Default::default()
        },
    }
}
fn save(cache: &Cache, file: &OriginalFile) {
    let stage = cache
        .access(&|| true, |s| s.stage_original(file))
        .unwrap()
        .unwrap();
    let (stage, n, digest) = stream(
        Cursor::new(CONTENT),
        stage,
        file.size,
        file.sha256.as_deref(),
        &|| true,
        &|_, _| {},
    )
    .unwrap();
    cache
        .access(&|| true, |s| s.commit_original(file, stage, n, &digest))
        .unwrap();
}
fn request(file: &OriginalFile, open: bool, pin: Option<bool>) -> Request {
    Request {
        document: file.document_id.clone(),
        version: file.version.clone(),
        serial: 1,
        open,
        pin,
    }
}
#[test]
fn verified_original_reopens_offline_without_requesting_a_ticket_and_preserves_source() {
    let (_root, cache, file) = fixture();
    save(&cache, &file);
    let result = run_with_ticket(
        &cache,
        &file,
        &request(&file, true, None),
        false,
        &|| true,
        &|_, _| {},
        &|| panic!("cached original requested network"),
    )
    .unwrap();
    assert_eq!(
        std::fs::read(result[0].local_path.as_ref().unwrap()).unwrap(),
        CONTENT
    );
    cache
        .access(&|| true, |s| {
            assert_eq!(
                s.read_source(&file.document_id)?.as_deref(),
                Some("Immutable extracted source")
            );
            Ok(())
        })
        .unwrap();
}
#[test]
fn truncated_excess_corrupt_and_cancelled_downloads_never_publish() {
    let (_root, cache, file) = fixture();
    for (bytes, size, digest, active) in [
        (CONTENT, Some(100), None, true),
        (CONTENT, Some(2), None, true),
        (CONTENT, file.size, Some("00"), true),
        (CONTENT, file.size, None, false),
    ] {
        let stage = cache
            .access(&|| true, |s| s.stage_original(&file))
            .unwrap()
            .unwrap();
        let path = stage.file.path().to_owned();
        assert!(
            stream(
                Cursor::new(bytes),
                stage,
                size,
                digest,
                &|| active,
                &|_, _| {}
            )
            .is_err()
        );
        assert!(!path.exists());
        assert!(
            cache
                .access(&|| true, |s| s.load_originals())
                .unwrap()
                .unwrap()[0]
                .local_path
                .is_none()
        );
    }
}
#[test]
fn pin_is_durable_and_excludes_original_from_eviction() {
    let (_root, cache, file) = fixture();
    save(&cache, &file);
    cache
        .access(&|| true, |s| {
            s.pin_original(&file, true)?;
            s.trim_originals(None, 0)?;
            Ok(())
        })
        .unwrap();
    let rows = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap();
    assert!(rows[0].pinned && rows[0].local_path.is_some());
    cache
        .access(&|| true, |s| {
            s.pin_original(&file, false)?;
            s.trim_originals(None, 0)?;
            Ok(())
        })
        .unwrap();
    let rows = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap();
    assert!(!rows[0].pinned && rows[0].local_path.is_none());
}
#[test]
fn offline_pin_saves_intent_and_offline_open_explains_missing_file() {
    let (_root, cache, file) = fixture();
    let rows = run_with_ticket(
        &cache,
        &file,
        &request(&file, false, Some(true)),
        false,
        &|| true,
        &|_, _| {},
        &|| panic!("offline pin used network"),
    )
    .unwrap();
    assert!(rows[0].pinned && rows[0].local_path.is_none());
    assert!(
        run_with_ticket(
            &cache,
            &file,
            &request(&file, true, None),
            false,
            &|| true,
            &|_, _| {},
            &|| panic!("offline open used network")
        )
        .is_err()
    );
}
#[test]
fn changed_original_rejects_inflight_commit_preserves_pin_and_cleans_old_version() {
    let (_root, cache, file) = fixture();
    save(&cache, &file);
    let old = cache
        .access(&|| true, |s| {
            s.pin_original(&file, true)?;
            s.stage_original(&file)
        })
        .unwrap()
        .unwrap();
    let (stage, n, digest) = stream(
        Cursor::new(CONTENT),
        old,
        file.size,
        file.sha256.as_deref(),
        &|| true,
        &|_, _| {},
    )
    .unwrap();
    let mut next = file.clone();
    next.version = "b".repeat(64);
    cache
        .access(&|| true, |s| {
            s.save_sidecar(&sidecar(&next, "r1"))?;
            assert!(s.commit_original(&file, stage, n, &digest).is_err());
            let rows = s.load_originals()?;
            assert!(rows[0].pinned && rows[0].local_path.is_none());
            Ok(())
        })
        .unwrap();
}
#[test]
fn logout_rejects_download_from_previous_cache_generation() {
    let (_root, cache, file) = fixture();
    let stage = cache
        .access(&|| true, |s| s.stage_original(&file))
        .unwrap()
        .unwrap();
    let (stage, n, digest) = stream(
        Cursor::new(CONTENT),
        stage,
        file.size,
        file.sha256.as_deref(),
        &|| true,
        &|_, _| {},
    )
    .unwrap();
    cache.erase().unwrap();
    cache
        .access(&|| true, |s| {
            assert!(s.commit_original(&file, stage, n, &digest).is_err());
            assert!(s.load_originals()?.is_empty());
            Ok(())
        })
        .unwrap();
}
#[test]
fn cache_detects_deleted_or_changed_file_and_refuses_symlink() {
    let (_root, cache, file) = fixture();
    save(&cache, &file);
    let path = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap()[0]
        .local_path
        .clone()
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", &path).unwrap();
    assert!(
        cache
            .access(&|| true, |s| s.load_originals())
            .unwrap()
            .unwrap()[0]
            .local_path
            .is_none()
    );
    let stage = cache
        .access(&|| true, |s| s.stage_original(&file))
        .unwrap()
        .unwrap();
    let (stage, n, digest) = stream(
        Cursor::new(CONTENT),
        stage,
        file.size,
        file.sha256.as_deref(),
        &|| true,
        &|_, _| {},
    )
    .unwrap();
    assert!(
        cache
            .access(&|| true, |s| s.commit_original(&file, stage, n, &digest))
            .is_err()
    );
}
#[test]
fn descriptors_for_large_files_do_not_block_summary_and_note_seeding() {
    let (_root, cache, mut file) = fixture();
    file.size = Some(3 * 1024 * 1024 * 1024);
    cache
        .access(&|| true, |s| {
            assert!(s.save_sidecar(&sidecar(&file, "r1"))?);
            assert!(s.read_ai(&file.document_id)?.is_some());
            Ok(())
        })
        .unwrap();
    let stage = cache
        .access(&|| true, |s| s.stage_original(&file))
        .unwrap()
        .unwrap();
    assert!(
        stream(
            Cursor::new(CONTENT),
            stage,
            file.size,
            None,
            &|| true,
            &|_, _| {}
        )
        .is_err()
    );
}

#[test]
fn stale_tickets_and_invalid_download_hosts_are_rejected_before_network() {
    let (_root, cache, file) = fixture();
    for kind in ["owner", "version", "host", "expired"] {
        let mut ticket = client::OriginalTicket {
            user_id: cache.user.clone(),
            file: file.clone(),
            url: "http://localhost/private".into(),
            expires_at: u64::MAX,
        };
        match kind {
            "owner" => ticket.user_id = "other".into(),
            "version" => ticket.file.version = "b".repeat(64),
            "expired" => ticket.expires_at = 0,
            _ => {}
        }
        assert!(
            run_with_ticket(
                &cache,
                &file,
                &request(&file, true, None),
                true,
                &|| true,
                &|_, _| {},
                &|| Ok(ticket.clone())
            )
            .is_err()
        );
        assert!(
            cache
                .access(&|| true, |s| s.load_originals())
                .unwrap()
                .unwrap()[0]
                .local_path
                .is_none()
        );
    }
}
#[test]
fn newer_file_generation_preserves_latest_pin_and_ignores_stale_completion() {
    let (_root, cache, file) = fixture();
    let snapshots = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap();
    let mut state = State::default();
    state.library.documents = vec![Document {
        id: file.document_id.clone(),
        sidecar_revision: "r1".into(),
        ..Default::default()
    }];
    state.original_snapshots(snapshots.clone());
    let mut tx = Tx::default();
    state.request_original(file.document_id.clone(), false, Some(true), &mut tx);
    let old = state.originals.entries[&file.document_id]
        .request
        .clone()
        .unwrap();
    state.original_snapshots(snapshots.clone());
    assert!(state.originals.entries[&file.document_id].snapshot.pinned);
    let mut newer = snapshots[0].clone();
    newer.file.version = "b".repeat(64);
    state.original_snapshots(vec![newer]);
    let entry = &state.originals.entries[&file.document_id];
    assert!(entry.snapshot.pinned);
    assert_eq!(entry.pin_after, Some(true));
    state.original_finished(old, Ok(snapshots), &mut tx);
    assert_eq!(
        state.originals.entries[&file.document_id]
            .snapshot
            .file
            .version,
        "b".repeat(64)
    );
}
#[test]
fn path_like_filename_is_saved_only_in_its_owned_version_directory() {
    let (_root, cache, mut file) = fixture();
    file.file_name = "../../outside.pdf".into();
    cache
        .access(&|| true, |s| s.save_sidecar(&sidecar(&file, "r1")))
        .unwrap();
    save(&cache, &file);
    let row = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap()
        .remove(0);
    let path = row.local_path.unwrap();
    assert_eq!(path.file_name().unwrap(), "outside.pdf");
    assert_eq!(
        path.parent().unwrap().file_name().unwrap(),
        file.version.as_str()
    );
    assert_eq!(
        path.parent()
            .unwrap()
            .parent()
            .unwrap()
            .file_name()
            .unwrap(),
        file.document_id.as_str()
    );
}

#[test]
fn out_of_order_snapshots_do_not_hide_a_completed_download() {
    let (_root, cache, file) = fixture();
    let before = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap();
    save(&cache, &file);
    let after = cache
        .access(&|| true, |s| s.load_originals())
        .unwrap()
        .unwrap();
    let mut state = State::default();
    state.library.documents = vec![Document {
        id: file.document_id.clone(),
        sidecar_revision: "r1".into(),
        ..Default::default()
    }];
    state.original_snapshots(after);
    state.original_snapshots(before);
    assert!(
        state.originals.entries[&file.document_id]
            .snapshot
            .local_path
            .is_some()
    );
    cache
        .access(&|| true, |s| s.trim_originals(None, 0))
        .unwrap();
    state.original_snapshots(
        cache
            .access(&|| true, |s| s.load_originals())
            .unwrap()
            .unwrap(),
    );
    assert!(
        state.originals.entries[&file.document_id]
            .snapshot
            .local_path
            .is_none()
    );
}

#[test]
fn context_menu_original_queues_the_target_without_navigating_and_disables_offline_misses() {
    let (_root, cache, file) = fixture();
    let mut state = State::default();
    state.library.documents = vec![Document {
        id: file.document_id.clone(),
        sidecar_revision: "r1".into(),
        ..Default::default()
    }];
    state.reader.selected = Some("another-document".into());
    state.original_snapshots(
        cache
            .access(&|| true, |s| s.load_originals())
            .unwrap()
            .unwrap(),
    );
    let mut tx = Tx::default();
    crate::menus::DocumentAction::Original.run(&mut state, &file.document_id, &mut tx);
    assert_eq!(state.reader.selected.as_deref(), Some("another-document"));
    let entry = &state.originals.entries[&file.document_id];
    assert!(entry.busy && entry.request.as_ref().unwrap().open);
    assert!(!state.can_open_original(&file.document_id));
    state
        .originals
        .entries
        .get_mut(&file.document_id)
        .unwrap()
        .busy = false;
    state.sync.offline = true;
    assert!(!state.can_open_original(&file.document_id));
    save(&cache, &file);
    state.original_snapshots(
        cache
            .access(&|| true, |s| s.load_originals())
            .unwrap()
            .unwrap(),
    );
    assert!(state.can_open_original(&file.document_id));
}
