//! Revocable X source snapshots use the standard reader and account cache.
use crate::{ApiError, Cache, Document, Event, State, client, state::Page};
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_AGE_MS: u64 = 60_000;
const BATCH_SIZE: usize = 40;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Post {
    text: String,
    pub author: String,
    pub title: String,
    max_age_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_until: Option<i64>,
    #[serde(default)]
    pub presentation: Presentation,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Presentation {
    pub images: Vec<Image>,
    pub link_image: Option<Image>,
    links: Vec<Link>,
    media_links: Vec<String>,
}

impl Presentation {
    pub(crate) fn cover(&self) -> Option<&Image> {
        self.images.first().or(self.link_image.as_ref())
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Image {
    pub url: String,
    pub alt: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Link {
    short: String,
    url: String,
    label: String,
}

pub(crate) struct Preview {
    pub post: Post,
    pub markdown: String,
}

struct Entry {
    preview: Option<Preview>,
    expires: Instant,
    refresh: Instant,
}

pub(crate) type CachedSource = (String, Post);

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn cache_deadline(post: &Post, now: Instant) -> Option<Instant> {
    let remaining = post.cache_until?.checked_sub(now_ms())?;
    (remaining > 0).then(|| now + Duration::from_millis(remaining.min(86_400_000) as u64))
}

#[derive(Default)]
pub(crate) struct Previews {
    pub list_visible: Vec<String>,
    pub gallery_visible: Vec<String>,
    entries: HashMap<String, Entry>,
    primed: bool,
    request: Option<Instant>,
    retry: Option<Instant>,
    pub error: Option<String>,
    pub(crate) disk_generation: Arc<AtomicU64>,
}

pub(crate) fn is_x_bookmark(key: &str) -> bool {
    key.starts_with("x-bookmark:")
}

impl Previews {
    pub(crate) fn invalidate(&mut self) {
        self.entries.clear();
        self.primed = false;
        self.request = None;
        self.retry = None;
        self.error = None;
    }

    pub(crate) fn restore(&mut self, sources: Vec<CachedSource>) {
        let now = Instant::now();
        for (id, post) in sources {
            if let Some(expires) = cache_deadline(&post, now) {
                self.entries.entry(id).or_insert_with(|| Entry {
                    preview: Some(Preview {
                        markdown: post_markdown(&post.text, &post.presentation),
                        post,
                    }),
                    expires,
                    refresh: now,
                });
            }
        }
    }

    pub(crate) fn retry(&mut self, id: &str) {
        self.entries.remove(id);
        self.retry = None;
        self.error = None;
    }

    fn fresh(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id).filter(|entry| {
            entry.expires > Instant::now()
                && entry
                    .preview
                    .as_ref()
                    .and_then(|preview| preview.post.cache_until)
                    .is_none_or(|until| until > now_ms())
        })
    }

    pub(crate) fn unavailable(&self, id: &str) -> bool {
        self.fresh(id).is_some_and(|entry| entry.preview.is_none())
    }

    pub(crate) fn get(&self, document: &Document) -> Option<&Preview> {
        if document.trashed_at.is_some() || !is_x_bookmark(&document.source_key) {
            return None;
        }
        self.fresh(&document.id)?.preview.as_ref()
    }

    fn batch<'a>(
        &self,
        selected: Option<&'a String>,
        visible: &'a [String],
        recent: impl Iterator<Item = &'a Document>,
        now: Instant,
    ) -> (Vec<String>, Option<Instant>) {
        let mut seen = HashSet::new();
        let mut next_refresh = None;
        // The first list layout arrives after the cached catalog. Include its likely
        // rows in the same request as the restored selection.
        let nearby = recent
            .take_while(|_| !self.primed)
            .filter(|document| is_x_bookmark(&document.source_key))
            .map(|document| &document.id);
        let ids = selected
            .into_iter()
            .chain(visible)
            .chain(nearby)
            .filter(|id| seen.insert(*id))
            .filter(|id| {
                if let Some(entry) = self.entries.get(*id).filter(|entry| entry.refresh > now) {
                    next_refresh = Some(
                        next_refresh.map_or(entry.refresh, |time: Instant| time.min(entry.refresh)),
                    );
                    return false;
                }
                true
            })
            .take(BATCH_SIZE)
            .cloned()
            .collect();
        (ids, next_refresh)
    }
}

fn append_escaped(output: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            output.push('\\');
        }
        output.push(c);
    }
}

