//! Account-private image bytes and Markdown demand discovery.
//! Loading, decoding, readiness, dimensions and eviction belong to image_store.
use crate::{client::Document, sync::Cache};
use rune_kit::markdown::{Block, parse};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::sync::OnceLock;
use std::time::Duration;

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_IMAGES: usize = 16;
const BOOK_COVER_PREFIX: &str = "savit-book-cover:";
const X_IMAGE_PREFIX: &str = "savit-x-image:";
const X_AVATAR_PREFIX: &str = "savit-x-avatar-v1:";
const IMPORTED_IMAGE_PREFIX: &str = "savit-imported-image-v1:";

pub(crate) fn x_image_key(url: &str) -> String {
    format!("{X_IMAGE_PREFIX}{url}")
}

pub(crate) fn x_avatar_key(handle: &str) -> Option<String> {
    ((1..=15).contains(&handle.len()) && handle.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then(|| format!("{X_AVATAR_PREFIX}{}", handle.to_ascii_lowercase()))
}

pub(crate) fn book_cover_key(document: &str, source: &str) -> String {
    format!("{BOOK_COVER_PREFIX}{document}/{source}")
}

pub(crate) fn imported_image_key(document: &str, version: &str) -> String {
    format!("{IMPORTED_IMAGE_PREFIX}{document}/{version}")
}

pub(crate) fn fetch_reader_image(
    session: Option<&crate::client::Session>,
    cache: &Cache,
    active: &impl Fn() -> bool,
    key: &str,
) -> Option<Vec<u8>> {
    if let Some(file) = key.strip_prefix(IMPORTED_IMAGE_PREFIX) {
        let (document, version) = file.split_once('/')?;
        return fetch_imported_image(session, cache, active, document, version);
    }
    if let Some(url) = key.strip_prefix(X_IMAGE_PREFIX) {
        let url = reqwest::Url::parse(url).ok()?;
        if !safe_image_url(&url) || url.host_str() != Some("pbs.twimg.com") || url.port().is_some() {
            return None;
        }
        return read_image_response(x_http().get(url).timeout(Duration::from_secs(6)).send().ok()?);
    }
    if let Some(handle) = key.strip_prefix(X_AVATAR_PREFIX) {
        return fetch_x_avatar(handle, active);
    }
    if let Some(book) = key.strip_prefix(BOOK_COVER_PREFIX) {
        let (id, source) = book.split_once('/')?;
        let url = crate::client::book_cover_url(session?, id, source).ok()??;
        return fetch(&url, Duration::from_secs(8));
    }
    let timeout = Duration::from_secs(if key.ends_with("/favicon.ico") { 4 } else { 6 });
    if session.is_none() {
        let (response, final_url) = crate::unfurl::public_response(key, "image/*", timeout)?;
        return safe_image_url(&final_url).then(|| read_image_response(response)).flatten();
    }
    fetch(key, timeout)
}

fn x_http() -> &'static reqwest::blocking::Client {
    static X_HTTP: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    X_HTTP.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("valid public X asset HTTP client")
    })
}

fn avatar_url(value: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(value).ok()?;
    (safe_image_url(&url) && url.host_str() == Some("pbs.twimg.com") && url.port().is_none()
        && url.path().starts_with("/profile_images/"))
        .then_some(url)
}

