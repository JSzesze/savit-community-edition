use super::*;
use crate::{client::OriginalFile, originals::Snapshot};

static SNAPSHOT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub(crate) const CACHE_BUDGET: u64 = 1024 * 1024 * 1024;
pub(crate) const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub(crate) struct OriginalStage {
    pub file: tempfile::NamedTempFile,
    generation: String,
}
pub(crate) fn valid(file: &OriginalFile) -> bool {
    valid_id(&file.document_id)
        && valid_id(&file.id)
        && file.version.len() == 64
        && file.version.bytes().all(|b| b.is_ascii_hexdigit())
        && file.file_name.len() <= 1024
        && file.mime_type.len() <= 256
        && file.size.is_none_or(|n| n <= i64::MAX as u64)
        && file
            .sha256
            .as_ref()
            .is_none_or(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub(crate) fn save_metadata(
    tx: &rusqlite::Transaction<'_>,
    document: &str,
    file: Option<&OriginalFile>,
) -> Result<()> {
    if let Some(file) = file {
        if file.document_id != document || !valid(file) {
            return Err("Invalid original-file metadata.".into());
        }
        let json = serde_json::to_string(file).map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO original_files(id,metadata) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET metadata=excluded.metadata,cached_hash=CASE WHEN json_extract(original_files.metadata,'$.version')=json_extract(excluded.metadata,'$.version') THEN original_files.cached_hash ELSE NULL END",params![document,json]).map_err(|e|e.to_string())?;
    } else {
        tx.execute("DELETE FROM original_files WHERE id=?1", [document])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn filename(file: &OriginalFile) -> String {
    let name = file
        .file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("Original");
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '/' | '\\'))
        .collect();
    let mut name = name;
    if name.len() > 150 {
        let suffix = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_owned())
            .filter(|ext| ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric()));
        let mut end = 128.min(name.len());
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        if let Some(ext) = suffix {
            name.push('.');
            name.push_str(&ext);
        }
    }
    if name.trim_matches('.').trim().is_empty() {
        "Original".into()
    } else {
        name
    }
}
fn mtime(metadata: &fs::Metadata) -> Option<i64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .try_into()
        .ok()
}

fn slides_preview_path(original_path: &Path) -> Option<PathBuf> {
    Some(original_path.parent()?.join("reader-preview").join(original_path.file_name()?))
}