/// Preserve the provider's line breaks while keeping post text out of Markdown syntax.
fn post_markdown(text: &str, presentation: &Presentation) -> String {
    let mut output = String::with_capacity(text.len());
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            output.push_str("  \n");
        }
        for token in line.split_inclusive(char::is_whitespace) {
            let trimmed = token.trim_end();
            if presentation.media_links.iter().any(|link| link == trimmed) {
                continue;
            }
            if let Some(link) = presentation.links.iter().find(|link| link.short == trimmed) {
                output.push('[');
                append_escaped(&mut output, &link.label);
                output.push_str("](<");
                output.push_str(&link.url);
                output.push_str(">)");
                output.push_str(&token[trimmed.len()..]);
                continue;
            }
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                if !trimmed.contains(['<', '>']) && reqwest::Url::parse(trimmed).is_ok() {
                    output.push('<');
                    output.push_str(trimmed);
                    output.push('>');
                    output.push_str(&token[trimmed.len()..]);
                    continue;
                }
            }
            append_escaped(&mut output, token);
        }
    }
    output
}

impl State {
    pub(crate) fn x_card_handle(&self, document: &crate::client::Document) -> Option<String> {
        document.x_handle().or_else(|| {
            self.reader.x_previews.get(document)?.post.author.strip_prefix('@').map(str::to_owned)
        })
    }

    pub(crate) fn x_card_avatar(&self, document: &crate::client::Document) -> Option<String> {
        use crate::client::XKind;
        if !matches!(document.x_kind(), Some(XKind::Tweet | XKind::Thread)) {
            return None;
        }
        crate::assets::x_avatar_key(&self.x_card_handle(document)?)
    }

    pub(crate) fn poll_x_previews(&mut self, tx: &mut Tx) -> bool {
        if self.demo
            || self.page != Page::Library
            || self.library.trash
            || self.x_bookmarks.working == Some(crate::x_bookmarks::Operation::Disconnect)
        {
            return false;
        }
        let Some(session) = self.connection.session.clone() else {
            return false;
        };
        let gallery = self.is_gallery();
        let selected = self
            .reader
            .selected
            .as_deref()
            .and_then(|id| self.library.document(id));
        let now = Instant::now();
        let cache = &mut self.reader.x_previews;
        let previous = cache.entries.len();
        cache.entries.retain(|_, entry| entry.expires > now);
        let changed = previous != cache.entries.len();
        if let Some(expires) = cache.entries.values().map(|entry| entry.expires).min() {
            tx.wake_after(expires - now);
        }
        if cache.request.is_some() {
            return changed;
        }
        if let Some(retry) = cache.retry.filter(|retry| *retry > now) {
            tx.wake_after(retry - now);
            return changed;
        }
        let visible = if gallery {
            cache.gallery_visible.as_slice()
        } else if self.shell.sources.is_open() {
            cache.list_visible.as_slice()
        } else {
            &[]
        };
        let selected = selected
            .filter(|doc| !gallery && doc.trashed_at.is_none() && is_x_bookmark(&doc.source_key));
        let (ids, next_refresh) = cache.batch(
            selected.map(|doc| &doc.id),
            visible,
            self.library.visible_documents(),
            now,
        );
        if let Some(refresh) = next_refresh {
            tx.wake_after(refresh - now);
        }
        if !ids.is_empty() {
            cache.request = Some(now);
            let generation = cache.disk_generation.clone();
            let expected = generation.load(Ordering::SeqCst);
            let worker = self.worker();
            std::thread::spawn(move || {
                if worker.active() {
                    let result = client::x_previews(&session, &ids).and_then(|batch| {
                        if session.user.id.as_deref() != Some(batch.user_id.as_str()) {
                            return Err(ApiError::Unauthorized);
                        }
                        if let Ok(cache) = Cache::for_session(&session) {
                            let _ = cache.access(
                                &|| {
                                    worker.active() && generation.load(Ordering::SeqCst) == expected
                                },
                                |store| store.save_x_sources(&ids, &batch.sources),
                            );
                        }
                        Ok(batch.sources)
                    });
                    worker.send(Event::XPreviews(now, ids, result));
                }
            });
        }
        changed
    }

