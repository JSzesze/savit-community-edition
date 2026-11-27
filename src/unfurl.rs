//! Delayed, account-scoped link metadata. Public HTML only; never article extraction.
use crate::{Event, State, Tx};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Preview {
    pub title: String,
    pub description: Option<String>,
    pub image: Option<String>,
    pub site: String,
    pub final_url: String,
}
pub(crate) struct Presentation<'a> {
    pub metadata: Option<&'a Preview>,
    pub image: Option<rune::Image>,
}

pub(crate) struct Hover {
    pub url: String,
    pub document: String,
    pub anchor: rune::TextRangeAnchor,
    pub hit_rect: [f32; 4],
    pub due: Instant,
    pub shown: bool,
}
pub(crate) struct Entry {
    pub value: Option<Preview>,
    pub at: Instant,
}
#[derive(Default)]
pub(crate) struct Unfurls {
    pub hover: Option<Hover>,
    pub entries: HashMap<String, Entry>,
    pub running: HashSet<String>,
}

pub(crate) fn public_url(value: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(&crate::related_links::canonical(value)?).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']);
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || !host.contains('.') && !host.contains(':')
    {
        return None;
    }
    if host.parse::<IpAddr>().is_ok_and(|ip| !public_ip(ip)) {
        return None;
    }
    Some(url)
}
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && ip.octets()[0] != 0
        }
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_unique_local()
                && !ip.is_unicast_link_local()
                && !ip.is_multicast(),
            |ip| public_ip(IpAddr::V4(ip)),
        ),
    }
}
fn clean(value: &str, limit: usize) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}
pub(crate) fn parse(html: &str, base: &reqwest::Url) -> Preview {
    use scraper::{Html, Selector};
    let doc = Html::parse_document(html);
    let mut meta = HashMap::new();
    for el in doc.select(&Selector::parse("meta").unwrap()) {
        if let (Some(key), Some(value)) = (
            el.value()
                .attr("property")
                .or_else(|| el.value().attr("name")),
            el.value().attr("content"),
        ) {
            meta.entry(key.to_ascii_lowercase())
                .or_insert_with(|| value.to_owned());
        }
    }
    let get = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| meta.get(*key).filter(|v| !v.trim().is_empty()).cloned())
    };
    let title = get(&["og:title", "twitter:title"])
        .or_else(|| {
            doc.select(&Selector::parse("title").unwrap())
                .next()
                .map(|e| e.text().collect::<String>())
        })
        .unwrap_or_else(|| base.host_str().unwrap_or("Link").into());
    let description = get(&["og:description", "twitter:description", "description"])
        .map(|v| clean(&v, 320))
        .filter(|v| !v.is_empty());
    let image = ["og:image:secure_url", "og:image", "twitter:image", "twitter:image:src"]
        .iter()
        .filter_map(|key| meta.get(*key).map(|value| value.trim()).filter(|value| !value.is_empty()))
        .find_map(|value| {
            let url = base.join(value).ok()?;
            (url.scheme() == "https").then(|| public_url(url.as_str())).flatten()
        })
        .map(|u| u.to_string());
    Preview {
        title: clean(&title, 180),
        description,
        image,
        site: clean(
            &get(&["og:site_name"]).unwrap_or_else(|| {
                base.host_str()
                    .unwrap_or("")
                    .trim_start_matches("www.")
                    .into()
            }),
            80,
        ),
        final_url: base.to_string(),
    }
}

pub(crate) fn public_response(
    value: &str,
    accept: &str,
    timeout: Duration,
) -> Option<(reqwest::blocking::Response, reqwest::Url)> {
    let deadline = Instant::now() + timeout;
    let mut url = public_url(value)?;
    let require_https = url.scheme() == "https";
    for _ in 0..=5 {
        let host = url.host_str()?.trim_matches(['[', ']']);
        let addresses: Vec<_> = (host, url.port_or_known_default()?)
            .to_socket_addrs()
            .ok()?
            .collect();
        // Pin approved DNS results for this request, including every redirect hop.
        if addresses.is_empty() || addresses.iter().any(|a| !public_ip(a.ip())) {
            return None;
        }
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &addresses)
            .connect_timeout(Duration::from_secs(3))
            .user_agent("SavitDesktop/0.1 LinkPreview")
            .build()
            .ok()?;
        let response = client
            .get(url.clone())
            .timeout(deadline.checked_duration_since(Instant::now())?)
            .header("Accept", accept)
            .send()
            .ok()?;
        if response.status().is_redirection() {
            url = public_url(
                url.join(response.headers().get("location")?.to_str().ok()?)
                    .ok()?
                    .as_str(),
            )?;
            if require_https && url.scheme() != "https" {
                return None;
            }
            continue;
        }
        return response.status().is_success().then_some((response, url));
    }
    None
}