fn fetch_x_avatar(handle: &str, active: &impl Fn() -> bool) -> Option<Vec<u8>> {
    x_avatar_key(handle)?;
    #[derive(serde::Deserialize)]
    struct Profile {
        screen_name: String,
        avatar_url: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Payload {
        user: Profile,
    }
    let http = x_http();
    let response = http
        .get(format!("https://api.fxtwitter.com/2/profile/{handle}"))
        .timeout(Duration::from_secs(4))
        .send().ok()?;
    let profile: Payload = serde_json::from_slice(
        &read_bounded(response.error_for_status().ok()?, 128 * 1024)?,
    ).ok()?;
    if !profile.user.screen_name.eq_ignore_ascii_case(handle) || !active() {
        return None;
    }
    let url = avatar_url(profile.user.avatar_url.as_deref()?)?;
    let fetch = |image| read_image_response(http.get(image).timeout(Duration::from_secs(4)).send().ok()?);
    if let Some((name, extension)) = url.path().rsplit_once('.')
        && let Some(stem) = name.strip_suffix("_normal")
    {
        let mut larger = url.clone();
        larger.set_path(&format!("{stem}_200x200.{extension}"));
        if let Some(bytes) = fetch(larger) {
            return Some(bytes);
        }
    }
    active().then(|| fetch(url)).flatten()
}

fn fetch_imported_image(
    session: Option<&crate::client::Session>,
    cache: &Cache,
    active: &impl Fn() -> bool,
    document: &str,
    version: &str,
) -> Option<Vec<u8>> {
    const LIMIT: usize = crate::store::file_imports::MAX_BYTES;
    let local = cache
        .access(active, |store| store.image_original_path(document, version))
        .ok()
        .flatten()
        .flatten();
    if let Some(path) = local
        && let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
        && let Some(bytes) = read_bounded(file, LIMIT)
        && let Some(preview) = crate::image_analysis::preview(&bytes)
    {
        return Some(preview);
    }
    if !active() {
        return None;
    }
    let ticket = crate::client::request_original_ticket(session?, document, version, false).ok()?;
    if ticket.user_id != cache.user
        || ticket.file.document_id != document
        || ticket.file.version != version
        || !ticket.file.mime_type.starts_with("image/")
        || ticket.file.size.is_some_and(|bytes| bytes > LIMIT as u64)
        || !active()
    {
        return None;
    }
    let url = reqwest::Url::parse(&ticket.url).ok()?;
    if !safe_image_url(&url)
        || url.port_or_known_default() != Some(443)
        || url.host_str().is_none_or(|host| !host.ends_with(".r2.cloudflarestorage.com"))
    {
        return None;
    }
    static STORAGE: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    let http = STORAGE.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("valid original image HTTP client")
    });
    let response = http.get(url).timeout(Duration::from_secs(16)).send().ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > LIMIT as u64) {
        return None;
    }
    let bytes = read_bounded(response, LIMIT)?;
    if !active()
        || ticket.file.size.is_some_and(|size| size != bytes.len() as u64)
        || ticket.file.sha256.is_some_and(|digest| key(&bytes) != digest)
    {
        return None;
    }
    crate::image_analysis::preview(&bytes)
}

pub(crate) fn requested_urls(document: &Document, source: &str) -> Vec<String> {
    let mut urls = Vec::new();
    if let Some(hero) = &document.thumbnail_url {
        urls.push(hero.clone());
    }
    image_urls(&parse(source), &mut urls);
    // The cached hero replaces this origin URL; it does not need another fetch
    // merely because the original Markdown also includes the cover.
    if let Some(original) = document.cover_source_url.as_deref() {
        urls.retain(|url| {
            url != original || document.thumbnail_url.as_deref() == Some(url.as_str())
        });
    }
    let mut seen = HashSet::new();
    urls.retain(|url| {
        !url.starts_with(BOOK_COVER_PREFIX)
            && !url.starts_with(X_AVATAR_PREFIX)
            && seen.insert(url.clone())
    });
    urls.truncate(MAX_IMAGES);
    urls
}

