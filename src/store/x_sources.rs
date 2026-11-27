use super::{Result, Store};
use crate::{
    client::Source,
    x_bookmark_reader::{CachedSource, Post, is_x_bookmark, now_ms},
};
use rusqlite::params;
use std::{collections::HashSet, fs};

impl Store {
    pub(crate) fn load_x_sources(&self) -> Result<Vec<CachedSource>> {
        let _guard = self.guarded()?;
        self.connection.execute(
            "DELETE FROM x_sources WHERE expires_at<=?1 OR NOT EXISTS (
                SELECT 1 FROM documents d WHERE d.id=x_sources.id AND d.source_key=x_sources.source_key AND d.trashed_at IS NULL
            )", [now_ms()],
        ).map_err(|error| error.to_string())?;
        self.trim_x_images()?;
        let mut statement = self.connection.prepare(
            "SELECT x.id,x.payload FROM x_sources x JOIN documents d ON d.id=x.id ORDER BY d.created_at DESC LIMIT 256",
        ).map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| error.to_string())?;
        Ok(rows
            .filter_map(|row| {
                let (id, payload) = row.ok()?;
                serde_json::from_str::<Post>(&payload)
                    .ok()
                    .map(|post| (id, post))
            })
            .collect())
    }

    pub(crate) fn save_x_sources(&self, ids: &[String], sources: &[Source]) -> Result<()> {
        let _guard = self.guarded()?;
        let now = now_ms();
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let mut changed = transaction
            .execute("DELETE FROM x_sources WHERE expires_at<=?1", [now])
            .map_err(|error| error.to_string())?;
        for id in ids {
            let snapshot = sources
                .iter()
                .find(|source| &source.id == id && is_x_bookmark(&source.source_key))
                .and_then(|source| source.x_preview.as_ref().map(|post| (source, post)))
                .filter(|(_, post)| {
                    post.cache_until
                        .is_some_and(|until| until > now && until <= now + 86_400_000)
                });
            if let Some((source, post)) = snapshot {
                let payload = serde_json::to_string(post).map_err(|error| error.to_string())?;
                changed += transaction.execute(
                    "INSERT INTO x_sources(id,source_key,expires_at,payload)
                     SELECT id,source_key,?3,?4 FROM documents WHERE id=?1 AND source_key=?2 AND trashed_at IS NULL
                     ON CONFLICT(id) DO UPDATE SET source_key=excluded.source_key,expires_at=excluded.expires_at,payload=excluded.payload
                     WHERE x_sources.source_key!=excluded.source_key OR x_sources.expires_at!=excluded.expires_at OR x_sources.payload!=excluded.payload",
                    params![id, source.source_key, post.cache_until, payload],
                ).map_err(|error| error.to_string())?;
            } else {
                changed += transaction
                    .execute("DELETE FROM x_sources WHERE id=?1", [id])
                    .map_err(|error| error.to_string())?;
            }
        }
        transaction.commit().map_err(|error| error.to_string())?;
        if changed > 0 {
            self.trim_x_images()?;
        }
        Ok(())
    }

    pub(crate) fn clear_x_sources(&self) -> Result<()> {
        let _guard = self.guarded()?;
        self.connection
            .execute("DELETE FROM x_sources", [])
            .map_err(|error| error.to_string())?;
        self.trim_x_images()
    }

    pub(crate) fn has_current_x_image(&self, url: &str) -> Result<bool> {
        let _guard = self.guarded()?;
        self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM x_sources x JOIN documents d ON x.id=d.id AND x.source_key=d.source_key
                JOIN json_tree(x.payload, '$.presentation') image
                WHERE x.expires_at>?1 AND d.trashed_at IS NULL AND image.key='url' AND image.value=?2)",
            params![now_ms(), url], |row| row.get(0),
        ).map_err(|error| error.to_string())
    }

    fn trim_x_images(&self) -> Result<()> {
        let directory = self.account_dir().join("x-images");
        if !fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.file_type().is_dir()) {
            return Ok(());
        }
        let mut statement = self.connection.prepare(
            "SELECT image.value FROM x_sources x JOIN documents d ON x.id=d.id AND x.source_key=d.source_key
                JOIN json_tree(x.payload, '$.presentation') image
                WHERE x.expires_at>?1 AND d.trashed_at IS NULL AND image.key='url'",
        ).map_err(|error| error.to_string())?;
        let names = statement
            .query_map([now_ms()], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?
            .filter_map(|url| url.ok().map(|url| crate::assets::x_image_cache_name(&url)))
            .collect::<HashSet<_>>();
        if let Ok(entries) = fs::read_dir(directory) {
            for entry in entries.flatten() {
                if !names.contains(entry.file_name().to_string_lossy().as_ref()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }
}