pub(crate) fn fetch(value: &str) -> Option<Preview> {
    let (mut response, url) = public_response(value, "text/html,application/xhtml+xml", Duration::from_secs(7))?;
    let kind = response.headers().get("content-type")?.to_str().ok()?.to_ascii_lowercase();
    if !kind.starts_with("text/html") && !kind.starts_with("application/xhtml+xml") {
        return None;
    }
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    while bytes.len() < 512 * 1024 {
        let remaining = (512 * 1024 - bytes.len()).min(chunk.len());
        let n = response.read(&mut chunk[..remaining]).ok()?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.windows(7).any(|w| w.eq_ignore_ascii_case(b"</head>")) {
            break;
        }
    }
    Some(parse(&String::from_utf8_lossy(&bytes), &url))
}

impl State {
    /// One readiness boundary for the whole card. Pending metadata or artwork
    /// never produces a partially constructed preview in the view.
    pub(crate) fn ready_unfurl(&self, url: &str) -> Option<Presentation<'_>> {
        let metadata = self.unfurls.entries.get(url)?.value.as_ref();
        let image = match metadata.and_then(|p| p.image.as_ref()) {
            Some(url) => {
                let snapshot =
                    self.images
                        .as_ref()?
                        .get_snapshot(&crate::image_store::Key::Thumbnail(
                            url.clone(),
                            crate::thumbnails::Style::default(),
                        ));
                if snapshot.phase == crate::image_store::Phase::Failed {
                    None
                } else {
                    Some(snapshot.image?)
                }
            }
            None => None,
        };
        Some(Presentation { metadata, image })
    }

    pub(crate) fn body_link_hover(
        &mut self,
        document: &str,
        link: Option<rune::LinkHover>,
        tx: &mut Tx,
    ) {
        if self.reader.selected.as_deref() != Some(document) {
            return;
        }
        let next = link.and_then(|link| {
            if link.url.starts_with('#') {
                return None;
            }
            let base = self
                .library
                .documents
                .iter()
                .find(|d| d.id == document)
                .and_then(|d| d.source_url.as_deref())
                .and_then(|u| reqwest::Url::parse(u).ok());
            let resolved = reqwest::Url::parse(&link.url)
                .ok()
                .or_else(|| base?.join(&link.url).ok())?;
            Some((
                public_url(resolved.as_str())?.to_string(),
                link.anchor,
                link.hit_rect,
            ))
        });
        if let Some((url, anchor, hit_rect)) = next {
            if let Some(current) = &mut self.unfurls.hover
                && current.url == url
                && current.document == document
                && current.anchor.path == anchor.path
                && current.anchor.range == anchor.range
            {
                if current.anchor != anchor {
                    self.dismiss_unfurl();
                } else {
                    current.hit_rect = hit_rect;
                }
                return;
            }
            let delay = if self.ready_unfurl(&url).is_some() {
                Duration::from_millis(90)
            } else {
                Duration::from_millis(450)
            };
            self.unfurls.hover = Some(Hover {
                url,
                document: document.into(),
                anchor,
                hit_rect,
                due: Instant::now() + delay,
                shown: false,
            });
        } else {
            self.dismiss_unfurl();
        }
        if let Some(hover) = &self.unfurls.hover {
            tx.wake_after(hover.due.saturating_duration_since(Instant::now()));
        }
        tx.instant();
    }
    pub(crate) fn dismiss_unfurl(&mut self) {
        self.unfurls.hover = None;
        if let Some(images) = &self.images {
            images.clear_requests(crate::image_store::Consumer::Preview);
        }
    }
    pub(crate) fn poll_unfurl(&mut self) -> bool {
        let Some(hover) = &mut self.unfurls.hover else {
            return false;
        };
        if hover.due > Instant::now() {
            return false;
        }
        let changed = !hover.shown;
        hover.shown = true;
        let url = hover.url.clone();
        let fresh = self.unfurls.entries.get(&url).is_some_and(|e| {
            e.at.elapsed()
                < if e.value.is_some() {
                    Duration::from_secs(86400)
                } else {
                    Duration::from_secs(60)
                }
        });
        if !fresh
            && self.unfurls.running.len() < 2
            && !self.unfurls.running.contains(&url)
            && !self.demo
        {
            self.unfurls.running.insert(url.clone());
            let worker = self.worker();
            let cache = self.library_cache();
            std::thread::spawn(move || {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;
                let saved = cache.as_ref().and_then(|c| {
                    c.access(&|| worker.active(), |s| s.link_preview(&url))
                        .ok()
                        .flatten()
                        .flatten()
                });
                let cached = saved
                    .as_ref()
                    .filter(|(at, _)| now - *at < 86400)
                    .and_then(|(_, json)| serde_json::from_str::<Preview>(json).ok());
                let fetched = if cached.is_none() && worker.active() {
                    fetch(&url)
                } else {
                    None
                };
                if let Some(value) = &fetched
                    && let Some(cache) = &cache
                    && let Ok(json) = serde_json::to_string(value)
                {
                    let _ = cache.access(&|| worker.active(), |s| {
                        s.save_link_preview(&url, &json, now)
                    });
                }
                let value = cached
                    .or(fetched)
                    .or_else(|| saved.and_then(|(_, json)| serde_json::from_str(&json).ok()));
                worker.send(Event::Unfurled(url, value));
            });
        }
        if changed {
            self.request_unfurl_images();
        }
        changed
    }
    pub(crate) fn received_unfurl(&mut self, url: String, value: Option<Preview>) {
        self.unfurls.running.remove(&url);
        self.unfurls.entries.insert(
            url.clone(),
            Entry {
                value,
                at: Instant::now(),
            },
        );
        while self.unfurls.entries.len() > 128 {
            let oldest = self
                .unfurls
                .entries
                .iter()
                .filter(|(key, _)| self.unfurls.hover.as_ref().is_none_or(|h| &h.url != *key))
                .min_by_key(|(_, v)| v.at)
                .map(|(k, _)| k.clone());
            if let Some(key) = oldest {
                self.unfurls.entries.remove(&key);
            } else {
                break;
            }
        }
        if self
            .unfurls
            .hover
            .as_ref()
            .is_some_and(|h| h.url == url && h.shown)
        {
            self.request_unfurl_images();
        }
    }
    fn request_unfurl_images(&mut self) {
        let Some(url) = self
            .unfurls
            .hover
            .as_ref()
            .filter(|h| h.shown)
            .map(|h| h.url.clone())
        else {
            return;
        };
        self.ensure_image_store();
        if let Some(images) = &self.images {
            let mut keys = Vec::new();
            if let Some(value) = self
                .unfurls
                .entries
                .get(&url)
                .and_then(|e| e.value.as_ref())
                && let Some(image) = &value.image
            {
                keys.push(crate::image_store::Key::Thumbnail(
                    image.clone(),
                    crate::thumbnails::Style::default(),
                ));
            }
            if let Some(icon) = crate::site_icons::favicon_url(&url) {
                keys.extend([
                    crate::image_store::Key::Icon(icon.clone(), false),
                    crate::image_store::Key::Icon(icon, true),
                ]);
            }
            images.set_requests(crate::image_store::Consumer::Preview, keys);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_uses_real_html_entities_and_resolves_relative_images() {
        let p = parse(
            "<meta content='A &amp; B' property='og:title'><meta name='description' content='A useful description'><meta property='og:image' content='/art.png'><title>Fallback</title>",
            &reqwest::Url::parse("https://example.com/story").unwrap(),
        );
        assert_eq!(p.title, "A & B");
        assert_eq!(p.image.as_deref(), Some("https://example.com/art.png"));
        assert_eq!(p.description.as_deref(), Some("A useful description"));
    }
    #[test]
    fn automatic_previews_reject_credentials_local_targets_and_non_web_urls() {
        for url in [
            "http://127.0.0.1/",
            "http://10.0.0.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://localhost/",
            "https://a.local/",
            "https://user:secret@a.com/",
            "file:///tmp/test",
        ] {
            assert!(public_url(url).is_none(), "{url}");
        }
        assert!(public_url("https://example.com/story#part").is_some());
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    fn hover(s: &mut State, url: &str) {
        s.body_link_hover(
            "one",
            Some(rune::LinkHover {
                url: url.into(),
                hit_rect: [420.0, 240.0, 80.0, 20.0],
                anchor: rune::TextRangeAnchor {
                    path: "reader/p0".into(),
                    range: 0..4,
                    rects: vec![[420.0, 240.0, 80.0, 20.0]],
                },
            }),
            &mut Tx::default(),
        );
    }
    #[test]
    fn local_reader_links_load_cached_previews_without_an_account() {
        let root = tempfile::tempdir().unwrap();
        let cache = crate::Cache::local_at(root.path().into());
        let url = "https://example.test/cached";
        let preview = Preview {
            title: "Saved preview".into(), description: None, image: None,
            site: "Example".into(), final_url: url.into(),
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        cache.access(&|| true, |store| store.save_link_preview(url, &serde_json::to_string(&preview).unwrap(), now)).unwrap();
        let mut state = State::default();
        state.local_library = Some(cache);
        state.reader.selected = Some("one".into());
        hover(&mut state, url);
        state.unfurls.hover.as_mut().unwrap().due = Instant::now();
        assert!(state.poll_unfurl());
        let start = Instant::now();
        while state.ready_unfurl(url).is_none() && start.elapsed() < Duration::from_secs(5) {
            crate::poll(&mut state, 0.0, &mut Tx::default());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.ready_unfurl(url).unwrap().metadata.unwrap().title, "Saved preview");
        assert!(state.connection.session.is_none());
    }

    #[test]
    fn previews_wait_reuse_metadata_and_ignore_stale_responses_after_navigation_or_logout() {
        let mut s = State::default();
        crate::library_scene(&mut s);
        hover(&mut s, "https://example.test/a");
        assert!(!s.poll_unfurl());
        assert!(!s.unfurls.hover.as_ref().unwrap().shown);
        s.unfurls.hover.as_mut().unwrap().due = Instant::now() - Duration::from_millis(1);
        assert!(s.poll_unfurl());
        assert!(s.unfurls.hover.as_ref().unwrap().shown);
        hover(&mut s, "https://example.test/b");
        s.received_unfurl(
            "https://example.test/a".into(),
            Some(Preview {
                title: "A".into(),
                description: None,
                image: None,
                site: "Example".into(),
                final_url: "https://example.test/a".into(),
            }),
        );
        assert_eq!(
            s.unfurls.hover.as_ref().unwrap().url,
            "https://example.test/b"
        );
        assert_eq!(
            s.unfurls.entries["https://example.test/a"]
                .value
                .as_ref()
                .unwrap()
                .title,
            "A"
        );
        let old = s.worker();
        s.advance_account_epoch();
        old.send(Event::Unfurled("https://example.test/stale".into(), None));
        crate::poll(&mut s, 0.0, &mut Tx::default());
        assert!(s.unfurls.hover.is_none() && s.unfurls.entries.is_empty());
    }
    #[test]
    fn preview_cache_survives_reopening_but_is_scoped_to_the_account() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store =
                crate::store::Store::open_at(dir.path(), "https://dev.test", "one").unwrap();
            store
                .save_link_preview("https://site.test/", "{}", 42)
                .unwrap();
        }
        let store = crate::store::Store::open_at(dir.path(), "https://dev.test", "one").unwrap();
        assert_eq!(
            store.link_preview("https://site.test/").unwrap(),
            Some((42, "{}".into()))
        );
        let other = crate::store::Store::open_at(dir.path(), "https://dev.test", "two").unwrap();
        assert!(other.link_preview("https://site.test/").unwrap().is_none());
    }
    #[test]
    fn failed_previews_are_negatively_cached_without_losing_normal_links() {
        let mut s = State::default();
        crate::library_scene(&mut s);
        hover(&mut s, "https://missing.test/");
        s.received_unfurl("https://missing.test/".into(), None);
        s.unfurls.hover.as_mut().unwrap().due = Instant::now();
        assert!(s.poll_unfurl());
        assert!(s.unfurls.running.is_empty());
        assert!(s.unfurls.entries["https://missing.test/"].value.is_none());
        s.dismiss_unfurl();
        assert!(s.unfurls.hover.is_none());
    }
    #[test]
    fn artwork_readiness_is_atomic_and_failed_images_finish_as_text_only() {
        let mut s = State::default();
        crate::library_scene(&mut s);
        s.images = Some(crate::image_store::Store::for_tests());
        let url = "https://example.test/";
        let image = "https://example.test/image.png";
        assert!(s.ready_unfurl(url).is_none());
        s.received_unfurl(
            url.into(),
            Some(Preview {
                title: "Page".into(),
                description: None,
                image: Some(image.into()),
                site: "Example".into(),
                final_url: url.into(),
            }),
        );
        assert!(
            s.ready_unfurl(url).is_none(),
            "known metadata is insufficient while artwork is pending"
        );
        s.images
            .as_ref()
            .unwrap()
            .insert_failed(crate::image_store::Key::Thumbnail(
                image.into(),
                crate::thumbnails::Style::default(),
            ));
        let prepared = s.ready_unfurl(url).unwrap();
        assert_eq!(prepared.metadata.unwrap().title, "Page");
        assert!(
            prepared.image.is_none(),
            "an image failure never leaves a permanent placeholder"
        );
        hover(&mut s, url);
        assert!(
            s.unfurls
                .hover
                .as_ref()
                .unwrap()
                .due
                .duration_since(Instant::now())
                < Duration::from_millis(110),
            "prepared repeat hovers use the shorter delay"
        );
    }
    #[test]
    #[ignore = "actual public-network smoke test"]
    fn public_metadata_smoke() {
        let preview =
            fetch("https://github.com/FrigadeHQ/yogurt").expect("public repository metadata");
        assert!(preview.title.to_lowercase().contains("yogurt"));
        assert!(preview.image.is_some());
    }
}
