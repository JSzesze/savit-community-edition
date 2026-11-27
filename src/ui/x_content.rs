use crate::{
    State,
    client::{Document, XKind},
    theme::ResolvedTheme,
};
use pulldown_cmark::{Event, Parser, TagEnd};
use rune::{Color, El, TextStyle, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant};

#[derive(Clone, Copy)]
pub(super) enum CardSize {
    Tile,
    Reader,
}

pub(super) fn post_card(
    state: &State,
    document: &Document,
    theme: &ResolvedTheme,
    size: CardSize,
    body: El,
    media: impl IntoIterator<Item = El>,
    footer: El,
) -> El {
    let surface = theme.colors.reader_bg;
    let secondary = theme.colors.muted;
    let border = theme.colors.border;
    let (padding, gap, radius) = match size {
        CardSize::Tile => (14.0, 11.0, 14.0),
        CardSize::Reader => (22.0, 16.0, 18.0),
    };
    col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .gap(gap)
        .padding(padding)
        .radius(radius)
        .fill(surface)
        .border(1.0, border)
        .child(identity(state, document, theme, size, secondary))
        .child(body)
        .children(media)
        .child(
            row()
                .key("x-post-footer")
                .w_full()
                .min_w(0.0)
                .pt(8.0)
                .gap(8.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], border)
                .child(
                    text(post_label(document))
                        .font(theme.type_.caption_medium)
                        .color(secondary)
                        .truncate(),
                )
                .child(footer.grow(1.0).min_w(0.0)),
        )
}

fn post_label(document: &Document) -> String {
    let document_type = document.document_type();
    let mut label = match document_type.kind.x_kind() {
        Some(XKind::Thread) => document
            .x_content
            .as_ref()
            .and_then(|content| content.post_count)
            .map_or_else(|| document_type.label().into(), |count| format!("{count} posts")),
        _ => document_type.label().into(),
    };
    if document
        .x_content
        .as_ref()
        .is_some_and(|content| content.partial)
    {
        label.push_str(" · Partial");
    }
    label
}

fn identity(
    state: &State,
    document: &Document,
    theme: &ResolvedTheme,
    size: CardSize,
    secondary: Color,
) -> El {
    let handle = state
        .x_card_handle(document)
        .map(|handle| format!("@{handle}"));
    let author = document
        .x_content
        .as_ref()
        .and_then(|content| content.author.as_deref())
        .or_else(|| {
            state
                .reader
                .x_previews
                .get(document)
                .map(|preview| preview.post.author.as_str())
        })
        .filter(|name| !name.trim().is_empty());
    let name = author.or(handle.as_deref()).unwrap_or("X post");
    let byline = handle.as_deref().filter(|handle| *handle != name);
    let initial: String = name
        .trim_start_matches('@')
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .flat_map(char::to_uppercase)
        .collect();
    let (diameter, name_size) = match size {
        CardSize::Tile => (35.0, 13.5),
        CardSize::Reader => (44.0, 16.0),
    };
    let portrait = state
        .x_card_avatar(document)
        .and_then(|key| state.image_snapshot(&key).image);
    let avatar = el()
        .size(diameter, diameter)
        .center()
        .radius(diameter / 2.0)
        .fill(theme.colors.code_bg)
        .clip_rounded(diameter / 2.0)
        .a11y_hidden();
    let avatar = if let Some(portrait) = portrait {
        avatar
            .key("x-post-avatar")
            .pixels_fit(portrait.pixels(), rune::SurfaceFit::Fill)
    } else {
        avatar.child(
            text(initial)
                .font(TextStyle::new(diameter * 0.39, 650.0))
                .color(theme.colors.heading),
        )
    };
    row()
        .key("x-post-identity")
        .w_full()
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .child(avatar)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(name)
                        .font(TextStyle::new(name_size, 670.0))
                        .color(theme.colors.heading)
                        .truncate(),
                )
                .children(byline.map(|handle| {
                    text(handle)
                        .font(theme.type_.caption)
                        .color(secondary)
                        .truncate()
                })),
        )
        .child(
            icon(&super::icons::X_MARK, 17.0)
                .color(theme.colors.heading)
                .a11y_hidden(),
        )
}

