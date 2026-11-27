//! Private original snapshots and request receipts. Never persist expiring R2 URLs.
use super::*;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PENDING: usize = 64;
const MAX_PENDING_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct LocalIntake {
    pub id: String,
    pub workspace: String,
    pub path: PathBuf,
    pub error: Option<String>,
}

/// The intake journal has its own lock, separate from source copies, indexing,
/// and SQLite transactions. Accepting a drop only writes the queue metadata.
pub(crate) fn edit_local_intake<T>(
    base: Option<&Path>,
    edit: impl FnOnce(&mut Vec<LocalIntake>) -> Result<T>,
) -> Result<T> {
    let base = match base {
        Some(path) => prepare_base(path)?,
        None => prepare_base(&library_base()?)?,
    };
    let locks = base.join(".locks");
    private_directory(&locks)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(locks.join("local-import-intake.lock"))
        .map_err(|error| error.to_string())?;
    lock.lock_exclusive().map_err(|error| error.to_string())?;
    let _guard = AccountGuard(&lock);
    let path = base.join("local-import-intake.json");
    let previous = match read_private(&path) {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "[]".into(),
        Err(error) => return Err(error.to_string()),
    };
    let mut entries: Vec<LocalIntake> =
        serde_json::from_str(&previous).map_err(|error| error.to_string())?;
    let result = edit(&mut entries)?;
    if entries.len() > MAX_PENDING {
        return Err("The import queue is full. Retry or discard failed imports, or wait for active imports to finish.".into());
    }
    let current = serde_json::to_string(&entries).map_err(|error| error.to_string())?;
    if current != previous {
        write_durable_file(&path, current.as_bytes(), 0o600)?;
    }
    Ok(result)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Pending {
    pub id: String,
    pub workspace: String,
    pub file_name: String,
    pub mime_type: String,
    pub file_size: u64,
    pub sha256: String,
    #[serde(default)]
    pub analyze_image_locally: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_analysis: Option<crate::image_analysis::Analysis>,
    #[serde(default, alias = "pdf_text", skip_serializing_if = "Option::is_none")]
    pub extracted_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_reading: Option<crate::pdf_import::Metadata>,
    #[serde(default)]
    pub uploaded: bool,
    #[serde(default)]
    pub error: Option<String>,
}

impl Store {
    fn import_directory(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err("Invalid file import receipt.".into());
        }
        let root = self.directory.join("file-imports");
        private_directory(&root)?;
        let directory = root.join(id);
        reject_symlink(&directory)?;
        Ok(directory)
    }

    fn pending_imports_unlocked(&self) -> Result<Vec<Pending>> {
        let root = self.directory.join("file-imports");
        private_directory(&root)?;
        let mut pending = Vec::new();
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_id(&id) {
                continue;
            }
            let directory = self.import_directory(&id)?;
            let receipt = directory.join("receipt.json");
            if !receipt.exists() {
                // A crash before publishing a receipt never acknowledges an import.
                if directory.is_dir() {
                    fs::remove_dir_all(directory).map_err(|e| e.to_string())?;
                }
                continue;
            }
            let json = read_private(&receipt).map_err(|e| e.to_string())?;
            let value: Pending = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            if value.id != id || value.file_size > MAX_BYTES as u64 {
                return Err("Invalid staged file receipt.".into());
            }
            pending.push(value);
            if pending.len() > MAX_PENDING {
                return Err("Too many pending file imports.".into());
            }
        }
        pending.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(pending)
    }

    pub(crate) fn pending_imports(&self) -> Result<Vec<Pending>> {
        let _guard = self.guarded()?;
        self.pending_imports_unlocked()
    }

    fn write_import_receipt(&self, pending: &Pending) -> Result<()> {
        let directory = self.import_directory(&pending.id)?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(&directory).map_err(|e| e.to_string())?;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut temporary, pending).map_err(|e| e.to_string())?;
        temporary.as_file().sync_all().map_err(|e| e.to_string())?;
        temporary
            .persist(directory.join("receipt.json"))
            .map_err(|e| e.error.to_string())?;
        File::open(directory)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())
    }

    pub(crate) fn stage_import(&self, pending: &Pending, bytes: &[u8]) -> Result<()> {
        let _guard = self.guarded()?;
        let queued = self.pending_imports_unlocked()?;
        if bytes.is_empty()
            || bytes.len() > MAX_BYTES
            || pending.file_size != bytes.len() as u64
            || pending.sha256 != hash(bytes)
        {
            return Err("The file is empty, too large, or changed while importing.".into());
        }
        if queued.len() >= MAX_PENDING
            || queued.iter().map(|p| p.file_size).sum::<u64>() + pending.file_size
                > MAX_PENDING_BYTES
        {
            return Err(
                "The upload queue is full. Let existing files upload before adding more.".into(),
            );
        }
        let directory = self.import_directory(&pending.id)?;
        if directory.exists() {
            return Err("This file import already exists.".into());
        }
        private_directory(&directory)?;
        let result = (|| {
            let mut original = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(directory.join("original"))
                .map_err(|e| e.to_string())?;
            original
                .write_all(bytes)
                .and_then(|_| original.sync_all())
                .map_err(|e| e.to_string())?;
            self.write_import_receipt(pending)?;
            File::open(directory.parent().unwrap())
                .and_then(|f| f.sync_all())
                .map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(directory);
        }
        result
    }

    pub(crate) fn import_bytes(&self, pending: &Pending) -> Result<Vec<u8>> {
        let _guard = self.guarded()?;
        let path = self.import_directory(&pending.id)?.join("original");
        let mut bytes = Vec::new();
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|e| e.to_string())?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != pending.file_size || hash(&bytes) != pending.sha256 {
            return Err("The staged original changed. Import the file again.".into());
        }
        Ok(bytes)
    }

    pub(crate) fn update_import(&self, pending: &Pending) -> Result<()> {
        let _guard = self.guarded()?;
        self.write_import_receipt(pending)
    }

    pub(crate) fn retry_import(&self, id: &str) -> Result<()> {
        let _guard = self.guarded()?;
        if let Some(mut pending) = self.pending_imports_unlocked()?.into_iter().find(|p| p.id == id) {
            pending.error = None;
            self.write_import_receipt(&pending)?;
        }
        Ok(())
    }

    pub(crate) fn finish_import(&self, id: &str) -> Result<()> {
        let _guard = self.guarded()?;
        let directory = self.import_directory(id)?;
        if directory.exists() {
            fs::remove_dir_all(directory).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn discard_local_import(&self, base: Option<&Path>, id: &str) -> Result<()> {
        let _guard = self.guarded()?;
        if !self.is_local {
            return Err("Only local imports can be discarded.".into());
        }
        let directory = self.import_directory(id)?;
        let pending = self
            .pending_imports_unlocked()?
            .into_iter()
            .find(|file| file.id == id);
        if pending.as_ref().is_some_and(|file| file.error.is_none()) {
            return Err("This import is already in progress.".into());
        }
        // A staged receipt takes precedence over an intake receipt left over
        // from staging. Remove intake first so restart cannot replay it.
        edit_local_intake(base, |entries| {
            if pending.is_none()
                && entries
                    .iter()
                    .any(|entry| entry.id == id && entry.error.is_none())
            {
                return Err("This import is already in progress.".into());
            }
            entries.retain(|entry| entry.id != id);
            Ok(())
        })?;
        if pending.is_some() {
            fs::remove_dir_all(&directory).map_err(|error| error.to_string())?;
            sync_directory(&self.directory.join("file-imports"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pending() -> Pending {
        Pending {
            id: "file-request-12345678".into(),
            workspace: "work".into(),
            file_name: "a.md".into(),
            mime_type: "text/markdown".into(),
            file_size: 11,
            sha256: hash("hello world"),
            analyze_image_locally: false,
            image_analysis: None,
            extracted_text: None,
            pdf_reading: None,
            uploaded: false,
            error: None,
        }
    }
    #[test]
    fn file_import_snapshot_survives_restart_and_source_removal() {
        let root = tempfile::tempdir().unwrap();
        let value = pending();
        {
            let store = Store::open_at(root.path(), "https://a.convex.site", "a").unwrap();
            store.stage_import(&value, b"hello world").unwrap();
        }
        let store = Store::open_at(root.path(), "https://a.convex.site", "a").unwrap();
        assert_eq!(store.pending_imports().unwrap()[0].id, value.id);
        assert_eq!(store.import_bytes(&value).unwrap(), b"hello world");
        let other = Store::open_at(root.path(), "https://a.convex.site", "b").unwrap();
        assert!(other.pending_imports().unwrap().is_empty());
        store.finish_import(&value.id).unwrap();
        assert!(store.pending_imports().unwrap().is_empty());
    }
    #[test]
    fn file_import_rejects_tampering_and_account_erasure() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path(), "https://a.convex.site", "a").unwrap();
        let value = pending();
        store.stage_import(&value, b"hello world").unwrap();
        fs::write(
            store.import_directory(&value.id).unwrap().join("original"),
            "other bytes",
        )
        .unwrap();
        assert!(store.import_bytes(&value).is_err());
        let old = Store::open_at(root.path(), "https://a.convex.site", "a").unwrap();
        store.erase().unwrap();
        assert!(old.stage_import(&value, b"hello world").is_err());
        assert!(old.pending_imports().is_err());
    }
}