impl Store {
    pub(super) fn read_verified_local_text(&self, id: &str, digest: &str) -> Result<Option<String>> {
        let metadata: Option<String> = self.connection
            .query_row("SELECT metadata FROM original_files WHERE id=?1", [id], |row| row.get(0))
            .optional()
            .map_err(|error| error.to_string())?;
        let Some(file) = metadata.as_deref().and_then(|json| serde_json::from_str::<OriginalFile>(json).ok()) else {
            return Ok(None);
        };
        if file.document_id != id || file.version != digest || file.sha256.as_deref() != Some(digest)
            || !matches!(file.mime_type.as_str(), "text/markdown" | "text/plain")
        {
            return Ok(None);
        }
        let Ok(path) = self.original_path(&file) else { return Ok(None); };
        let Some(size) = file.size.filter(|&size| size > 0 && size <= file_imports::MAX_BYTES as u64) else {
            return Ok(None);
        };
        if !fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file() && entry.len() == size) {
            return Ok(None);
        }
        let mut text = String::new();
        if OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path).and_then(|file| file.take(size + 1).read_to_string(&mut text)).is_err()
            || text.len() as u64 != size || hash(&text) != digest
        {
            return Ok(None);
        }
        Ok(Some(text))
    }

    fn original_path(&self, file: &OriginalFile) -> Result<PathBuf> {
        if !valid(file) {
            return Err("Invalid original file identity.".into());
        }
        let base = self.directory.join("originals");
        let document = base.join(&file.document_id);
        let version = document.join(&file.version);
        for path in [&base, &document, &version] {
            reject_symlink(path)?;
        }
        let path = version.join(filename(file));
        reject_symlink(&path)?;
        Ok(path)
    }

    pub(super) fn write_local_original(&self, file: &OriginalFile, bytes: &[u8]) -> Result<i64> {
        let path = self.original_path(file)?;
        let root = self.directory.join("originals");
        let document = root.join(&file.document_id);
        private_directory(&root)?;
        private_directory(&document)?;
        private_directory(path.parent().ok_or("Invalid original directory.")?)?;
        write_durable_file(&path, bytes, 0o400)?;
        sync_directory(&document)?;
        sync_directory(&root)?;
        sync_directory(&self.directory)?;
        mtime(&fs::metadata(path).map_err(|error| error.to_string())?)
            .ok_or_else(|| "Could not verify the saved original timestamp.".into())
    }

    pub(super) fn write_slides_preview(&self, file: &OriginalFile, bytes: &[u8]) -> Result<()> {
        let original = self.original_path(file)?;
        let path = slides_preview_path(&original).ok_or("Invalid slide preview path.")?;
        private_directory(path.parent().ok_or("Invalid slide preview directory.")?)?;
        write_durable_file(&path, bytes, 0o400)?;
        sync_directory(original.parent().ok_or("Invalid original directory.")?)
    }

    fn verified_original_path(
        &self, file: &OriginalFile, bytes: Option<u64>, modified: Option<i64>,
    ) -> Option<PathBuf> {
        self.original_path(file).ok().filter(|path| {
            fs::symlink_metadata(path).is_ok_and(|metadata| {
                metadata.file_type().is_file()
                    && Some(metadata.len()) == bytes
                    && mtime(&metadata) == modified
            })
        })
    }

    pub(crate) fn image_original_path(&self, document: &str, version: &str) -> Result<Option<PathBuf>> {
        let _guard = self.guarded()?;
        let row = self.connection.query_row(
            "SELECT o.metadata,o.bytes,o.modified_at FROM original_files o JOIN documents d ON d.id=o.id
             WHERE o.id=?1 AND d.trashed_at IS NULL AND o.cached_hash IS NOT NULL",
            [document],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(2)?)),
        ).optional().map_err(|error| error.to_string())?;
        Ok(row.and_then(|(json, bytes, modified)| {
            let file = serde_json::from_str::<OriginalFile>(&json).ok()?;
            if file.document_id != document || file.version != version || !file.mime_type.starts_with("image/") {
                return None;
            }
            self.verified_original_path(&file, bytes.and_then(|size| u64::try_from(size).ok()), modified)
        }))
    }

    pub(crate) fn load_originals(&self) -> Result<Vec<Snapshot>> {
        self.load_original_snapshots(None)
    }

    pub(crate) fn load_originals_for_document(&self, id: &str) -> Result<Vec<Snapshot>> {
        self.load_original_snapshots(Some(id))
    }

    fn load_original_snapshots(&self, id: Option<&str>) -> Result<Vec<Snapshot>> {
        let _guard = self.guarded()?;
        let sequence = SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let select = "SELECT o.metadata,o.pinned,o.cached_hash,o.bytes,o.modified_at,s.revision
                      FROM original_files o JOIN documents d ON d.id=o.id JOIN sidecar_sync s ON s.id=o.id
                      WHERE d.trashed_at IS NULL";
        let (sql, args) = match &id {
            Some(id) => (format!("{select} AND o.id=?1"), std::slice::from_ref(id)),
            None => (select.to_owned(), &[][..]),
        };
        let mut query = self.connection.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = query
            .query_map(rusqlite::params_from_iter(args), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<i64>>(3)?
                        .filter(|n| *n >= 0)
                        .map(|n| n as u64),
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut result = Vec::new();
        for row in rows {
            let (json, pinned, digest, bytes, modified, revision) =
                row.map_err(|e| e.to_string())?;
            if json.len() > 16384 {
                continue;
            }
            let Ok(file) = serde_json::from_str::<OriginalFile>(&json) else {
                continue;
            };
            if !valid(&file) {
                continue;
            }
            let local_path = digest.and_then(|_| self.verified_original_path(&file, bytes, modified));
            let preview_path = local_path.as_deref()
                .filter(|_| self.is_local && file.mime_type == crate::file_imports::SLIDES_MIME)
                .and_then(slides_preview_path)
                .filter(|path| path.parent().is_some_and(|directory| reject_symlink(directory).is_ok())
                    && fs::symlink_metadata(path).is_ok_and(|metadata| {
                        metadata.is_file() && (1..=file_imports::MAX_BYTES as u64).contains(&metadata.len())
                    }));
            result.push(Snapshot {
                file,
                revision,
                sequence,
                pinned,
                local_path,
                preview_path,
            });
        }
        Ok(result)
    }
    pub(crate) fn pin_original(&mut self, file: &OriginalFile, pin: bool) -> Result<()> {
        let _guard = self.guarded()?;
        let changed=self.connection.execute("UPDATE original_files SET pinned=?1 WHERE id=?2 AND json_extract(metadata,'$.version')=?3",params![pin,file.document_id,file.version]).map_err(|e|e.to_string())?;
        if changed != 1 {
            return Err("This original changed. Sync and try again.".into());
        }
        Ok(())
    }
    pub(crate) fn touch_original(&self, file: &OriginalFile) -> Result<()> {
        let _guard = self.guarded()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis() as i64;
        self.connection.execute("UPDATE original_files SET accessed_at=?1 WHERE id=?2 AND json_extract(metadata,'$.version')=?3",params![now,file.document_id,file.version]).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub(crate) fn stage_original(&self, file: &OriginalFile) -> Result<OriginalStage> {
        let _guard = self.guarded()?;
        if !valid(file) {
            return Err("Invalid original file identity.".into());
        }
        let staging = self.directory.join(".original-staging");
        private_directory(&staging)?;
        let staged = tempfile::Builder::new()
            .prefix("download-")
            .tempfile_in(staging)
            .map_err(|e| e.to_string())?;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        Ok(OriginalStage {
            file: staged,
            generation: self.generation.clone(),
        })
    }
    pub(crate) fn commit_original(
        &mut self,
        file: &OriginalFile,
        staged: OriginalStage,
        bytes: u64,
        digest: &str,
    ) -> Result<()> {
        let _guard = self.guarded()?;
        if staged.generation != self.generation
            || bytes > MAX_FILE_BYTES
            || staged
                .file
                .as_file()
                .metadata()
                .map_err(|e| e.to_string())?
                .len()
                != bytes
            || digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || file.size.is_some_and(|n| n != bytes)
            || file
                .sha256
                .as_ref()
                .is_some_and(|h| !h.eq_ignore_ascii_case(digest))
        {
            return Err(
                "The original file could not be verified. Try downloading it again.".into(),
            );
        }
        let matches:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM original_files o JOIN documents d ON d.id=o.id WHERE o.id=?1 AND json_extract(o.metadata,'$.version')=?2 AND d.trashed_at IS NULL)",params![file.document_id,file.version],|r|r.get(0)).map_err(|e|e.to_string())?;
        if !matches {
            return Err("This original changed or was removed while downloading.".into());
        }
        let path = self.original_path(file)?;
        let root = self.directory.join("originals");
        private_directory(&root)?;
        private_directory(&root.join(&file.document_id))?;
        private_directory(path.parent().unwrap())?;
        staged
            .file
            .as_file()
            .sync_all()
            .map_err(|e| e.to_string())?;
        staged
            .file
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o400))
            .map_err(|e| e.to_string())?;
        staged
            .file
            .persist(&path)
            .map_err(|e| e.error.to_string())?;
        File::open(path.parent().unwrap())
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())?;
        let modified = mtime(&fs::metadata(&path).map_err(|e| e.to_string())?)
            .ok_or("Could not verify the cached file timestamp.")?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis() as i64;
        self.connection.execute("UPDATE original_files SET cached_hash=?1,bytes=?2,modified_at=?3,accessed_at=?4 WHERE id=?5 AND json_extract(metadata,'$.version')=?6",params![digest,bytes as i64,modified,now,file.document_id,file.version]).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub(crate) fn trim_originals(&self, protected: Option<&str>, budget: u64) -> Result<()> {
        let _guard = self.guarded()?;
        let mut query=self.connection.prepare("SELECT metadata,bytes FROM original_files WHERE pinned=0 AND cached_hash IS NOT NULL ORDER BY accessed_at,id").map_err(|e|e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut total: u64 = rows.iter().map(|r| r.1).sum();
        for (json, bytes) in rows {
            if total <= budget {
                break;
            }
            let Ok(file) = serde_json::from_str::<OriginalFile>(&json) else {
                continue;
            };
            if Some(file.document_id.as_str()) == protected {
                continue;
            }
            let path = self.original_path(&file)?;
            if path.exists() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            self.connection.execute("UPDATE original_files SET cached_hash=NULL,bytes=NULL,modified_at=NULL WHERE id=?1",[&file.document_id]).map_err(|e|e.to_string())?;
            total = total.saturating_sub(bytes);
        }
        Ok(())
    }
    pub(super) fn cleanup_original_versions(
        &self,
        document: &str,
        current: Option<&OriginalFile>,
    ) -> Result<()> {
        if !valid_id(document) {
            return Err("Invalid document ID.".into());
        }
        let root = self.directory.join("originals");
        reject_symlink(&root)?;
        let dir = root.join(document);
        reject_symlink(&dir)?;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if current.is_some_and(|f| entry.file_name().to_str() == Some(f.version.as_str())) {
                    continue;
                }
                let path = entry.path();
                reject_symlink(&path)?;
                if path.is_dir() {
                    fs::remove_dir_all(path).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
}