    pub(crate) fn x_previews_received(
        &mut self,
        started: Instant,
        ids: Vec<String>,
        result: Result<Vec<client::Source>, ApiError>,
    ) {
        let cache = &mut self.reader.x_previews;
        if cache.request != Some(started) {
            return;
        }
        cache.request = None;
        let now = Instant::now();
        let rows = match result {
            Ok(rows) => rows,
            Err(error) => {
                cache.retry = Some(now + Duration::from_secs(8));
                cache.error = Some(error.message());
                return;
            }
        };
        cache.retry = None;
        cache.error = None;
        cache.primed = true;
        let mut sources: HashMap<_, _> = rows
            .into_iter()
            .map(|source| (source.id.clone(), source))
            .collect();
        for id in ids {
            let post = sources.remove(&id).and_then(|source| {
                let document = self.library.document(&id)?;
                (document.trashed_at.is_none() && document.source_key == source.source_key)
                    .then_some(source.x_preview)
                    .flatten()
            });
            let max_age = post
                .as_ref()
                .map_or(MAX_AGE_MS, |post| post.max_age_ms.min(MAX_AGE_MS));
            let expires = if let Some(post) = &post {
                if post.cache_until.is_some() {
                    cache_deadline(post, now).unwrap_or(now)
                } else {
                    started + Duration::from_millis(max_age)
                }
            } else {
                started + Duration::from_millis(max_age)
            };
            let preview = post.filter(|_| expires > now).map(|post| Preview {
                markdown: post_markdown(&post.text, &post.presentation),
                post,
            });
            let expires = if expires > now {
                expires
            } else {
                now + Duration::from_secs(3)
            };
            let refresh = if preview.is_some() && max_age == MAX_AGE_MS {
                (started + Duration::from_millis(max_age) - Duration::from_secs(8))
                    .max(now + Duration::from_secs(1))
                    .min(expires)
            } else {
                expires
            };
            cache.entries.insert(
                id,
                Entry {
                    preview,
                    expires,
                    refresh,
                },
            );
        }
        self.gallery.image_style = None;
        self.request_reader_images();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn x_bookmarks_reopen_from_the_local_library_with_text_and_cached_cover() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache {
            api: "https://local-reader.invalid".into(),
            user: "owner".into(),
            root: Some(directory.path().into()),
        };
        let mut state = State::default();
        crate::scenes::library_scene(&mut state);
        let document = &mut state.library.documents[0];
        document.title = "X bookmark".into();
        document.kind = "web_article".into();
        document.source_key = "x-bookmark:42".into();
        let id = document.id.clone();
        let url = "https://pbs.twimg.com/media/local-reader.jpg";
        let photo = crate::assets::x_image_key(url);
        let mut response = client::Source {
            id: id.clone(),
            source_key: document.source_key.clone(),
            content: None,
            ready: false,
            preview_only: false,
            x_preview: Some(Post {
                title: "Saved post".into(),
                author: "@writer".into(),
                text: "Local X bookmark body".into(),
                max_age_ms: MAX_AGE_MS,
                cache_until: Some(now_ms() + 3_600_000),
                presentation: Presentation {
                    images: vec![Image {
                        url: url.into(),
                        alt: None,
                        width: Some(800),
                        height: Some(400),
                    }],
                    ..Default::default()
                },
            }),
        };
        cache
            .access(&|| true, |store| {
                store.upsert_documents(std::slice::from_ref(document))?;
                store.save_x_sources(std::slice::from_ref(&id), std::slice::from_ref(&response))
            })
            .unwrap();
        crate::assets::write(&cache, &photo, b"cached original", &|| true);
        let rows = cache
            .access(&|| true, |store| store.load_x_sources())
            .unwrap()
            .unwrap();
        state.reader.x_previews.restore(rows);
        state.select(id.clone());
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 930.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.text.as_deref() == Some("Local X bookmark body"))
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("source-cover-slot"))
        );
        assert_eq!(
            crate::assets::read(&cache, &photo, &|| true).as_deref(),
            Some(b"cached original".as_slice())
        );

        response.x_preview = None;
        cache
            .access(&|| true, |store| {
                store.save_x_sources(std::slice::from_ref(&id), &[response])?;
                assert!(store.load_x_sources()?.is_empty());
                Ok(())
            })
            .unwrap();
        assert!(crate::assets::read(&cache, &photo, &|| true).is_none());
    }

    #[test]
    fn initial_batch_primes_bookmarks_before_list_layout() {
        let mut state = State::default();
        crate::scenes::library_scene(&mut state);
        let mut documents = Vec::new();
        for index in 0..45 {
            let mut document = state.library.documents[0].clone();
            document.id = index.to_string();
            document.source_key = format!("x-bookmark:{index}");
            documents.push(document);
        }
        let cache = &mut state.reader.x_previews;
        let selected = &documents[44].id;
        let (initial, _) = cache.batch(Some(selected), &[], documents.iter(), Instant::now());
        assert_eq!(initial[0], "44");
        assert_eq!(initial[1], "0");
        assert_eq!(initial.len(), BATCH_SIZE);

        cache.primed = true;
        let visible = [selected.clone(), documents[0].id.clone()];
        let (visible, _) = cache.batch(Some(selected), &visible, documents.iter(), Instant::now());
        assert_eq!(visible, ["44", "0"]);
    }

    #[test]
    fn x_bookmark_prefetch_uses_the_standard_reader_and_stays_warm_across_selection() {
        for dark in [false, true] {
            let mut state = State::default();
            crate::scenes::library_scene(&mut state);
            for (index, document) in state.library.documents[..2].iter_mut().enumerate() {
                document.title = "X bookmark".into();
                document.kind = "web_article".into();
                document.source_key = format!("x-bookmark:{index}");
                document.source_url = Some(format!("https://x.com/i/web/status/{index}"));
            }
            state.reader.sources.remove("one");
            state.reader.sources.remove("two");
            state.reader.source = None;
            let mut rt = Runtime::new(state, crate::ui::view, (960.0, 930.0), Env::new(dark, 1.0));
            rt.update(|state, tx| {
                state.select("one".into());
                tx.instant();
            });
            rt.frame(0.0);
            assert!(rt.elements().iter().any(|element| {
                element.key.as_deref() == Some("x-social-reader") && !element.exiting
            }));
            assert!(!rt.elements().iter().any(|element| {
                element.key.as_deref() == Some("source-status-title") && !element.exiting
            }));
            let started = Instant::now();
            let ids = vec!["one".into(), "two".into()];
            let rows = ["one", "two"]
                .into_iter()
                .enumerate()
                .map(|(index, id)| client::Source {
                    id: id.into(),
                    source_key: format!("x-bookmark:{index}"),
                    ready: false,
                    content: None,
                    preview_only: false,
                    x_preview: Some(Post {
                        title: format!("Post {index}"),
                        author: "@writer".into(),
                        text: format!("Full text for post {index}\n\nhttps://t.co/example"),
                        max_age_ms: MAX_AGE_MS,
                        cache_until: Some(now_ms() + 3_600_000),
                        presentation: if index == 0 {
                            Presentation {
                                images: vec![Image {
                                    url: "https://pbs.twimg.com/media/fixture.jpg".into(),
                                    alt: None,
                                    width: Some(1200),
                                    height: Some(800),
                                }],
                                ..Default::default()
                            }
                        } else {
                            Presentation::default()
                        },
                    }),
                })
                .collect();
            rt.update(move |state, tx| {
                state.reader.x_previews.request = Some(started);
                state.x_previews_received(started, ids, Ok(rows));
                tx.instant();
            });
            for (id, index) in [("one", 0), ("two", 1), ("one", 0)] {
                rt.update(|state, tx| {
                    state.select(id.into());
                    state.restore_reading(tx);
                    tx.instant();
                });
                rt.frame(0.0);
                let elements = rt.elements();
                let element = |key: &str| {
                    elements
                        .iter()
                        .find(|e| {
                            !e.exiting && (e.key.as_deref() == Some(key) || e.path.ends_with(key))
                        })
                        .unwrap_or_else(|| panic!("missing {key} while reading {id}"))
                };
                assert_eq!(
                    element(&format!("doc-title-{id}")).text.as_deref(),
                    Some(format!("Post {index}").as_str())
                );
                assert_eq!(element("doc-title-two").text.as_deref(), Some("Post 1"));
                let body = element("source-markdown");
                assert!(body.path.contains("x-social-reader"));
                if index == 0 {
                    let cover = element("source-cover-slot").rect;
                    assert!(cover[1] >= body.rect[1] + body.rect[3]);
                } else {
                    assert!(
                        !elements
                            .iter()
                            .any(|e| e.key.as_deref() == Some("source-cover-slot"))
                    );
                }
                assert!(elements.iter().any(|e| {
                    e.text
                        .as_deref()
                        .is_some_and(|text| text.contains(&format!("Full text for post {index}")))
                }));
                assert!(!rt.state.reader.sources.contains_key(id));
            }
            rt.state
                .reader
                .x_previews
                .entries
                .get_mut("one")
                .unwrap()
                .expires = Instant::now();
            assert!(
                rt.state
                    .reader
                    .x_previews
                    .get(rt.state.library.document("one").unwrap())
                    .is_none()
            );
        }
    }

    #[test]
    fn x_bookmark_plain_text_cannot_turn_into_markdown_and_http_urls_stay_links() {
        assert_eq!(
            post_markdown(
                "# Hello *there*\n\nhttps://t.co/test",
                &Presentation::default()
            ),
            "\\# Hello \\*there\\*  \n  \n<https://t.co/test>"
        );
        assert!(
            post_markdown("<https://t.co/unsafe>", &Presentation::default()).starts_with("\\<")
        );
    }
}