pub(super) fn gallery_body(
    state: &State,
    document: &Document,
    width: f32,
    theme: &ResolvedTheme,
) -> El {
    if document.is_saved_link() {
        let url = document.source_url.as_deref().unwrap_or_default();
        let label = url
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        return el()
            .key("x-saved-link-preview")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                text(label)
                    .font(theme.type_.body)
                    .color(theme.colors.heading)
                    .wrap()
                    .max_lines(4),
            );
    }
    if state
        .capture
        .imports
        .get(&document.id)
        .is_some_and(crate::capture::Import::loading)
    {
        return super::gallery_preview::build(state, document, width, theme);
    }
    let Some(preview) = super::gallery_preview::preview_source(state, document) else {
        return super::gallery_preview::build(state, document, width, theme);
    };
    let version = rune::memo::digest(&(
        "x-gallery-excerpt",
        preview,
        &document.title,
        theme.colors.heading,
    ));
    rune::memo::cached(version, || {
        let markdown = super::gallery_preview::excerpt(preview, &document.title);
        let mut source = markdown.as_str();
        if let Some((line, body)) = source.split_once('\n')
            && let Some(handle) = document.title.strip_prefix("Tweet from @")
            && line
                .strip_prefix("**")
                .and_then(|line| line.rsplit_once("** (@"))
                .and_then(|(_, tail)| tail.strip_suffix("):"))
                .is_some_and(|found| found.eq_ignore_ascii_case(handle))
        {
            source = body.trim_start();
        }
        let mut plain = String::new();
        for event in Parser::new(source) {
            match event {
                Event::Text(part) | Event::Code(part) => plain.push_str(&part),
                Event::SoftBreak | Event::HardBreak => plain.push(' '),
                Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                    plain.push('\n')
                }
                _ => {}
            }
        }
        let excerpt = plain.trim();
        let size = if excerpt.len() < 120 { 19.0 } else { 15.0 };
        el().key("x-gallery-body")
            .w_full()
            .min_h(0.0)
            .grow(1.0)
            .clip_fade(0.0, 0.0, 0.0, 12.0)
            .inert()
            .child(
                text(excerpt)
                    .w_full()
                    .wrap()
                    .font(TextStyle {
                        line_height: size * 1.32,
                        ..TextStyle::new(size, 465.0)
                    })
                    .color(theme.colors.heading),
            )
    })
}

pub(super) fn first_thread_post<'a>(state: &'a State, document: &Document) -> Option<&'a str> {
    let content = document.x_content.as_ref()?;
    if content.kind != XKind::Thread {
        return None;
    }
    let (key, source) = state.reader.sources.get(&document.id)?;
    if key != &document.source_key {
        return None;
    }
    source.get(..content.first_post_end?)
}

pub(super) fn open_original(
    state: &State,
    document: &Document,
    theme: &ResolvedTheme,
) -> Option<El> {
    state.can_open_original(&document.id).then(|| {
        Button::new("Open on X")
            .variant(ButtonVariant::Ghost)
            .on_press_tx(crate::commands::Command::Original.metadata().3)
            .build(&theme.kit)
            .key("x-open-original")
    })
}