fn image_urls(blocks: &[Block], urls: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Image { src, .. } => urls.push(src.clone()),
            Block::Quote(children) => image_urls(children, urls),
            Block::List { items, .. } => {
                for children in items {
                    image_urls(children, urls);
                }
            }
            _ => {}
        }
    }
}
fn key(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn x_image_cache_name(url: &str) -> String {
    key(&x_image_key(url))
}

pub(crate) fn read(cache: &Cache, url: &str, active: &impl Fn() -> bool) -> Option<Vec<u8>> {
    cache
        .access(active, |store| {
            let directory = if let Some(url) = url.strip_prefix(X_IMAGE_PREFIX) {
                if !store.has_current_x_image(url)? { return Ok(None); }
                store.account_dir().join("x-images")
            } else {
                store.account_dir().join("images")
            };
            let Ok(metadata) = fs::symlink_metadata(&directory) else {
                return Ok(None);
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Ok(None);
            }
            let path = directory.join(key(url));
            let Ok(file) = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)
            else {
                return Ok(None);
            };
            let metadata = file.metadata().map_err(|e| e.to_string())?;
            if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES as u64 {
                return Ok(None);
            }
            if url.starts_with(X_AVATAR_PREFIX)
                && metadata.modified().ok().and_then(|time| time.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(7 * 24 * 60 * 60))
            {
                return Ok(None);
            }
            let mut bytes = Vec::new();
            file.take(MAX_IMAGE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            Ok((bytes.len() <= MAX_IMAGE_BYTES).then_some(bytes))
        })
        .ok()
        .flatten()
        .flatten()
}
pub(crate) fn write(cache: &Cache, url: &str, bytes: &[u8], active: &impl Fn() -> bool) {
    if bytes.len() > MAX_IMAGE_BYTES {
        return;
    }
    let _ = cache.access(active, |store| {
        let directory = if let Some(url) = url.strip_prefix(X_IMAGE_PREFIX) {
            if !store.has_current_x_image(url)? { return Ok(()); }
            store.account_dir().join("x-images")
        } else {
            store.account_dir().join("images")
        };
        if fs::symlink_metadata(&directory).is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir())
        {
            return Err("Unsafe image cache directory.".into());
        }
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        // Cache::access serializes this write with account deletion; no network
        // or image decoding is performed while the account cache lock is held.
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(&directory).map_err(|e| e.to_string())?;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        file.write_all(bytes)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        file.persist(directory.join(key(url)))
            .map_err(|e| e.to_string())?;
        File::open(directory)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())
    });
}
fn safe_image_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(crate) fn fetch(url: &str, timeout: Duration) -> Option<Vec<u8>> {
    let url = reqwest::Url::parse(url).ok()?;
    if !safe_image_url(&url) {
        return None;
    }
    static HTTP: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    let http = HTTP.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() > 5 {
                    attempt.error("Too many image redirects")
                } else if safe_image_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.error("Image redirects must remain HTTPS without credentials")
                }
            }))
            .user_agent("SavitDesktop/0.1 Rune")
            .build()
            .expect("valid image HTTP client")
    });
    read_image_response(http.get(url).timeout(timeout).send().ok()?)
}

fn read_image_response(response: reqwest::blocking::Response) -> Option<Vec<u8>> {
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|n| n > MAX_IMAGE_BYTES as u64)
    {
        return None;
    }
    read_bounded(response, MAX_IMAGE_BYTES)
}

