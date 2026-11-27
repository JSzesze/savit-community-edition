use crate::{State, client::Document, document_type::DocumentKind};

#[cfg(target_os = "macos")]
pub(crate) mod macos;

pub(crate) const SLOT: &str = "youtube-player-slot";

pub(crate) fn is_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    ["youtube.com", "youtu.be", "youtube-nocookie.com"].iter().any(|domain| {
        host == *domain || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.'))
    })
}

pub(crate) fn video_id(document: &Document) -> Option<String> {
    let document_type = document.document_type();
    if document_type.kind != DocumentKind::YouTube || document_type.link_only {
        return None;
    }
    video_id_from_url(document.source_url.as_deref()?)
}

pub(crate) fn video_id_from_url(value: &str) -> Option<String> {
    let url = reqwest::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let mut path = url.path_segments()?.filter(|part| !part.is_empty());
    let id = match url.host_str()? {
        "youtu.be" | "www.youtu.be" => path.next()?.to_owned(),
        "youtube.com"
        | "www.youtube.com"
        | "m.youtube.com"
        | "music.youtube.com"
        | "youtube-nocookie.com"
        | "www.youtube-nocookie.com" => match path.next()? {
            "watch" => url
                .query_pairs()
                .find(|(key, _)| key == "v")?
                .1
                .into_owned(),
            "shorts" | "live" | "embed" => path.next()?.to_owned(),
            _ => return None,
        },
        _ => return None,
    };
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(id)
}

#[derive(Default)]
pub(crate) struct Playback {
    pub revision: u64,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Loading,
    Ready,
    Failed,
}

impl Playback {
    pub(crate) fn reset(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.phase = Phase::Loading;
    }

    pub(crate) fn active(&self) -> bool {
        matches!(self.phase, Phase::Loading | Phase::Ready)
    }
}

impl State {
    pub(crate) fn park_youtube(&mut self) {
        self.reader.youtube.reset();
        #[cfg(target_os = "macos")]
        if let Some(host) = &self.reader.youtube_host {
            host.borrow_mut().park();
        }
    }

    pub(crate) fn close_youtube(&mut self) {
        self.reader.youtube.reset();
        #[cfg(target_os = "macos")]
        if let Some(host) = &self.reader.youtube_host {
            host.borrow_mut().clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_youtube_watch_short_and_live_links() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?t=42",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
        ] {
            assert_eq!(
                video_id_from_url(url).as_deref(),
                Some("dQw4w9WgXcQ"),
                "{url}"
            );
        }
        for url in [
            "https://youtube.com.example.com/watch?v=dQw4w9WgXcQ",
            "https://a@youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?v=bad",
            "https://youtube.com/playlist?list=dQw4w9WgXcQ",
        ] {
            assert_eq!(video_id_from_url(url), None, "{url}");
        }
    }
}
