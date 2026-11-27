//! Site identity uses the account image store, with demand scoped to visible rows.
use crate::{
    State,
    client::Document,
    image_store::{Consumer, Key, Phase},
    state::Page,
};
use std::collections::HashSet;

pub(crate) fn favicon_url(source: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(source).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    // Public site icons are fetched directly, without a third-party favicon service.
    url.set_scheme("https").ok()?;
    url.set_path("/favicon.ico");
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

impl State {
    pub(crate) fn site_icon_key(&self, document: &Document, dark: bool) -> Option<Key> {
        if document.is_saved_link() {
            return None;
        }
        let url = favicon_url(document.source_url.as_deref()?)?;
        let key = Key::Icon(url, dark);
        if self
            .images
            .as_ref()
            .is_some_and(|store| store.get_snapshot(&key).phase == Phase::Failed)
            && let Some(cover) = document
                .thumbnail_url
                .as_ref()
                .filter(|url| url.starts_with("https://"))
        {
            return Some(Key::Icon(cover.clone(), dark));
        }
        Some(key)
    }
    pub(crate) fn request_list_icons(&mut self) {
        if self.page != Page::Library || self.is_gallery() {
            self.library.visible_icons.clear();
            if let Some(store) = &self.images {
                store.clear_requests(Consumer::Icons);
            }
            return;
        }
        if self.demo {
            return;
        }
        self.ensure_image_store();
        let Some(store) = &self.images else {
            return;
        };
        let list_visible = self.shell.sources.is_open();
        let mut keys: HashSet<_> = self
            .library
            .visible_documents()
            .filter(|d| {
                list_visible && self.library.visible_icons.contains(&d.id) && self.matches_search(d)
            })
            .flat_map(|d| {
                [self.site_icon_key(d, false), self.site_icon_key(d, true)]
                    .into_iter()
                    .flatten()
            })
            .collect();
        for index in &self.reader.related_visible {
            if let Some(link) = self.reader.related.get(*index)
                && let Some(url) = favicon_url(&link.url)
            {
                keys.insert(Key::Icon(url.clone(), false));
                keys.insert(Key::Icon(url, true));
            }
        }
        store.set_requests(Consumer::Icons, keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn site_identity_uses_only_the_origin_not_article_path_or_query() {
        assert_eq!(
            favicon_url("https://www.theverge.com/article?token=private#part").as_deref(),
            Some("https://www.theverge.com/favicon.ico")
        );
        assert_eq!(
            favicon_url("http://example.com/a").as_deref(),
            Some("https://example.com/favicon.ico")
        );
        for value in [
            "file:///tmp/icon",
            "https://user:secret@example.com/a",
            "invalid",
        ] {
            assert!(favicon_url(value).is_none());
        }
    }
    #[test]
    fn visible_sites_are_deduplicated_and_unmounted_lists_release_interest() {
        let mut s = State::default();
        crate::library_scene(&mut s);
        s.demo = false;
        s.images = Some(crate::image_store::Store::for_tests());
        s.library.visible_icons.extend(["one".into(), "two".into()]);
        s.request_list_icons();
        let requested = s.images.as_ref().unwrap().requested_keys(Consumer::Icons);
        assert_eq!(
            requested.len(),
            2,
            "one light and one dark rendition per visible site"
        );
        s.page = Page::Settings;
        s.request_list_icons();
        assert!(
            s.images
                .as_ref()
                .unwrap()
                .requested_keys(Consumer::Icons)
                .is_empty()
        );
    }
}