fn read_bounded(reader: impl Read, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = include_bytes!("../assets/savit-icon.png");

    #[test]
    fn x_avatars_share_author_keys_and_accept_only_profile_images() {
        assert_eq!(x_avatar_key("Karpathy"), x_avatar_key("karpathy"));
        assert!(x_avatar_key("handle/other").is_none());
        assert!(x_avatar_key("").is_none());
        assert!(avatar_url("https://pbs.twimg.com/profile_images/42/avatar_normal.jpg").is_some());
        assert!(avatar_url("https://pbs.twimg.com/media/42/photo.jpg").is_none());
        assert!(avatar_url("https://other.test/profile_images/42/avatar.jpg").is_none());
    }
    fn cache(root: &std::path::Path) -> Cache {
        Cache {
            api: "https://images.convex.site".into(),
            user: "image-owner".into(),
            root: Some(root.into()),
        }
    }
    #[test]
    fn only_image_blocks_are_requested_not_links_or_code_examples() {
        let document = Document {
            thumbnail_url: Some("https://example.com/cover.png".into()),
            ..Default::default()
        };
        let urls = requested_urls(
            &document,
            "![Cover](https://example.com/cover.png)\n\n[link](https://example.com/page)\n\n```\n![code](https://example.com/no.png)\n```\n\n![Inline](https://example.com/inline.svg)",
        );
        assert_eq!(
            urls,
            [
                "https://example.com/cover.png",
                "https://example.com/inline.svg"
            ]
        );
    }
    #[test]
    fn cached_cover_does_not_request_its_origin_again_from_markdown() {
        let document = Document {
            thumbnail_url: Some("https://savit.example/media/covers/doc/token".into()),
            cover_source_url: Some("https://example.com/cover.png".into()),
            ..Default::default()
        };
        assert_eq!(
            requested_urls(
                &document,
                "![Cover](https://example.com/cover.png)\n\n![Diagram](https://example.com/diagram.png)"
            ),
            [
                "https://savit.example/media/covers/doc/token",
                "https://example.com/diagram.png"
            ]
        );
    }
    #[test]
    fn private_original_bytes_reopen_offline_and_respect_account_lifetime() {
        let root = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        let url = "https://example.com/image.png";
        write(&cache, url, PNG, &|| true);
        assert_eq!(read(&cache, url, &|| true).as_deref(), Some(PNG));
        write(&cache, url, b"stale", &|| false);
        assert_eq!(read(&cache, url, &|| true).as_deref(), Some(PNG));
        assert!(read(&cache, url, &|| false).is_none());
    }
    #[test]
    fn image_cache_does_not_follow_symbolic_link_directories_or_files() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let cache = cache(root.path());
        let url = "https://example.com/hero.png";
        let directory = cache
            .access(&|| true, |store| Ok(store.account_dir().join("images")))
            .unwrap()
            .unwrap();
        fs::write(outside.path().join(key(url)), b"keep private").unwrap();
        symlink(outside.path(), &directory).unwrap();
        assert!(read(&cache, url, &|| true).is_none());
        write(&cache, url, PNG, &|| true);
        assert_eq!(
            fs::read(outside.path().join(key(url))).unwrap(),
            b"keep private"
        );
        fs::remove_file(&directory).unwrap();
        fs::create_dir(&directory).unwrap();
        symlink(outside.path().join(key(url)), directory.join(key(url))).unwrap();
        assert!(read(&cache, url, &|| true).is_none());
    }
    #[test]
    fn image_redirect_targets_keep_https_and_exclude_credentials() {
        for value in [
            "http://example.com/icon",
            "https://user:pass@example.com/icon",
            "file:///tmp/icon",
        ] {
            assert!(!safe_image_url(&reqwest::Url::parse(value).unwrap()));
        }
        assert!(safe_image_url(
            &reqwest::Url::parse("https://cdn.vox-cdn.com/verge/favicon.ico").unwrap()
        ));
    }

    #[test]
    #[ignore = "public network favicon redirect diagnostic"]
    fn verge_favicon_redirect_smoke() {
        let bytes = fetch(
            "https://www.theverge.com/favicon.ico",
            Duration::from_secs(8),
        )
        .expect("follow Verge's HTTPS redirect to its favicon CDN");
        let icon = image::load_from_memory(&bytes).unwrap();
        assert!(icon.width() <= 256 && icon.height() <= 256);
        for dark in [false, true] {
            let variant = crate::thumbnails::render_icon(&bytes, dark).unwrap();
            std::fs::write(
                if dark {
                    "/tmp/savit-verge-icon-dark.png"
                } else {
                    "/tmp/savit-verge-icon-light.png"
                },
                variant,
            )
            .unwrap();
        }
    }
}