pub(super) fn linked_article(state: &State, theme: &ResolvedTheme) -> Option<El> {
    let link = state.reader.related.iter().find(|link| {
        let Ok(url) = reqwest::Url::parse(&link.url) else {
            return false;
        };
        if !matches!(
            url.host_str(),
            Some("x.com" | "www.x.com" | "twitter.com" | "www.twitter.com")
        ) {
            return false;
        }
        let Some(mut path) = url.path_segments() else {
            return false;
        };
        path.next().is_some()
            && path.next() == Some("article")
            && path
                .next()
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
    })?;
    let url = link.url.clone();
    Some(super::surfaces::inset(
        row()
            .key("x-linked-article")
            .w_full()
            .gap(theme.space.sm)
            .center_y()
            .padding(theme.space.sm)
            .child(
                icon(&super::icons::ARTICLE, 16.0)
                    .color(theme.colors.muted)
                    .a11y_hidden(),
            )
            .child(
                text("Linked X Article")
                    .font(theme.type_.caption)
                    .color(theme.colors.muted)
                    .grow(1.0),
            )
            .child(
                Button::new("Open article")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |_: &mut State| crate::client::open_link(&url))
                    .build(&theme.kit),
            ),
        theme,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::XContent;
    use rune::{Env, Runtime, Tx};

    #[test]
    fn gallery_and_reader_share_the_social_card_for_tweets_and_threads() {
        let first_post = "First post 🦋";
        let thread = format!("{first_post}\n\n---\n\nSecond post");
        for (kind, body, has_metadata) in [
            (XKind::Tweet, first_post, true),
            (XKind::Thread, thread.as_str(), true),
            (XKind::Tweet, first_post, false),
        ] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            let document = state
                .library
                .documents
                .iter_mut()
                .find(|doc| doc.id == "one")
                .unwrap();
            document.source_url = Some("https://x.com/rvaniaaaa/status/123".into());
            document.x_content = has_metadata.then(|| XContent {
                kind,
                author: Some("R.".into()),
                handle: Some("rvaniaaaa".into()),
                post_count: (kind == XKind::Thread).then_some(2),
                first_post_end: (kind == XKind::Thread).then_some(first_post.len()),
                partial: false,
            });
            state.insert_source("one".into(), "preview".into(), body.into());
            state.update_source();
            state.set_library_view(crate::layout::LibraryView::Gallery, &mut Tx::default());
            let mut rt = Runtime::new(
                state,
                crate::ui::view,
                (1120.0, 760.0),
                Env::new(false, 1.0),
            );
            rt.frame(0.0);
            let gallery = rt.elements();
            assert!(
                gallery
                    .iter()
                    .any(|e| e.key.as_deref() == Some("x-post-identity"))
            );
            assert!(
                gallery
                    .iter()
                    .any(|e| e.text.as_deref() == Some(first_post))
            );
            assert!(
                !gallery
                    .iter()
                    .any(|e| e.text.as_deref() == Some("Second post"))
            );

            rt.update(|state, tx| {
                state.set_library_view(crate::layout::LibraryView::List, tx);
                state.select("one".into());
            });
            rt.frame(0.0);
            let reader = rt.elements();
            let card = reader
                .iter()
                .find(|e| e.key.as_deref() == Some("x-social-reader"))
                .unwrap();
            let markdown = reader
                .iter()
                .find(|e| e.key.as_deref() == Some("source-markdown"))
                .unwrap();
            let inside_card = markdown
                .path
                .split('/')
                .any(|part| part == "x-social-reader");
            assert_eq!(inside_card, kind == XKind::Tweet);
            if kind == XKind::Thread {
                assert!(markdown.rect[1] >= card.rect[1] + card.rect[3]);
                assert!(rt.find("x-thread-opening").is_some());
            }
            assert!(reader.iter().all(|e| {
                !e.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("Article ·"))
            }));
            assert_eq!(
                reader
                    .iter()
                    .any(|e| e.text.as_deref() == Some("Second post")),
                kind == XKind::Thread
            );
        }
    }

    #[test]
    fn a_url_only_x_post_opens_as_a_tweet_link() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let document = state
            .library
            .documents
            .iter_mut()
            .find(|doc| doc.id == "one")
            .unwrap();
        document.source_url = Some("https://x.com/rvaniaaaa/status/123".into());
        document.source_key = "document:saved-link:one".into();
        state.update_source();
        let mut rt = Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("x-social-reader").is_some());
        assert!(rt.find("source-open-original").is_some());
        assert!(rt.find("source-markdown").is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Tweet link"))
        );
    }

    #[test]
    fn an_article_behind_a_status_url_uses_the_article_reader() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let document = state
            .library
            .documents
            .iter_mut()
            .find(|doc| doc.id == "one")
            .unwrap();
        document.source_url = Some("https://x.com/rvaniaaaa/status/123".into());
        document.x_content = Some(XContent {
            kind: XKind::Article,
            author: Some("R.".into()),
            handle: Some("rvaniaaaa".into()),
            post_count: None,
            first_post_end: None,
            partial: false,
        });
        let mut rt = Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("source-markdown").is_some());
        assert!(rt.find("x-social-reader").is_none());
        assert!(rt.elements().iter().any(|e| {
            e.text
                .as_ref()
                .is_some_and(|text| text.contains("X Article"))
        }));
    }
}
