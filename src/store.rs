//! On-device library storage for local documents and cached cloud accounts.
//! Markdown stores source content; SQLite keeps metadata and a rebuildable index.
//!
//! All disk operations belong on workers. Each operation holds the library's
//! advisory lock briefly; network requests must never run while this lock is held.

use crate::client::{Document, Workspace};
use fs2::FileExt;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, String>;
const SCHEMA_VERSION: i64 = 24;
pub(crate) const LOCAL_WORKSPACE_ID: &str = "local";
pub(crate) const LOCAL_LIBRARY_USER_ID: &str = "local";
pub(crate) mod annotation_journal;
pub(crate) mod file_imports;
mod local;
mod local_annotations;
mod local_links;
mod local_organization;
pub(crate) mod originals;
mod search_palette;
mod semantic_search;
mod x_sources;
pub(crate) use originals::OriginalStage;
static GENERATION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct Store {
    connection: Connection,
    directory: PathBuf,
    lock: File,
    generation: String,
    is_local: bool,
}

struct AccountGuard<'a>(&'a File);
impl Drop for AccountGuard<'_> {
    fn drop(&mut self) {
        let _ = FileExt::unlock(self.0);
    }
}

pub(crate) fn hash(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn private_directory(path: &Path) -> Result<()> {
    reject_symlink(path)?;
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    reject_symlink(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

fn reject_symlink(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err("The local library contains an unexpected symbolic link.".into());
    }
    Ok(())
}

fn read_private(path: &Path) -> std::io::Result<String> {
    let mut text = String::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?
        .read_to_string(&mut text)?;
    Ok(text)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn namespace(api_origin: &str, user_id: &str) -> Result<String> {
    if api_origin.is_empty() || user_id.is_empty() {
        return Err("An API origin and account ID are required for local storage.".into());
    }
    // Length prefixes make the pair unambiguous even if inputs contain separators.
    Ok(hash(format!(
        "{}:{api_origin}{}:{user_id}",
        api_origin.len(),
        user_id.len()
    )))
}

pub(crate) fn library_base() -> Result<PathBuf> {
    crate::profile::data_directory()
        .ok_or_else(|| "Could not locate Application Support for the local library.".into())
}

fn prepare_base(base: &Path) -> Result<PathBuf> {
    private_directory(base)?;
    // macOS's /var and /tmp are system symlinks. Canonicalize the supplied
    // root once; all app-owned descendants still reject symbolic links.
    fs::canonicalize(base).map_err(|error| error.to_string())
}

fn sync_directory(directory: &Path) -> Result<()> {
    File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())
}

fn write_durable_file(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let directory = path.parent().ok_or("Invalid local file path.")?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    temporary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(mode))
        .map_err(|error| error.to_string())?;
    temporary
        .write_all(bytes)
        .and_then(|_| temporary.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    // Replace a damaged destination entry atomically without following it.
    temporary.persist(path).map_err(|error| error.error.to_string())?;
    sync_directory(directory)
}

fn row_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<Document> {
    Ok(Document {
        id: row.get(0)?,
        title: row.get(1)?,
        kind: row.get(2)?,
        source_url: row.get(3)?,
        thumbnail_url: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        source_key: row.get(7)?,
        workspace_id: row.get(8)?,
        tags: serde_json::from_str(&row.get::<_, String>(9)?).unwrap_or_default(),
        trashed_at: row.get(10)?,
        sidecar_revision: row.get(11)?,
        cover_source_url: row.get(12)?,
        source_kind: row.get(13)?,
        x_content: row.get::<_, Option<String>>(14)?.and_then(|value| serde_json::from_str(&value).ok()),
        link_description: row.get(15)?,
    })
}

fn same_metadata(a: &Document, b: &Document) -> bool {
    if a.sidecar_revision != b.sidecar_revision {
        return false;
    }
    a.trashed_at == b.trashed_at
        && a.tags == b.tags
        && a.title == b.title
        && a.kind == b.kind
        && a.source_url == b.source_url
        && a.link_description == b.link_description
        && a.source_kind == b.source_kind
        && a.thumbnail_url == b.thumbnail_url
        && a.cover_source_url == b.cover_source_url
        && a.x_content == b.x_content
        && a.created_at == b.created_at
        && a.updated_at == b.updated_at
        && a.source_key == b.source_key
        && a.workspace_id == b.workspace_id
}

const DOCUMENT_COLUMNS: &str = "id, title, kind, source_url, thumbnail_url, created_at, updated_at, source_key, workspace_id, tags, trashed_at, sidecar_revision, cover_source_url, source_kind, x_content, link_description";

fn upsert_document(transaction: &rusqlite::Transaction<'_>, doc: &Document) -> Result<()> {
    let tags = serde_json::to_string(&doc.tags).map_err(|error| error.to_string())?;
    let x_content = doc.x_content.as_ref().map(serde_json::to_string).transpose()
        .map_err(|error| error.to_string())?;
    transaction.execute(
        "INSERT INTO documents(id,title,kind,source_url,thumbnail_url,created_at,updated_at,source_key,workspace_id,tags,trashed_at,sidecar_revision,cover_source_url,source_kind,x_content,link_description)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
         ON CONFLICT(id) DO UPDATE SET title=excluded.title,kind=excluded.kind,
           source_url=excluded.source_url,thumbnail_url=excluded.thumbnail_url,cover_source_url=excluded.cover_source_url,source_kind=excluded.source_kind,
           x_content=excluded.x_content,link_description=excluded.link_description,
           created_at=excluded.created_at,updated_at=excluded.updated_at,
           source_hash=CASE WHEN documents.source_key=excluded.source_key THEN documents.source_hash ELSE NULL END,
           source_bytes=CASE WHEN documents.source_key=excluded.source_key THEN documents.source_bytes ELSE NULL END,
           source_key=excluded.source_key,workspace_id=excluded.workspace_id,tags=excluded.tags,trashed_at=excluded.trashed_at,sidecar_revision=excluded.sidecar_revision",
        params![doc.id,doc.title,doc.kind,doc.source_url,doc.thumbnail_url,doc.created_at,doc.updated_at,doc.source_key,doc.workspace_id,tags,doc.trashed_at,doc.sidecar_revision,doc.cover_source_url,doc.source_kind,x_content,doc.link_description],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

fn index_source(
    transaction: &rusqlite::Transaction<'_>,
    id: &str,
    source_key: &str,
    title: &str,
    content: &str,
    digest: &str,
) -> Result<()> {
    transaction
        .execute(
            "UPDATE documents SET source_hash=?1,source_bytes=?2 WHERE id=?3 AND source_key=?4",
            params![digest, content.len() as i64, id, source_key],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM source_search WHERE id=?1", [id])
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO source_search(id,title,body) VALUES(?1,?2,?3)",
            params![id, title, content],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

impl Store {
    pub fn open(api_origin: &str, user_id: &str) -> Result<Self> {
        Self::open_at(&library_base()?, api_origin, user_id)
    }

    /// Injectable cache root for tests. Accounts and deployments remain isolated
    /// inside this directory exactly as in the real Application Support folder.
    pub fn open_at(base: &Path, api_origin: &str, user_id: &str) -> Result<Self> {
        let account = namespace(api_origin, user_id)?;
        let accounts = prepare_base(base)?.join("accounts");
        private_directory(&accounts)?;
        Self::open_library(&accounts, &account, false)
    }

    pub(crate) fn open_local(base: Option<&Path>) -> Result<Self> {
        let base = match base {
            Some(base) => prepare_base(base)?,
            None => prepare_base(&library_base()?)?,
        };
        Self::open_library(&base, "local-library", true)
    }

    fn open_library(root: &Path, name: &str, is_local: bool) -> Result<Self> {
        let locks = root.join(".locks");
        private_directory(&locks)?;
        // Keep locks outside the library directory so cache erasure does not
        // replace the inode used by old and new account handles.
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(locks.join(format!("{name}.lock")))
            .map_err(|e| e.to_string())?;
        lock.lock_exclusive().map_err(|e| e.to_string())?;
        let guard = AccountGuard(&lock);
        let directory = root.join(name);
        let new_directory = !directory.exists();
        private_directory(&directory)?;
        private_directory(&directory.join("documents"))?;
        if is_local && new_directory {
            sync_directory(root)?;
        }
        let marker = directory.join(".generation");
        reject_symlink(&marker)?;
        let generation = match read_private(&marker) {
            Ok(value) if !value.is_empty() => value,
            _ => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_nanos();
                let value = hash(format!(
                    "{now}:{}:{}",
                    std::process::id(),
                    GENERATION_SEQUENCE.fetch_add(1, Ordering::Relaxed)
                ));
                let mut file = tempfile::Builder::new()
                    .prefix(".generation-")
                    .tempfile_in(&directory)
                    .map_err(|e| e.to_string())?;
                file.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o600))
                    .map_err(|e| e.to_string())?;
                file.write_all(value.as_bytes())
                    .and_then(|_| file.as_file().sync_all())
                    .map_err(|e| e.to_string())?;
                file.persist(&marker).map_err(|e| e.error.to_string())?;
                File::open(&directory)
                    .and_then(|file| file.sync_all())
                    .map_err(|e| e.to_string())?;
                value
            }
        };
        let database_path = directory.join("library.sqlite");
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&database_path)
            .map_err(|e| e.to_string())?;
        fs::set_permissions(&database_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        let connection = Connection::open_with_flags(
            &database_path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|e| e.to_string())?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
            )
            .map_err(|e| e.to_string())?;
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if version > SCHEMA_VERSION {
            return Err("This local library was created by a newer version of Savit.".into());
        }
        // Current libraries need no schema write transaction on every cache
        // access. Older installs still migrate under the account lock.
        if version == 0 {
            connection
                .execute_batch(
                    "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS documents (
               id TEXT PRIMARY KEY, title TEXT NOT NULL, kind TEXT NOT NULL,
               source_url TEXT, thumbnail_url TEXT, created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL, source_key TEXT NOT NULL,
               source_hash TEXT, source_bytes INTEGER
             );
             CREATE INDEX IF NOT EXISTS documents_created ON documents(created_at DESC, id);
             CREATE VIRTUAL TABLE IF NOT EXISTS source_search USING fts5(id UNINDEXED, title, body);
             COMMIT;",
                )
                .map_err(|e| e.to_string())?;
        }
        if version < 2 {
            connection.execute_batch(
                "BEGIN IMMEDIATE;
                 ALTER TABLE documents ADD COLUMN workspace_id TEXT;
                 CREATE TABLE IF NOT EXISTS library_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 PRAGMA user_version=2;
                 COMMIT;"
            ).map_err(|e| e.to_string())?;
        }
        if version < 3 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN tags TEXT NOT NULL DEFAULT '[]'; PRAGMA user_version=3; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 4 {
            connection.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS confirmed_deletions (id TEXT PRIMARY KEY); PRAGMA user_version=4; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 5 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN trashed_at INTEGER; PRAGMA user_version=5; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 6 {
            connection.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS ai_derivatives (id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE, source_key TEXT NOT NULL, metadata TEXT NOT NULL); PRAGMA user_version=6; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 7 {
            connection.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS annotation_cache (id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE, source_key TEXT NOT NULL, metadata TEXT NOT NULL); PRAGMA user_version=7; COMMIT;")
                .map_err(|e|e.to_string())?;
        }
        if version < 8 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN sidecar_revision TEXT NOT NULL DEFAULT ''; CREATE TABLE sidecar_sync (id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE, source_key TEXT NOT NULL, revision TEXT NOT NULL, notes_text TEXT NOT NULL, notes_html TEXT); PRAGMA user_version=8; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 9 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE sidecar_sync ADD COLUMN has_original INTEGER NOT NULL DEFAULT 0; CREATE TABLE original_files(id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE, metadata TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, cached_hash TEXT, bytes INTEGER, modified_at INTEGER, accessed_at INTEGER NOT NULL DEFAULT 0); UPDATE sidecar_sync SET revision=''; PRAGMA user_version=9; COMMIT;")
                .map_err(|e|e.to_string())?;
        }
        if version < 10 {
            connection.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS annotation_journal (document_id TEXT PRIMARY KEY, revision INTEGER NOT NULL, metadata TEXT NOT NULL); PRAGMA user_version=10; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 11 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN cover_source_url TEXT; PRAGMA user_version=11; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 12 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE sidecar_sync ADD COLUMN book_outline TEXT; PRAGMA user_version=12; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 13 {
            // Older apps could acknowledge a PDF sidecar and ignore its outline.
            connection.execute_batch("BEGIN IMMEDIATE; UPDATE sidecar_sync SET revision='' WHERE book_outline IS NULL AND revision LIKE '[3,%'; PRAGMA user_version=13; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 14 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE sidecar_sync ADD COLUMN book_cover_start INTEGER; UPDATE sidecar_sync SET revision='' WHERE revision LIKE '[4,%'; PRAGMA user_version=14; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 15 {
            connection.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS x_sources (id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE, source_key TEXT NOT NULL, expires_at INTEGER NOT NULL, payload TEXT NOT NULL); PRAGMA user_version=15; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 16 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN source_kind TEXT; PRAGMA user_version=16; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 17 {
            connection.execute_batch("BEGIN IMMEDIATE; ALTER TABLE documents ADD COLUMN x_content TEXT; PRAGMA user_version=17; COMMIT;")
                .map_err(|e| e.to_string())?;
        }
        if version < 18 && is_local {
            connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE local_link_jobs (
                    id TEXT PRIMARY KEY, workspace TEXT NOT NULL, url TEXT NOT NULL,
                    created_at INTEGER NOT NULL, remote_job TEXT, poll_after INTEGER NOT NULL DEFAULT 0,
                    error TEXT, UNIQUE(workspace, url)
                 );
                 PRAGMA user_version=18;
                 COMMIT;",
            ).map_err(|error| error.to_string())?;
        }
        if version < 19 {
            let has_pdf_reading: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sidecar_sync') WHERE name='pdf_reading')",
                [], |row| row.get(0),
            ).map_err(|error| error.to_string())?;
            if !has_pdf_reading {
                connection.execute_batch("ALTER TABLE sidecar_sync ADD COLUMN pdf_reading TEXT;")
                    .map_err(|error| error.to_string())?;
            }
            connection.pragma_update(None, "user_version", 19)
                .map_err(|error| error.to_string())?;
        }
        if version < 20 {
            let has_description: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('documents') WHERE name='link_description')",
                [], |row| row.get(0),
            ).map_err(|error| error.to_string())?;
            if !has_description {
                connection.execute_batch("ALTER TABLE documents ADD COLUMN link_description TEXT;")
                    .map_err(|error| error.to_string())?;
            }
            connection.pragma_update(None, "user_version", 20)
                .map_err(|error| error.to_string())?;
        }
        if version < 21 {
            if is_local {
                let has_title_edited = connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('documents') WHERE name='title_edited')",
                    [], |row| row.get::<_, bool>(0),
                ).map_err(|error| error.to_string())?;
                if !has_title_edited {
                    connection.execute_batch(
                        "ALTER TABLE documents ADD COLUMN title_edited INTEGER NOT NULL DEFAULT 0;
                         UPDATE documents SET title_edited=1
                         WHERE source_key LIKE 'document:saved-link:%' AND updated_at > created_at;",
                    ).map_err(|error| error.to_string())?;
                }
                connection.execute_batch(
                    "CREATE TABLE IF NOT EXISTS local_link_receipts (
                       request_id TEXT PRIMARY KEY, document_id TEXT NOT NULL,
                       workspace TEXT NOT NULL, url TEXT NOT NULL, link_only INTEGER NOT NULL
                     );
                     CREATE TABLE IF NOT EXISTS local_highlight_requests (
                       client_id TEXT PRIMARY KEY, document_id TEXT NOT NULL, fingerprint TEXT NOT NULL
                     );
                     INSERT OR IGNORE INTO local_link_receipts(request_id,document_id,workspace,url,link_only)
                     SELECT id,id,workspace,url,0 FROM local_link_jobs;",
                ).map_err(|error| error.to_string())?;
            }
            connection.pragma_update(None, "user_version", 21)
                .map_err(|error| error.to_string())?;
        }
        if version < SCHEMA_VERSION {
            connection.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(|error| error.to_string())?;
        }
        // Link previews shipped without a user_version increment. Preserve
        // compatibility with those v5 libraries, but only execute DDL when the
        // table is actually missing.
        let has_link_previews: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='link_previews')",
                [],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !has_link_previews {
            connection.execute_batch("CREATE TABLE link_previews (url TEXT PRIMARY KEY, metadata TEXT NOT NULL, fetched_at INTEGER NOT NULL);")
                .map_err(|e| e.to_string())?;
        }
        let has_semantic_index: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='semantic_documents')",
            [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if !has_semantic_index {
            let transaction = connection.unchecked_transaction().map_err(|e| e.to_string())?;
            semantic_search::create(&transaction)?;
            transaction.commit().map_err(|e| e.to_string())?;
        }
        if is_local {
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM library_settings WHERE key='workspaces')",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| error.to_string())?;
            if !exists {
                let workspace = Workspace {
                    id: LOCAL_WORKSPACE_ID.into(),
                    name: "On This Mac".into(),
                    is_default: true,
                    ..Default::default()
                };
                let catalog = serde_json::to_string(&[workspace]).map_err(|error| error.to_string())?;
                connection
                    .execute("INSERT INTO library_settings(key,value) VALUES('workspaces',?1)", [catalog])
                    .map_err(|error| error.to_string())?;
            }
        }
        drop(guard);
        Ok(Self {
            connection,
            directory,
            lock,
            generation,
            is_local,
        })
    }

    pub(crate) fn read_document_notes(&self, id: &str) -> Result<Option<crate::annotations::DocumentNotes>> {
        let _guard = self.guarded()?;
        let value: Option<(String, Option<String>)> = self.connection.query_row(
            "SELECT s.notes_text,s.notes_html FROM sidecar_sync s JOIN documents d ON s.id=d.id AND s.source_key=d.source_key WHERE s.id=?1 AND d.trashed_at IS NULL AND (d.kind!='text_document' OR s.has_original=1)",
            [id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        Ok(value.filter(|(text, html)| text.len() + html.as_ref().map_or(0, String::len) <= 4 * 1024 * 1024)
            .map(|(text, html)| crate::annotations::DocumentNotes::new(&text, html.as_deref())))
    }

    pub(crate) fn read_annotations(&self, id: &str) -> Result<Option<crate::client::Annotations>> {
        let _guard = self.guarded()?;
        let metadata:Option<String>=self.connection.query_row("SELECT a.metadata FROM annotation_cache a JOIN documents d ON a.id=d.id AND a.source_key=d.source_key WHERE a.id=?1 AND d.trashed_at IS NULL",[id],|row|row.get(0)).optional().map_err(|e|e.to_string())?;
        Ok(metadata
            .filter(|s| s.len() <= 4 * 1024 * 1024)
            .and_then(|s| serde_json::from_str(&s).ok()))
    }

    // Called under the account guard. A server write receipt can be newer than
    // the manifest which authorized an in-flight sidecar/read response.
    fn preserve_recording_receipts(&self, value: &mut crate::client::Annotations) -> Result<()> {
        let cached: Option<(String,i64)> = self.connection.query_row("SELECT a.metadata,d.updated_at FROM annotation_cache a JOIN documents d ON d.id=a.id AND d.source_key=a.source_key WHERE a.id=?1 AND a.source_key=?2", params![value.document_id,value.source_key], |row|Ok((row.get(0)?,row.get(1)?))).optional().map_err(|e|e.to_string())?;
        let Some((metadata, manifest_time)) = cached else {
            return Ok(());
        };
        let Some(cached) = (metadata.len() <= 4 * 1024 * 1024)
            .then(|| serde_json::from_str::<crate::client::Annotations>(&metadata).ok())
            .flatten()
        else {
            return Ok(());
        };
        for receipt in cached
            .annotations
            .into_iter()
            .filter(|item| item.anchor.recording_section.is_some())
        {
            if let Some(index) = value
                .annotations
                .iter()
                .position(|item| item.id == receipt.id || item.client_id == receipt.client_id)
            {
                if receipt.revision > value.annotations[index].revision {
                    value.annotations[index] = receipt;
                }
            } else if receipt.updated_at > manifest_time as f64 {
                value.annotations.push(receipt);
            }
        }
        Ok(())
    }
    pub(crate) fn pending_sidecars(&self) -> Result<Vec<Document>> {
        let _guard = self.guarded()?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT {DOCUMENT_COLUMNS} FROM documents d WHERE trashed_at IS NULL AND sidecar_revision<>'' AND (
             NOT EXISTS(SELECT 1 FROM sidecar_sync s WHERE s.id=d.id AND s.source_key=d.source_key AND s.revision=d.sidecar_revision)
             OR NOT EXISTS(SELECT 1 FROM ai_derivatives a WHERE a.id=d.id AND a.source_key=d.source_key AND json_valid(a.metadata))
             OR NOT EXISTS(SELECT 1 FROM annotation_cache a WHERE a.id=d.id AND a.source_key=d.source_key AND json_valid(a.metadata)) OR EXISTS(SELECT 1 FROM sidecar_sync s WHERE s.id=d.id AND s.has_original=1 AND NOT EXISTS(SELECT 1 FROM original_files o WHERE o.id=d.id AND json_valid(o.metadata))))
             ORDER BY created_at DESC, id"
        )).map_err(|e| e.to_string())?;
        statement
            .query_map([], row_document)
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Publish the complete sidecar generation atomically. A changed manifest,
    /// source, Trash, or logout can never turn a late response into fresh data.
    pub(crate) fn save_sidecar(&mut self, value: &crate::client::Sidecar) -> Result<bool> {
        let _guard = self.guarded()?;
        if !valid_id(&value.id)
            || value.ai.id != value.id
            || value.annotations.document_id != value.id
            || value.ai.source_key != value.source_key
            || value.annotations.source_key != value.source_key
            || value.revision.is_empty()
            || value.ai.cleaned_transcript_included != Some(true)
        {
            return Err("Invalid sidecar identity.".into());
        }
        let ai = serde_json::to_string(&value.ai).map_err(|e| e.to_string())?;
        let mut annotation_value = value.annotations.clone();
        self.preserve_recording_receipts(&mut annotation_value)?;
        let annotations = serde_json::to_string(&annotation_value).map_err(|e| e.to_string())?;
        let book_outline = if value.book_outline.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&value.book_outline).map_err(|e| e.to_string())?)
        };
        let pdf_reading = value.pdf_reading.as_ref().filter(|pdf| pdf.supported())
            .map(serde_json::to_string).transpose().map_err(|error| error.to_string())?;
        if value.book_outline.len() > 512
            || value.book_cover_start.is_some_and(|start| start > 1024 * 1024)
            || book_outline.as_ref().is_some_and(|json| json.len() > 1024 * 1024)
            || pdf_reading.as_ref().is_some_and(|json| json.len() > 1024 * 1024)
            || ai.len() > 2 * 1024 * 1024
            || annotations.len() > 4 * 1024 * 1024
            || value.notes_text.len() + value.notes_html.as_ref().map_or(0, String::len)
                > 1024 * 1024
        {
            return Err("The saved sidecar exceeds the supported size.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        let current: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND source_key=?2 AND sidecar_revision=?3 AND trashed_at IS NULL)",
            params![value.id, value.source_key, value.revision], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if !current {
            return Ok(false);
        }
        transaction.execute("INSERT INTO ai_derivatives(id,source_key,metadata) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key,metadata=excluded.metadata",
            params![value.id,value.source_key,ai]).map_err(|e|e.to_string())?;
        transaction.execute("INSERT INTO annotation_cache(id,source_key,metadata) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key,metadata=excluded.metadata",
            params![value.id,value.source_key,annotations]).map_err(|e|e.to_string())?;
        transaction.execute("INSERT INTO sidecar_sync(id,source_key,revision,notes_text,notes_html) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key,revision=excluded.revision,notes_text=excluded.notes_text,notes_html=excluded.notes_html",
            params![value.id,value.source_key,value.revision,value.notes_text,value.notes_html]).map_err(|e|e.to_string())?;
        transaction
            .execute(
                "UPDATE sidecar_sync SET has_original=?1,book_outline=?2,book_cover_start=?3,pdf_reading=?4 WHERE id=?5",
                params![value.original.is_some(), book_outline, value.book_cover_start.map(|start| start as i64), pdf_reading, value.id],
            )
            .map_err(|e| e.to_string())?;
        originals::save_metadata(&transaction, &value.id, value.original.as_ref())?;
        transaction.commit().map_err(|e| e.to_string())?;
        let _ = self.cleanup_original_versions(&value.id, value.original.as_ref());
        Ok(true)
    }
    pub(crate) fn read_book_outline(&self, id: &str, key: &str) -> Result<crate::book_outline::Presentation> {
        let _guard = self.guarded()?;
        let row: Option<(Option<String>, Option<i64>, Option<String>)> = self.connection.query_row(
            "SELECT s.book_outline,s.book_cover_start,s.pdf_reading FROM sidecar_sync s JOIN documents d ON d.id=s.id AND d.source_key=s.source_key WHERE s.id=?1 AND s.source_key=?2 AND d.trashed_at IS NULL",
            params![id, key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional().map_err(|e| e.to_string())?;
        let (json, cover_start, pdf) = row.unwrap_or_default();
        let sections = json.filter(|value| value.len() <= 1024 * 1024)
            .and_then(|value| serde_json::from_str(&value).ok()).unwrap_or_default();
        let cover_start = cover_start.and_then(|start| usize::try_from(start).ok());
        let pdf = pdf.filter(|value| value.len() <= 1024 * 1024)
            .and_then(|value| serde_json::from_str::<crate::pdf_import::Metadata>(&value).ok())
            .filter(|value| value.supported());
        Ok(crate::book_outline::Presentation { sections, cover_start, pdf })
    }
    pub(crate) fn save_annotations(&mut self, value: &crate::client::Annotations) -> Result<bool> {
        let _guard = self.guarded()?;
        let mut value = value.clone();
        self.preserve_recording_receipts(&mut value)?;
        self.write_annotations_guarded(&value)
    }
    pub(crate) fn save_annotations_receipt(
        &mut self,
        value: &crate::client::Annotations,
    ) -> Result<bool> {
        let _guard = self.guarded()?;
        self.write_annotations_guarded(value)
    }
    fn write_annotations_guarded(&self, value: &crate::client::Annotations) -> Result<bool> {
        let metadata = serde_json::to_string(value).map_err(|e| e.to_string())?;
        if !valid_id(&value.document_id) || metadata.len() > 4 * 1024 * 1024 {
            return Err("Invalid annotation cache data.".into());
        }
        let changed=self.connection.execute("INSERT INTO annotation_cache(id,source_key,metadata) SELECT id,source_key,?3 FROM documents WHERE id=?1 AND source_key=?2 AND trashed_at IS NULL ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key,metadata=excluded.metadata",params![value.document_id,value.source_key,metadata]).map_err(|e|e.to_string())?;
        Ok(changed > 0)
    }

    pub(crate) fn read_ai(&self, id: &str) -> Result<Option<crate::client::AiDocument>> {
        let _guard = self.guarded()?;
        let metadata: Option<String> = self.connection.query_row(
            "SELECT a.metadata FROM ai_derivatives a JOIN documents d ON a.id=d.id AND a.source_key=d.source_key WHERE a.id=?1 AND d.trashed_at IS NULL",
            [id], |row| row.get(0)).optional().map_err(|e| e.to_string())?;
        Ok(metadata
            .filter(|value| value.len() <= 2 * 1024 * 1024)
            .and_then(|value| serde_json::from_str(&value).ok()))
    }
    pub(crate) fn save_ai(&mut self, value: &crate::client::AiDocument) -> Result<bool> {
        let _guard = self.guarded()?;
        let mut value = value.clone();
        if value.cleaned_transcript_included == Some(false)
            && value.has_cleaned_transcript == Some(true)
        {
            let previous: Option<String> = self
                .connection
                .query_row(
                    "SELECT metadata FROM ai_derivatives WHERE id=?1 AND source_key=?2",
                    params![value.id, value.source_key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(previous) = previous
                .filter(|json| json.len() <= 2 * 1024 * 1024)
                .and_then(|json| serde_json::from_str::<crate::client::AiDocument>(&json).ok())
                && previous.cleaned_revision == value.cleaned_revision
                && previous.cleaned_transcript.is_some()
            {
                value.cleaned_transcript = previous.cleaned_transcript;
                value.cleaned_transcript_included = Some(true);
            }
        }
        let metadata = serde_json::to_string(&value).map_err(|e| e.to_string())?;
        if !valid_id(&value.id) || metadata.len() > 2 * 1024 * 1024 {
            return Err("Invalid summary cache data.".into());
        }
        let affected = self.connection.execute(
            "INSERT INTO ai_derivatives(id,source_key,metadata) SELECT id,source_key,?3 FROM documents WHERE id=?1 AND source_key=?2 AND trashed_at IS NULL ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key, metadata=excluded.metadata",
            params![value.id,value.source_key,metadata]).map_err(|e| e.to_string())?;
        Ok(affected > 0)
    }

    pub(crate) fn link_preview(&self, url: &str) -> Result<Option<(i64, String)>> {
        let _guard = self.guarded()?;
        self.connection
            .query_row(
                "SELECT fetched_at,metadata FROM link_previews WHERE url=?1",
                [url],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())
    }
    pub(crate) fn save_link_preview(&self, url: &str, json: &str, at: i64) -> Result<()> {
        let _guard = self.guarded()?;
        self.connection.execute("INSERT INTO link_previews VALUES (?1,?2,?3) ON CONFLICT(url) DO UPDATE SET metadata=excluded.metadata,fetched_at=excluded.fetched_at",params![url,json,at]).map_err(|e|e.to_string())?;
        self.connection.execute("DELETE FROM link_previews WHERE url NOT IN (SELECT url FROM link_previews ORDER BY fetched_at DESC LIMIT 256)",[]).map_err(|e|e.to_string())?;
        Ok(())
    }
    fn guarded(&self) -> Result<AccountGuard<'_>> {
        self.lock.lock_exclusive().map_err(|e| e.to_string())?;
        let guard = AccountGuard(&self.lock);
        reject_symlink(&self.directory)?;
        let marker = read_private(&self.directory.join(".generation")).ok();
        if marker.as_deref() != Some(&self.generation) {
            return Err(
                "This local library was disconnected. Open the current account again.".into(),
            );
        }
        Ok(guard)
    }

    pub fn load_workspaces(&self) -> Result<Vec<Workspace>> {
        let _guard = self.guarded()?;
        self.load_workspaces_unlocked()
    }

    fn load_workspaces_unlocked(&self) -> Result<Vec<Workspace>> {
        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM library_settings WHERE key='workspaces'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        value
            .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    /// Returns whether the persisted catalog changed, so refreshes need not
    /// rebuild workspace controls for identical server responses.
    pub fn save_workspaces(&mut self, workspaces: &[Workspace]) -> Result<bool> {
        let _guard = self.guarded()?;
        self.save_workspaces_unlocked(workspaces)
    }

    fn save_workspaces_unlocked(&self, workspaces: &[Workspace]) -> Result<bool> {
        let json = serde_json::to_string(workspaces).map_err(|e| e.to_string())?;
        self.connection.execute("INSERT INTO library_settings(key,value) VALUES('workspaces',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE library_settings.value<>excluded.value", [json])
            .map(|changed| changed != 0)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn load_collections(&self) -> Result<Vec<crate::collections::Collection>> {
        let _guard = self.guarded()?;
        self.load_collections_unlocked()
    }

    fn load_collections_unlocked(&self) -> Result<Vec<crate::collections::Collection>> {
        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM library_settings WHERE key='collections'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        value
            .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
            .unwrap_or_else(|| Ok(Vec::new()))
    }
    pub(crate) fn organization_revision(&self) -> Result<i64> {
        let _guard = self.guarded()?;
        self.connection.query_row("SELECT CAST(value AS INTEGER) FROM library_settings WHERE key='organization-revision'",[],|r|r.get(0)).optional().map(|n|n.unwrap_or(0)).map_err(|e|e.to_string())
    }
    pub(crate) fn advance_organization_revision(&mut self) -> Result<()> {
        let _guard = self.guarded()?;
        self.connection.execute("INSERT INTO library_settings(key,value) VALUES('organization-revision','1') ON CONFLICT(key) DO UPDATE SET value=CAST(value AS INTEGER)+1",[]).map_err(|e|e.to_string())?;
        Ok(())
    }

    pub(crate) fn save_collections(
        &mut self,
        collections: &[crate::collections::Collection],
    ) -> Result<bool> {
        let _guard = self.guarded()?;
        self.save_collections_unlocked(collections)
    }

    fn save_collections_unlocked(&self, collections: &[crate::collections::Collection]) -> Result<bool> {
        let json = serde_json::to_string(collections).map_err(|e| e.to_string())?;
        self.connection.execute("INSERT INTO library_settings(key,value) VALUES('collections',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE library_settings.value<>excluded.value", [json]).map(|changed| changed!=0).map_err(|e|e.to_string())
    }

    pub(crate) fn selected_collection(&self) -> Result<Option<String>> {
        let _guard = self.guarded()?;
        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM library_settings WHERE key='active-collection'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(value.filter(|value| !value.is_empty()))
    }
    pub(crate) fn save_selected_collection(&mut self, id: Option<&str>) -> Result<()> {
        let _guard = self.guarded()?;
        self.connection.execute("INSERT INTO library_settings(key,value) VALUES('active-collection',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[id.unwrap_or_default()]).map_err(|e|e.to_string())?;
        Ok(())
    }

    pub fn load_reading_positions(&self) -> Result<crate::reading::Positions> {
        let _guard = self.guarded()?;
        let mut statement = self.connection.prepare("SELECT key,value FROM library_settings WHERE substr(key,1,8)='reading:' LIMIT 1001").map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut positions = crate::reading::Positions::new();
        for row in rows {
            let (key, value) = row.map_err(|e| e.to_string())?;
            // A corrupt local receipt must never prevent opening source content.
            if let Ok(position) = serde_json::from_str::<crate::reading::Position>(&value)
                && position.valid()
            {
                positions.insert(key[8..].to_owned(), position);
            }
        }
        Ok(positions)
    }
    pub fn save_reading_positions(&mut self, positions: &crate::reading::Positions) -> Result<()> {
        let _guard = self.guarded()?;
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        for (scope, position) in positions {
            if scope.len() > 128 || !position.valid() {
                return Err("Invalid reading position".into());
            }
            let key = format!("reading:{scope}");
            let value = serde_json::to_string(position).map_err(|e| e.to_string())?;
            transaction.execute("INSERT INTO library_settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,value]).map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e| e.to_string())
    }

    pub fn selected_workspace(&self) -> Result<Option<String>> {
        let _guard = self.guarded()?;
        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM library_settings WHERE key='active-workspace'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(match value {
            Some(id) => (!id.is_empty()).then_some(id),
            None if self.is_local => Some(LOCAL_WORKSPACE_ID.into()),
            None => None,
        })
    }

    pub fn save_selected_workspace(&mut self, id: Option<&str>) -> Result<()> {
        let _guard = self.guarded()?;
        self.connection.execute("INSERT INTO library_settings(key,value) VALUES('active-workspace',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [id.unwrap_or_default()]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn account_dir(&self) -> &Path {
        &self.directory
    }

    fn source_path(&self, id: &str, key: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err("Invalid document ID in local storage.".into());
        }
        let documents = self.directory.join("documents");
        let document = documents.join(id);
        reject_symlink(&documents)?;
        reject_symlink(&document)?;
        Ok(document.join(format!("{}.md", hash(key))))
    }

    pub fn load_documents(&self) -> Result<Vec<Document>> {
        let _guard = self.guarded()?;
        self.documents_unlocked()
    }

    fn documents_unlocked(&self) -> Result<Vec<Document>> {
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {DOCUMENT_COLUMNS} FROM documents ORDER BY created_at DESC, id"
            ))
            .map_err(|e| e.to_string())?;
        statement
            .query_map([], row_document)
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Page-level commits make a partially downloaded manifest useful after a
    /// restart. Absence from a page is never interpreted as deletion.
    pub fn upsert_documents(&mut self, documents: &[Document]) -> Result<()> {
        self.merge_documents(documents).map(|_| ())
    }

    /// Apply one manifest page and report actual metadata changes. Stale,
    /// identical, and confirmed-deleted records do not trigger UI snapshots.
    pub fn merge_documents(&mut self, documents: &[Document]) -> Result<bool> {
        let _guard = self.guarded()?;
        if documents
            .iter()
            .any(|d| !valid_id(&d.id) || d.source_key.len() > 1024)
        {
            return Err("Invalid document metadata in local storage.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        let mut changed = false;
        for doc in documents {
            let deleted: bool = transaction
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM confirmed_deletions WHERE id=?1)",
                    [&doc.id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if deleted {
                continue;
            }
            let previous: Option<Document> = transaction
                .query_row(
                    &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id=?1"),
                    [&doc.id],
                    row_document,
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if previous
                .as_ref()
                .is_some_and(|old| old.updated_at > doc.updated_at || same_metadata(old, doc))
            {
                continue;
            }
            let old_key = previous.as_ref().map(|old| old.source_key.as_str());
            upsert_document(&transaction, doc)?;
            if doc.trashed_at.is_some() || old_key.is_some_and(|key| key != doc.source_key) {
                transaction
                    .execute("DELETE FROM ai_derivatives WHERE id=?1", [&doc.id])
                    .map_err(|e| e.to_string())?;
                transaction
                    .execute("DELETE FROM annotation_cache WHERE id=?1", [&doc.id])
                    .map_err(|e| e.to_string())?;
            }
            changed = true;
            if old_key.is_some_and(|key| key != doc.source_key) {
                transaction
                    .execute("DELETE FROM source_search WHERE id=?1", [&doc.id])
                    .map_err(|e| e.to_string())?;
            } else if previous.as_ref().is_some_and(|old| old.title != doc.title) {
                transaction
                    .execute(
                        "UPDATE source_search SET title=?1 WHERE id=?2",
                        params![doc.title, doc.id],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        transaction.commit().map_err(|e| e.to_string())?;
        Ok(changed)
    }

    /// Missing files, including a crash after metadata was committed elsewhere,
    /// are repaired by the ordinary download queue. Full hashes are checked when
    /// a document is opened, without re-reading every file on every sync.
    pub fn pending_sources(&self) -> Result<Vec<Document>> {
        let _guard = self.guarded()?;
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {DOCUMENT_COLUMNS}, source_hash FROM documents ORDER BY created_at DESC, id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| {
                Ok((row_document(r)?, r.get::<_, Option<String>>("source_hash")?))
            })
            .map_err(|e| e.to_string())?;
        let mut pending = Vec::new();
        for row in rows {
            let (doc, digest) = row.map_err(|e| e.to_string())?;
            if digest.is_none()
                || !fs::symlink_metadata(self.source_path(&doc.id, &doc.source_key)?)
                    .is_ok_and(|metadata| metadata.file_type().is_file())
            {
                pending.push(doc);
            }
        }
        Ok(pending)
    }

    /// The content file is durable before SQLite records availability. A stale
    /// network response cannot replace the current document generation.
    pub fn save_source(&mut self, id: &str, source_key: &str, content: &str) -> Result<bool> {
        let _guard = self.guarded()?;
        let current: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT source_key,title FROM documents WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((key, title)) = current else {
            return Ok(false);
        };
        if key != source_key {
            return Ok(false);
        }
        let path = self.source_path(id, source_key)?;
        let directory = path.parent().unwrap();
        private_directory(directory)?;
        write_durable_file(&path, content.as_bytes(), 0o600)?;
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        index_source(&transaction, id, source_key, &title, content, &hash(content))?;
        transaction.commit().map_err(|e| e.to_string())?;
        // Old generations and abandoned temporary writes are disposable only
        // after this generation's availability is committed.
        if let Ok(entries) = fs::read_dir(directory) {
            for entry in entries.flatten() {
                let candidate = entry.path();
                if candidate != path && candidate.is_file() {
                    let _ = fs::remove_file(candidate);
                }
            }
        }
        Ok(true)
    }

    pub fn read_source(&self, id: &str) -> Result<Option<String>> {
        let _guard = self.guarded()?;
        self.read_source_guarded(id, None)
    }

    pub(crate) fn read_source_at(&self, id: &str, source_key: &str) -> Result<Option<String>> {
        let _guard = self.guarded()?;
        self.read_source_guarded(id, Some(source_key))
    }

    fn read_source_guarded(&self, id: &str, source_key: Option<&str>) -> Result<Option<String>> {
        let row: Option<(String, Option<String>, String)> = self
            .connection
            .query_row(
                "SELECT source_key,source_hash,title FROM documents WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((key, expected, title)) = row else {
            return Ok(None);
        };
        if source_key.is_some_and(|source_key| key != source_key) {
            return Ok(None);
        }
        if expected.is_none() && !self.is_local {
            return Ok(None);
        }
        let path = self.source_path(id, &key)?;
        if let Some(expected) = &expected
            && let Ok(text) = read_private(&path)
            && hash(&text) == *expected
        {
            return Ok(Some(text));
        }
        if self.is_local && let Some(text) = self.repair_local_source(id, &key, &title, &path)? {
            return Ok(Some(text));
        }
        if expected.is_none() {
            return Ok(None);
        }
        // Clear both receipt and search entry when cache bytes are missing or
        // corrupt. This prevents rendering stale text and makes retry automatic.
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        transaction
            .execute(
                "UPDATE documents SET source_hash=NULL,source_bytes=NULL WHERE id=?1",
                [id],
            )
            .map_err(|e| e.to_string())?;
        transaction
            .execute("DELETE FROM source_search WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        transaction.commit().map_err(|e| e.to_string())?;
        Ok(None)
    }

    pub fn missing_ids(&self, seen: &HashSet<String>) -> Result<Vec<String>> {
        let _guard = self.guarded()?;
        let mut statement = self
            .connection
            .prepare("SELECT id FROM documents")
            .map_err(|e| e.to_string())?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut missing = Vec::new();
        for id in ids {
            let id = id.map_err(|e| e.to_string())?;
            if !seen.contains(&id) {
                missing.push(id);
            }
        }
        Ok(missing)
    }

    /// Only call with IDs explicitly confirmed deleted by the server, through
    /// a delete acknowledgement or a full manifest's presence check.
    pub fn remove_confirmed(&mut self, ids: &[String]) -> Result<()> {
        let _guard = self.guarded()?;
        if ids.iter().any(|id| !valid_id(id)) {
            return Err("Invalid document ID in deletion confirmation.".into());
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        for id in ids {
            transaction
                .execute(
                    "INSERT OR IGNORE INTO confirmed_deletions(id) VALUES(?1)",
                    [id],
                )
                .map_err(|e| e.to_string())?;
            transaction
                .execute("DELETE FROM source_search WHERE id=?1", [id])
                .map_err(|e| e.to_string())?;
            transaction
                .execute("DELETE FROM annotation_journal WHERE document_id=?1", [id])
                .map_err(|e| e.to_string())?;
            transaction
                .execute("DELETE FROM documents WHERE id=?1", [id])
                .map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e| e.to_string())?;
        for id in ids {
            let _ = fs::remove_dir_all(self.directory.join("documents").join(id));
            let _ = fs::remove_dir_all(self.directory.join("originals").join(id));
        }
        Ok(())
    }

    /// Apply workspace and Trash membership before ranking/limiting candidates.
    /// Passing no workspace is account-wide; the caller uses that for Trash.
    pub fn search_source(
        &self,
        query: &str,
        workspace: Option<&str>,
        trash: bool,
        limit: usize,
    ) -> Result<Vec<String>> {
        let _guard = self.guarded()?;
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        // Treat the user's input as a phrase; do not expose FTS query syntax.
        let phrase = format!("\"{}\"", query.trim().replace('"', "\"\""));
        let mut statement = self
            .connection
            .prepare(
                "SELECT source_search.id FROM source_search
                 JOIN documents AS document ON document.id=source_search.id
                 WHERE source_search MATCH ?1
                   AND (?2 IS NULL OR document.workspace_id=?2)
                   AND (document.trashed_at IS NOT NULL)=?3
                 ORDER BY rank LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        statement
            .query_map(
                params![phrase, workspace, trash, limit.min(1000) as i64],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    /// Apply the active filter before capping ranked source hits.
    pub(crate) fn search_source_in_scope(
        &self,
        query: &str,
        workspace: Option<&str>,
        trash: bool,
        limit: usize,
        filter: Option<&crate::search::Filter>,
    ) -> Result<Vec<String>> {
        let Some(filter) = filter else {
            return self.search_source(query, workspace, trash, limit);
        };
        let _guard = self.guarded()?;
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let phrase = format!("\"{}\"", query.trim().replace('"', "\"\""));
        let columns = DOCUMENT_COLUMNS.split(", ")
            .map(|column| format!("document.{column}"))
            .collect::<Vec<_>>().join(", ");
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {columns}
             FROM source_search
             JOIN documents AS document ON document.id=source_search.id
             WHERE source_search MATCH ?1
               AND (?2 IS NULL OR document.workspace_id=?2)
               AND (document.trashed_at IS NOT NULL)=?3
             ORDER BY rank",
            ))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(params![phrase, workspace, trash], row_document)
            .map_err(|e| e.to_string())?;
        let mut ids = Vec::new();
        for row in rows {
            let document = row.map_err(|e| e.to_string())?;
            if filter.matches(&document) {
                ids.push(document.id);
                if ids.len() >= limit.min(1000) {
                    break;
                }
            }
        }
        Ok(ids)
    }

    /// Old Store handles fail their generation check after erase, even if the
    /// same account is immediately opened again by another worker/process.
    pub fn erase(self) -> Result<()> {
        if self.is_local {
            return Err("The library on this Mac is separate from the account cache.".into());
        }
        let _guard = self.guarded()?;
        fs::remove_dir_all(&self.directory).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const API: &str = "https://example.convex.site";
    fn document(id: &str, key: &str) -> Document {
        Document {
            id: id.into(),
            title: format!("Document {id}"),
            kind: "web_article".into(),
            source_key: key.into(),
            created_at: 123,
            updated_at: 123,
            ..Default::default()
        }
    }
    fn setup() -> (tempfile::TempDir, Store) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open_at(temp.path(), API, "user-a").unwrap();
        (temp, store)
    }

    #[test]
    fn saved_queries_and_active_collection_reopen_offline_with_account_isolation() {
        let (root, mut store) = setup();
        let collection = crate::collections::Collection {
            id: "ideas".into(),
            workspace_id: "personal".into(),
            name: "Ideas".into(),
            query: crate::collections::Query {
                tags: vec!["research".into()],
                types: vec!["web_article".into()],
                tag_match: "all".into(),
                source_domain: Some("medium.com".into()),
                ..Default::default()
            },
            updated_at: 12,
        };
        assert!(
            store
                .save_collections(std::slice::from_ref(&collection))
                .unwrap()
        );
        assert!(
            !store
                .save_collections(std::slice::from_ref(&collection))
                .unwrap()
        );
        store.save_selected_workspace(Some("personal")).unwrap();
        store.save_selected_collection(Some("ideas")).unwrap();
        assert_eq!(store.organization_revision().unwrap(), 0);
        store.advance_organization_revision().unwrap();
        drop(store);
        let store = Store::open_at(root.path(), API, "user-a").unwrap();
        assert_eq!(store.load_collections().unwrap(), vec![collection]);
        assert_eq!(
            store.selected_collection().unwrap().as_deref(),
            Some("ideas")
        );
        assert_eq!(store.organization_revision().unwrap(), 1);
        let other = Store::open_at(root.path(), API, "user-b").unwrap();
        assert!(other.load_collections().unwrap().is_empty());
        assert!(other.selected_collection().unwrap().is_none());
    }

    #[test]
    fn scoped_source_search_uses_the_persisted_x_classification() {
        let (_root, mut store) = setup();
        let mut article = document("article", "source");
        article.x_content = Some(crate::client::XContent {
            kind: crate::client::XKind::Article,
            author: None,
            handle: None,
            post_count: None,
            first_post_end: None,
            partial: false,
        });
        store.upsert_documents(&[article]).unwrap();
        store.connection.execute(
            "INSERT INTO source_search(id,title,body) VALUES('article','Article','distinctive phrase')",
            [],
        ).unwrap();
        let x = crate::library_filter::LibraryFilter::ALL.into_iter()
            .find(|filter| filter.id == "x").unwrap();
        assert_eq!(
            store.search_source_in_scope(
                "distinctive phrase", None, false, 10, Some(&crate::search::Filter::Library(x)),
            ).unwrap(),
            ["article"]
        );
    }

    #[test]
    fn scoped_source_search_filters_before_its_ranked_hit_limit() {
        let (_root, mut store) = setup();
        let mut documents: Vec<_> = (0..1100)
            .map(|i| document(&format!("outside-{i}"), "source"))
            .collect();
        let mut hit = document("query-hit", "source");
        hit.tags = vec!["  Team   Research  ".into()];
        hit.source_kind = Some("pdf".into());
        hit.source_url = Some("https://example.medium.com/query-hit".into());
        documents[0].tags = hit.tags.clone();
        documents[0].source_url = Some("https://notmedium.com/query-needle".into());
        documents.push(hit);
        store.upsert_documents(&documents).unwrap();
        let transaction = store.connection.unchecked_transaction().unwrap();
        for document in &documents {
            let body = if document.id == "query-hit" {
                "query needle with extra context for a lower rank"
            } else {
                "query needle"
            };
            transaction
                .execute(
                    "INSERT INTO source_search(id,title,body) VALUES(?1,?2,?3)",
                    params![document.id, document.title, body],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
        assert!(
            !store
                .search_source("query needle", None, false, 1000)
                .unwrap()
                .contains(&"query-hit".to_owned())
        );
        let query = crate::collections::Query {
            tags: vec!["team research".into()],
            types: vec!["web_article".into()],
            tag_match: "all".into(),
            source_domain: Some("medium.com".into()),
            ..Default::default()
        };
        assert_eq!(
            store
                .search_source_in_scope(
                    "query needle",
                    None,
                    false,
                    1000,
                    Some(&crate::search::Filter::Collection(query)),
                )
                .unwrap(),
            ["query-hit"]
        );
        let pdfs = crate::library_filter::LibraryFilter::ALL.into_iter()
            .find(|filter| filter.id == "pdfs").unwrap();
        assert_eq!(
            store
                .search_source_in_scope(
                    "query needle",
                    None,
                    false,
                    1000,
                    Some(&crate::search::Filter::Library(pdfs)),
                )
                .unwrap(),
            ["query-hit"]
        );

    }

    #[test]
    fn cached_cover_origin_survives_reopening_and_v10_migration_preserves_source() {
        let (root, mut store) = setup();
        let mut doc = document("cached-cover", "source:1");
        doc.thumbnail_url = Some("https://savit.example/media/covers/doc/token".into());
        doc.cover_source_url = Some("https://example.com/cover.png".into());
        store.upsert_documents(&[doc.clone()]).unwrap();
        store
            .save_source(&doc.id, &doc.source_key, "Immutable original body")
            .unwrap();
        drop(store);
        let store = Store::open_at(root.path(), API, "user-a").unwrap();
        assert_eq!(
            store.load_documents().unwrap()[0].cover_source_url,
            doc.cover_source_url
        );
        store
            .connection
            .execute_batch(
                "ALTER TABLE documents DROP COLUMN cover_source_url; ALTER TABLE sidecar_sync DROP COLUMN book_outline; ALTER TABLE sidecar_sync DROP COLUMN book_cover_start; ALTER TABLE documents DROP COLUMN source_kind; ALTER TABLE documents DROP COLUMN x_content; PRAGMA user_version=10;",
            )
            .unwrap();
        drop(store);
        let store = Store::open_at(root.path(), API, "user-a").unwrap();
        assert_eq!(store.load_documents().unwrap()[0].cover_source_url, None);
        assert_eq!(
            store.read_source(&doc.id).unwrap().as_deref(),
            Some("Immutable original body")
        );
    }

    #[test]
    fn annotation_cache_is_account_scoped_and_preserves_raw_source() {
        let (root, mut store) = setup();
        let mut doc = document("annotation-doc", "raw:1");
        store.upsert_documents(&[doc.clone()]).unwrap();
        store
            .save_source(&doc.id, &doc.source_key, "Immutable original text")
            .unwrap();
        let value = crate::client::Annotations {
            user_id: "user-a".into(),
            document_id: doc.id.clone(),
            source_key: doc.source_key.clone(),
            source_hash: "hash".into(),
            source_ready: true,
            revision: "1".into(),
            annotations: vec![crate::client::Annotation {
                id: "one".into(),
                anchor: crate::client::AnnotationAnchor {
                    exact: "original".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
        };
        assert!(store.save_annotations(&value).unwrap());
        assert_eq!(
            store.read_source(&doc.id).unwrap().as_deref(),
            Some("Immutable original text")
        );
        drop(store);
        let mut store = Store::open_at(root.path(), API, "user-a").unwrap();
        assert_eq!(
            store.read_annotations(&doc.id).unwrap(),
            Some(value.clone())
        );
        let other = Store::open_at(root.path(), API, "other-user").unwrap();
        assert!(other.read_annotations(&doc.id).unwrap().is_none());
        doc.updated_at += 1;
        doc.source_key = "raw:2".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        assert!(store.read_annotations(&doc.id).unwrap().is_none());
        assert!(!store.save_annotations(&value).unwrap());
        let current = crate::client::Annotations {
            source_key: doc.source_key.clone(),
            ..value
        };
        assert!(store.save_annotations(&current).unwrap());
        doc.updated_at += 1;
        doc.trashed_at = Some(1);
        store.upsert_documents(&[doc.clone()]).unwrap();
        assert!(store.read_annotations(&doc.id).unwrap().is_none());
        assert!(!store.save_annotations(&current).unwrap());
    }

    #[test]
    fn summary_cache_is_separate_account_scoped_and_invalidated_with_source_or_trash() {
        let (temp, mut store) = setup();
        let mut doc = document("doc-a", "source-1");
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        store
            .save_source("doc-a", "source-1", "Canonical source")
            .unwrap();
        let mut ai = crate::client::AiDocument {
            id: "doc-a".into(),
            source_key: "source-1".into(),
            summary: Some("Derived summary".into()),
            summary_status: "ready".into(),
            summary_revision: "revision-1".into(),
            ..Default::default()
        };
        assert!(store.save_ai(&ai).unwrap());
        drop(store);
        let mut store = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert_eq!(
            store.read_ai("doc-a").unwrap().unwrap().summary.as_deref(),
            Some("Derived summary")
        );
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("Canonical source")
        );
        let other = Store::open_at(temp.path(), API, "user-b").unwrap();
        assert!(other.read_ai("doc-a").unwrap().is_none());
        doc.source_key = "source-2".into();
        doc.updated_at += 1;
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        assert!(store.read_ai("doc-a").unwrap().is_none());
        assert!(
            !store.save_ai(&ai).unwrap(),
            "Old response cannot re-cache a new source"
        );
        ai.source_key = doc.source_key.clone();
        assert!(store.save_ai(&ai).unwrap());
        doc.trashed_at = Some(500);
        doc.updated_at += 1;
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        assert!(store.read_ai("doc-a").unwrap().is_none());
        assert!(
            !store.save_ai(&ai).unwrap(),
            "Trashed sources cannot acquire new derivatives"
        );
        doc.trashed_at = None;
        doc.updated_at += 1;
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        assert!(store.save_ai(&ai).unwrap());
        store.remove_confirmed(&["doc-a".into()]).unwrap();
        let count: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM ai_derivatives", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "Confirmed removal cascades to derived data");
    }

    #[test]
    fn metadata_refresh_preserves_only_the_current_offline_cleaned_rendition() {
        let (_temp, mut store) = setup();
        store
            .upsert_documents(&[document("doc-a", "source-1")])
            .unwrap();
        let mut value = crate::client::AiDocument {
            id: "doc-a".into(),
            source_key: "source-1".into(),
            cleaned_revision: Some(2),
            has_cleaned_transcript: Some(true),
            cleaned_transcript_included: Some(true),
            cleaned_transcript: Some("Saved explicit cleaned rendition".into()),
            ..Default::default()
        };
        assert!(store.save_ai(&value).unwrap());
        value.cleaned_transcript = None;
        value.cleaned_transcript_included = Some(false);
        assert!(store.save_ai(&value).unwrap());
        assert_eq!(
            store
                .read_ai("doc-a")
                .unwrap()
                .unwrap()
                .cleaned_transcript
                .as_deref(),
            Some("Saved explicit cleaned rendition")
        );
        value.cleaned_revision = Some(3);
        assert!(store.save_ai(&value).unwrap());
        assert!(
            store
                .read_ai("doc-a")
                .unwrap()
                .unwrap()
                .cleaned_transcript
                .is_none()
        );
    }

    #[test]
    fn document_notes_reopen_offline_and_never_cross_source_or_account() {
        let (root, mut store) = setup();
        let mut doc = document("doc-a", "source-1");
        doc.sidecar_revision = "[3,\"source-1\"]".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        store.save_source(&doc.id, &doc.source_key, "Original source").unwrap();
        let mut value = crate::client::Sidecar {
            id: doc.id.clone(), source_key: doc.source_key.clone(), revision: doc.sidecar_revision.clone(),
            notes_text: "\u{fffc}\nPage 43".into(),
            notes_html: Some("<p><img src=\"file:///phone/tmp/page.jpg\"></p><p>Page 43</p>".into()),
            original: None,
            book_outline: Vec::new(),
            book_cover_start: None,
            pdf_reading: None,
            ai: crate::client::AiDocument { id: doc.id.clone(), source_key: doc.source_key.clone(),
                cleaned_transcript_included: Some(true), ..Default::default() },
            annotations: crate::client::Annotations { document_id: doc.id.clone(), source_key: doc.source_key.clone(), ..Default::default() },
        };
        assert!(store.save_sidecar(&value).unwrap());
        assert!(store.pending_sidecars().unwrap().is_empty());
        store.connection.execute_batch("ALTER TABLE sidecar_sync DROP COLUMN book_outline; ALTER TABLE sidecar_sync DROP COLUMN book_cover_start; ALTER TABLE documents DROP COLUMN source_kind; ALTER TABLE documents DROP COLUMN x_content; PRAGMA user_version=11;").unwrap();
        drop(store);
        let mut store = Store::open_at(root.path(), API, "user-a").unwrap();
        assert_eq!(store.pending_sidecars().unwrap().len(), 1);
        assert_eq!(store.read_source(&doc.id).unwrap().as_deref(), Some("Original source"));
        let note = store.read_document_notes(&doc.id).unwrap().unwrap();
        assert_eq!(note.text, "Page 43");
        assert_eq!(note.images, ["file:///phone/tmp/page.jpg"]);
        value.book_outline.push(crate::client::BookSection {
            title: "Chapter One".into(), start: 0, page: 43, outline: true,
        });
        value.book_cover_start = Some(14);
        assert!(store.save_sidecar(&value).unwrap());
        let book = store.read_book_outline(&doc.id, &doc.source_key).unwrap();
        assert_eq!(book.sections, value.book_outline);
        assert_eq!(book.cover_start, Some(14));
        assert!(store.pending_sidecars().unwrap().is_empty());
        let other = Store::open_at(root.path(), API, "other-user").unwrap();
        assert!(other.read_document_notes(&doc.id).unwrap().is_none());
        doc.source_key = "source-2".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        assert!(store.read_document_notes(&doc.id).unwrap().is_none());
        doc.source_key = "source-1".into();
        doc.kind = "text_document".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        assert!(store.read_document_notes(&doc.id).unwrap().is_none(), "Personal note source is not duplicated in Notebook");
    }

    #[test]
    fn sidecar_transaction_rolls_back_partial_writes_and_repairs_corrupt_cached_content() {
        let (_temp, mut store) = setup();
        let mut doc = document("doc-a", "source-1");
        doc.sidecar_revision = "r1".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        store
            .save_source(&doc.id, &doc.source_key, "Immutable source")
            .unwrap();
        let value = crate::client::Sidecar {
            id: doc.id.clone(),
            source_key: doc.source_key.clone(),
            revision: doc.sidecar_revision.clone(),
            notes_text: "Document notes".into(),
            original: None,
            book_outline: Vec::new(),
            book_cover_start: None,
            pdf_reading: None,
            notes_html: Some("<p>Document notes</p>".into()),
            ai: crate::client::AiDocument {
                id: doc.id.clone(),
                source_key: doc.source_key.clone(),
                summary: Some("Saved summary".into()),
                cleaned_transcript_included: Some(true),
                ..Default::default()
            },
            annotations: crate::client::Annotations {
                document_id: doc.id.clone(),
                source_key: doc.source_key.clone(),
                ..Default::default()
            },
        };
        store.connection.execute_batch("CREATE TRIGGER sidecar_write_failure BEFORE INSERT ON sidecar_sync BEGIN SELECT RAISE(ABORT,'simulated final write failure'); END;").unwrap();
        assert!(store.save_sidecar(&value).is_err());
        assert!(store.read_ai(&doc.id).unwrap().is_none());
        assert!(store.read_annotations(&doc.id).unwrap().is_none());
        assert_eq!(store.pending_sidecars().unwrap().len(), 1);
        store
            .connection
            .execute_batch("DROP TRIGGER sidecar_write_failure")
            .unwrap();
        assert!(store.save_sidecar(&value).unwrap());
        assert!(store.pending_sidecars().unwrap().is_empty());
        let notes: String = store
            .connection
            .query_row(
                "SELECT notes_text FROM sidecar_sync WHERE id=?1",
                [&doc.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(notes, "Document notes");
        store
            .connection
            .execute(
                "UPDATE ai_derivatives SET metadata='broken' WHERE id=?1",
                [&doc.id],
            )
            .unwrap();
        assert_eq!(store.pending_sidecars().unwrap().len(), 1);
        assert!(store.save_sidecar(&value).unwrap());
        assert!(store.pending_sidecars().unwrap().is_empty());
        doc.sidecar_revision = "r2".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        assert!(
            !store.save_sidecar(&value).unwrap(),
            "Old manifest generations must not be acknowledged as current"
        );
        assert_eq!(
            store.read_source(&doc.id).unwrap().as_deref(),
            Some("Immutable source")
        );
        store.remove_confirmed(&[doc.id]).unwrap();
        let receipts: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM sidecar_sync", [], |row| row.get(0))
            .unwrap();
        assert_eq!(receipts, 0);
    }

    #[test]
    fn source_search_filters_workspace_and_trash_before_candidate_limit() {
        let (_directory, mut store) = setup();
        let mut documents = Vec::new();
        for index in 0..1100 {
            documents.push(Document {
                workspace_id: Some("outside".into()),
                ..document(&format!("outside-{index}"), "body")
            });
            documents.push(Document {
                workspace_id: Some("target".into()),
                trashed_at: Some(1),
                ..document(&format!("trashed-{index}"), "body")
            });
        }
        documents.extend([
            Document {
                workspace_id: Some("target".into()),
                ..document("workspace-hit", "body")
            },
            Document {
                workspace_id: Some("target".into()),
                ..document("active-hit", "body")
            },
            Document {
                workspace_id: Some("archive".into()),
                trashed_at: Some(1),
                ..document("trash-hit", "body")
            },
        ]);
        store.upsert_documents(&documents).unwrap();
        // Bulk-build this diagnostic corpus without thousands of unrelated file
        // writes. Source persistence/repair is covered by separate storage tests.
        let transaction = store.connection.unchecked_transaction().unwrap();
        for document in &documents {
            let body = if document.id.starts_with("outside-") {
                "workspace needle"
            } else if document.id.starts_with("trashed-") {
                "trash needle"
            } else if document.id == "active-hit" {
                "trash needle with extra context that ranks below short hits"
            } else {
                "workspace needle with extra context that ranks below short hits"
            };
            transaction
                .execute(
                    "INSERT INTO source_search(id,title,body) VALUES(?1,?2,?3)",
                    params![document.id, document.title, body],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
        let global = store
            .search_source("workspace needle", None, false, 1000)
            .unwrap();
        assert_eq!(global.len(), 1000);
        assert!(
            !global.iter().any(|id| id == "workspace-hit"),
            "the corpus must exercise more than 1000 higher-ranked out-of-scope hits"
        );
        assert_eq!(
            store
                .search_source("workspace needle", Some("target"), false, 1000)
                .unwrap(),
            ["workspace-hit"]
        );
        assert_eq!(
            store
                .search_source("trash needle", Some("target"), false, 1000)
                .unwrap(),
            ["active-hit"]
        );
        assert_eq!(
            store
                .search_source("workspace needle", Some("archive"), true, 1000)
                .unwrap(),
            ["trash-hit"]
        );
        assert_eq!(
            store
                .search_source("workspace needle", None, true, 1000)
                .unwrap(),
            ["trash-hit"]
        );
    }

    #[test]
    fn metadata_merge_reports_only_accepted_changes() {
        let (_directory, mut store) = setup();
        let mut doc = document("doc-a", "key");
        doc.updated_at = 2;
        assert!(store.merge_documents(std::slice::from_ref(&doc)).unwrap());
        assert!(!store.merge_documents(std::slice::from_ref(&doc)).unwrap());
        let mut stale = doc.clone();
        stale.updated_at = 1;
        stale.title = "Stale title".into();
        assert!(!store.merge_documents(&[stale]).unwrap());
        doc.title = "Changed title".into();
        doc.updated_at = 3;
        assert!(store.merge_documents(std::slice::from_ref(&doc)).unwrap());
        store
            .remove_confirmed(std::slice::from_ref(&doc.id))
            .unwrap();
        assert!(!store.merge_documents(&[doc]).unwrap());
        let workspaces = [Workspace {
            id: "work".into(),
            name: "Work".into(),
            is_default: true,
            ..Default::default()
        }];
        assert!(store.save_workspaces(&workspaces).unwrap());
        assert!(!store.save_workspaces(&workspaces).unwrap());
    }

    #[test]
    fn current_schema_without_legacy_preview_table_reopens_and_preserves_sources() {
        let (directory, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        store
            .save_source("doc-a", "key", "Keep this source")
            .unwrap();
        store
            .connection
            .execute_batch("DROP TABLE link_previews;")
            .unwrap();
        drop(store);
        let store = Store::open_at(directory.path(), API, "user-a").unwrap();
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("Keep this source")
        );
        store
            .save_link_preview("https://example.com", "{}", 1)
            .unwrap();
        assert_eq!(
            store.link_preview("https://example.com").unwrap(),
            Some((1, "{}".into()))
        );
    }

    #[test]
    fn restart_loads_metadata_and_real_markdown() {
        let (temp, mut store) = setup();
        store
            .upsert_documents(&[document("doc-a", "source-a")])
            .unwrap();
        assert_eq!(store.pending_sources().unwrap().len(), 1);
        assert!(
            store
                .save_source("doc-a", "source-a", "# Actual Markdown\n\nReadable source.")
                .unwrap()
        );
        let dir = store.account_dir().to_owned();
        drop(store);
        let store = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert_eq!(store.load_documents().unwrap()[0].id, "doc-a");
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("# Actual Markdown\n\nReadable source.")
        );
        assert!(
            dir.join("documents/doc-a").read_dir().unwrap().any(|e| e
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "md"))
        );
        assert!(store.pending_sources().unwrap().is_empty());
    }

    #[test]
    fn stale_download_cannot_replace_new_source_generation() {
        let (_temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "old")]).unwrap();
        store.save_source("doc-a", "old", "old text").unwrap();
        store.upsert_documents(&[document("doc-a", "new")]).unwrap();
        assert!(!store.save_source("doc-a", "old", "late old text").unwrap());
        assert_eq!(store.read_source("doc-a").unwrap(), None);
        assert_eq!(store.pending_sources().unwrap().len(), 1);
        store.save_source("doc-a", "new", "new text").unwrap();
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("new text")
        );
    }

    #[test]
    fn metadata_changes_do_not_redownload_immutable_source() {
        let (_temp, mut store) = setup();
        let mut doc = document("doc-a", "source-a");
        store.upsert_documents(&[doc.clone()]).unwrap();
        store
            .save_source("doc-a", "source-a", "stable source")
            .unwrap();
        doc.title = "Renamed".into();
        doc.updated_at += 1;
        store.upsert_documents(&[doc]).unwrap();
        assert!(store.pending_sources().unwrap().is_empty());
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("stable source")
        );
        assert_eq!(
            store.search_source("Renamed", None, false, 20).unwrap(),
            vec!["doc-a"]
        );
    }

    #[test]
    fn missing_or_corrupt_files_reenter_download_queue() {
        let (_temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        store.save_source("doc-a", "key", "original").unwrap();
        let path = store.source_path("doc-a", "key").unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(store.pending_sources().unwrap().len(), 1);
        assert_eq!(store.read_source("doc-a").unwrap(), None);
        store.save_source("doc-a", "key", "original").unwrap();
        fs::write(path, "corrupted").unwrap();
        assert_eq!(store.read_source("doc-a").unwrap(), None);
        assert_eq!(store.pending_sources().unwrap().len(), 1);
        assert!(
            store
                .search_source("original", None, false, 20)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn interrupted_file_write_has_no_availability_receipt() {
        let (_temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        let path = store.source_path("doc-a", "key").unwrap();
        private_directory(path.parent().unwrap()).unwrap();
        fs::write(path, "orphan after crash before receipt").unwrap();
        assert_eq!(store.read_source("doc-a").unwrap(), None);
        assert_eq!(store.pending_sources().unwrap().len(), 1);
        assert!(store.save_source("doc-a", "key", "").unwrap());
        assert_eq!(store.read_source("doc-a").unwrap().as_deref(), Some(""));
        assert!(store.pending_sources().unwrap().is_empty());
    }

    #[test]
    fn accounts_and_deployments_are_isolated_and_old_handles_cannot_resurrect_erased_data() {
        let (temp, mut first) = setup();
        first.upsert_documents(&[document("doc-a", "key")]).unwrap();
        first
            .save_source("doc-a", "key", "private account A")
            .unwrap();
        let old = Store::open_at(temp.path(), API, "user-a").unwrap();
        let second = Store::open_at(temp.path(), API, "user-b").unwrap();
        let other_deployment =
            Store::open_at(temp.path(), "https://other.convex.site", "user-a").unwrap();
        assert!(second.load_documents().unwrap().is_empty());
        assert!(other_deployment.load_documents().unwrap().is_empty());
        first.erase().unwrap();
        let reopened = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert!(old.load_documents().is_err());
        assert!(reopened.load_documents().unwrap().is_empty());
    }

    #[test]
    fn only_confirmed_deletions_remove_content_and_paths_never_use_titles() {
        let (_temp, mut store) = setup();
        let mut first = document("doc-a", "key");
        first.title = "../../escape".into();
        store
            .upsert_documents(&[first, document("doc-b", "key")])
            .unwrap();
        store.save_source("doc-a", "key", "A").unwrap();
        store.save_source("doc-b", "key", "B").unwrap();
        assert_eq!(
            store.missing_ids(&HashSet::from(["doc-a".into()])).unwrap(),
            vec!["doc-b"]
        );
        assert_eq!(store.load_documents().unwrap().len(), 2);
        store.remove_confirmed(&["doc-b".into()]).unwrap();
        assert_eq!(store.load_documents().unwrap().len(), 1);
        assert_eq!(store.read_source("doc-a").unwrap().as_deref(), Some("A"));
        assert!(
            store
                .upsert_documents(&[document("../escape", "key")])
                .is_err()
        );
    }

    #[test]
    fn accepted_deletion_survives_stale_sync_writes_and_reopening_the_cache() {
        let (temp, mut store) = setup();
        let doc = document("doc-a", "key");
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        store
            .remove_confirmed(std::slice::from_ref(&doc.id))
            .unwrap();
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        assert!(store.load_documents().unwrap().is_empty());
        drop(store);
        let mut store = Store::open_at(temp.path(), API, "user-a").unwrap();
        store.upsert_documents(&[doc]).unwrap();
        assert!(store.load_documents().unwrap().is_empty());
    }

    #[test]
    fn trash_and_restore_survive_restart_without_losing_source_receipts() {
        let (temp, mut store) = setup();
        let mut doc = document("doc-a", "body");
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        store
            .save_source("doc-a", "body", "Keep my notes and transcript")
            .unwrap();
        doc.trashed_at = Some(1000);
        doc.updated_at += 1;
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        drop(store);
        let mut store = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert_eq!(store.load_documents().unwrap()[0].trashed_at, Some(1000));
        assert_eq!(
            store.read_source("doc-a").unwrap().as_deref(),
            Some("Keep my notes and transcript")
        );
        doc.trashed_at = None;
        doc.updated_at += 1;
        store.upsert_documents(&[doc]).unwrap();
        drop(store);
        let store = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert_eq!(store.load_documents().unwrap()[0].trashed_at, None);
        assert!(store.pending_sources().unwrap().is_empty());
    }

    #[test]
    fn symbolic_links_cannot_redirect_cache_reads_or_writes() {
        use std::os::unix::fs::symlink;
        let (temp, mut store) = setup();
        store
            .upsert_documents(&[document("doc-a", "key"), document("doc-b", "key")])
            .unwrap();
        store.save_source("doc-a", "key", "source").unwrap();
        let outside = temp.path().join("outside.md");
        fs::write(&outside, "private unrelated data").unwrap();
        let source = store.source_path("doc-a", "key").unwrap();
        fs::remove_file(&source).unwrap();
        symlink(&outside, &source).unwrap();
        assert_eq!(store.read_source("doc-a").unwrap(), None);
        assert_eq!(store.pending_sources().unwrap().len(), 2);
        store
            .save_source("doc-a", "key", "repaired source")
            .unwrap();
        assert_eq!(
            fs::read_to_string(&outside).unwrap(),
            "private unrelated data"
        );
        assert!(
            !fs::symlink_metadata(&source)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let outside_dir = temp.path().join("outside-directory");
        fs::create_dir(&outside_dir).unwrap();
        symlink(&outside_dir, store.account_dir().join("documents/doc-b")).unwrap();
        assert!(
            store
                .save_source("doc-b", "key", "must not escape")
                .is_err()
        );
        assert_eq!(fs::read_dir(&outside_dir).unwrap().count(), 0);
    }

    #[test]
    fn damaged_generation_marker_is_replaced_atomically_without_losing_content() {
        let (temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        store.save_source("doc-a", "key", "source").unwrap();
        fs::write(store.account_dir().join(".generation"), "").unwrap();
        let recovered = Store::open_at(temp.path(), API, "user-a").unwrap();
        assert_eq!(
            recovered.read_source("doc-a").unwrap().as_deref(),
            Some("source")
        );
        assert!(store.load_documents().is_err());
    }

    #[test]
    fn an_erased_generation_rejects_a_late_worker_write() {
        let (temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        let mut late = Store::open_at(temp.path(), API, "user-a").unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            receive.recv().unwrap();
            late.save_source("doc-a", "key", "must not resurrect")
        });
        store.erase().unwrap();
        let fresh = Store::open_at(temp.path(), API, "user-a").unwrap();
        send.send(()).unwrap();
        assert!(handle.join().unwrap().is_err());
        assert!(fresh.load_documents().unwrap().is_empty());
    }

    #[test]
    fn source_files_and_database_are_private() {
        let (_temp, mut store) = setup();
        store.upsert_documents(&[document("doc-a", "key")]).unwrap();
        store.save_source("doc-a", "key", "source").unwrap();
        for path in [
            store.account_dir().join("library.sqlite"),
            store.source_path("doc-a", "key").unwrap(),
        ] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            fs::metadata(store.account_dir())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }

    #[test]
    fn local_197_document_open_and_read_baseline() {
        let (temp, mut store) = setup();
        let documents: Vec<_> = (0..197)
            .map(|i| document(&format!("doc-{i}"), "key"))
            .collect();
        store.upsert_documents(&documents).unwrap();
        let content =
            "# Local source\n\n".to_owned() + &"Readable cached Markdown content. ".repeat(200);
        for doc in &documents {
            store.save_source(&doc.id, "key", &content).unwrap();
        }
        drop(store);
        let start = std::time::Instant::now();
        let store = Store::open_at(temp.path(), API, "user-a").unwrap();
        let documents = store.load_documents().unwrap();
        let opened = start.elapsed();
        let start = std::time::Instant::now();
        for doc in &documents {
            assert_eq!(
                store.read_source(&doc.id).unwrap().as_deref(),
                Some(content.as_str())
            );
        }
        eprintln!(
            "local cache benchmark: 197 metadata rows open in {:?}; 197 source reads in {:?}",
            opened,
            start.elapsed()
        );
    }
    #[test]
    fn v2_migration_and_property_edits_keep_source_receipts_and_persist_tags() {
        let directory = tempfile::tempdir().unwrap();
        let mut store =
            Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        let mut doc = Document {
            id: "article".into(),
            title: "Original".into(),
            source_key: "body".into(),
            updated_at: 1,
            ..Default::default()
        };
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        store
            .save_source("article", "body", "Offline original source")
            .unwrap();
        store
            .connection
            .execute_batch("ALTER TABLE documents DROP COLUMN cover_source_url; ALTER TABLE documents DROP COLUMN tags; ALTER TABLE documents DROP COLUMN trashed_at; ALTER TABLE documents DROP COLUMN sidecar_revision; DROP TABLE sidecar_sync; DROP TABLE original_files; ALTER TABLE documents DROP COLUMN source_kind; ALTER TABLE documents DROP COLUMN x_content; PRAGMA user_version=2;")
            .unwrap();
        drop(store);
        let mut store =
            Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        assert!(store.load_documents().unwrap()[0].tags.is_empty());
        doc.title = "Renamed".into();
        doc.tags = vec!["Ideas".into()];
        doc.workspace_id = Some("research".into());
        doc.updated_at = 2;
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        drop(store);
        let store = Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        assert_eq!(store.load_documents().unwrap()[0].tags, ["Ideas"]);
        assert_eq!(
            store.read_source("article").unwrap().as_deref(),
            Some("Offline original source")
        );
        assert_eq!(
            store.search_source("Renamed", None, false, 20).unwrap(),
            ["article"]
        );
    }

    #[test]
    fn v1_migration_preserves_markdown_and_workspace_selection_survives_restart() {
        let directory = tempfile::tempdir().unwrap();
        let mut store =
            Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        let doc = Document {
            id: "article".into(),
            title: "Title".into(),
            source_key: "v1".into(),
            ..Default::default()
        };
        store.upsert_documents(std::slice::from_ref(&doc)).unwrap();
        store
            .save_source("article", "v1", "# Keep this source")
            .unwrap();
        // Recreate the shape of a v1 library, including its real source receipt.
        store.connection.execute_batch("ALTER TABLE documents DROP COLUMN workspace_id; ALTER TABLE documents DROP COLUMN cover_source_url; ALTER TABLE documents DROP COLUMN tags; ALTER TABLE documents DROP COLUMN trashed_at; DROP TABLE library_settings; ALTER TABLE documents DROP COLUMN sidecar_revision; DROP TABLE sidecar_sync; DROP TABLE original_files; ALTER TABLE documents DROP COLUMN source_kind; ALTER TABLE documents DROP COLUMN x_content; PRAGMA user_version=1;").unwrap();
        drop(store);
        let mut store =
            Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        assert_eq!(
            store.read_source("article").unwrap().as_deref(),
            Some("# Keep this source")
        );
        assert!(store.load_documents().unwrap()[0].workspace_id.is_none());
        let doc = Document {
            workspace_id: Some("work".into()),
            ..doc
        };
        store.upsert_documents(&[doc]).unwrap();
        store
            .save_workspaces(&[Workspace {
                id: "work".into(),
                name: "Work".into(),
                is_default: true,
                ..Default::default()
            }])
            .unwrap();
        store.save_selected_workspace(Some("work")).unwrap();
        drop(store);
        let store = Store::open_at(directory.path(), "https://test.convex.site", "owner").unwrap();
        assert_eq!(store.selected_workspace().unwrap().as_deref(), Some("work"));
        assert_eq!(store.load_workspaces().unwrap()[0].name, "Work");
        assert_eq!(
            store.load_documents().unwrap()[0].workspace_id.as_deref(),
            Some("work")
        );
        assert!(
            store.pending_sources().unwrap().is_empty(),
            "workspace changes do not redownload immutable source"
        );
        let other = Store::open_at(
            directory.path(),
            "https://test.convex.site",
            "another-owner",
        )
        .unwrap();
        assert!(other.load_workspaces().unwrap().is_empty());
        assert!(other.selected_workspace().unwrap().is_none());
    }

    #[test]
    fn v8_migration_reseeds_original_metadata_and_preserves_saved_source_and_ai() {
        let (_temp, mut store) = setup();
        let mut doc = document("original-migration", "raw:1");
        doc.sidecar_revision = "r1".into();
        store.upsert_documents(&[doc.clone()]).unwrap();
        store
            .save_source(&doc.id, &doc.source_key, "Immutable source")
            .unwrap();
        let value = crate::client::Sidecar {
            id: doc.id.clone(),
            source_key: doc.source_key.clone(),
            revision: "r1".into(),
            original: None,
            book_outline: Vec::new(),
            book_cover_start: None,
            pdf_reading: None,
            notes_text: "Saved note".into(),
            notes_html: None,
            ai: crate::client::AiDocument {
                id: doc.id.clone(),
                source_key: doc.source_key.clone(),
                summary: Some("Saved summary".into()),
                cleaned_transcript_included: Some(true),
                ..Default::default()
            },
            annotations: crate::client::Annotations {
                document_id: doc.id.clone(),
                source_key: doc.source_key.clone(),
                ..Default::default()
            },
        };
        store.save_sidecar(&value).unwrap();
        store.connection.execute_batch("DROP TABLE original_files; ALTER TABLE documents DROP COLUMN cover_source_url; ALTER TABLE sidecar_sync DROP COLUMN has_original; ALTER TABLE sidecar_sync DROP COLUMN book_outline; ALTER TABLE sidecar_sync DROP COLUMN book_cover_start; ALTER TABLE documents DROP COLUMN source_kind; ALTER TABLE documents DROP COLUMN x_content; PRAGMA user_version=8;").unwrap();
        drop(store);
        let store = Store::open_at(_temp.path(), API, "user-a").unwrap();
        assert_eq!(
            store.read_source(&doc.id).unwrap().as_deref(),
            Some("Immutable source")
        );
        assert_eq!(
            store.read_ai(&doc.id).unwrap().unwrap().summary.as_deref(),
            Some("Saved summary")
        );
        assert_eq!(store.pending_sidecars().unwrap().len(), 1);
        assert!(store.load_originals().unwrap().is_empty());
    }
}
