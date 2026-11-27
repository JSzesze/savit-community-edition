//! Native reading continuity through entry, late arrivals and contextual overlays.
use super::*;
use rune::{ElementInfo, Env, Runtime};
const STEP: f64 = 1.0 / 120.0;
const URL: &str = "https://example.test/target";

fn el(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && (e.key.as_deref() == Some(key) || e.path.ends_with(key)))
        .unwrap_or_else(|| panic!("missing {key}"))
}
fn frames(rt: &mut Runtime<State>, n: usize) {
    for _ in 0..n {
        rt.frame(STEP);
    }
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing clickable {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
fn scene(dark: bool, width: f32) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.selected = None;
    state.images = Some(crate::image_store::Store::for_tests());
    let mut raw = state.reader.sources["one"].1.clone();
    for i in 0..90 {
        raw.push_str(&format!("\n\nParagraph {i} keeps its source position through delayed metadata, images, and contextual previews."));
    }
    raw.push_str("\n\nBefore a [native link](https://example.test/target) after, with the original context intact.\n\nThe final source paragraph.");
    state.insert_source("one".into(), "preview".into(), raw);
    state.update_source();
    let mut rt = Runtime::new(state, view, (width, 900.0), Env::new(dark, 1.0));
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::on_key);
    rt.frame(0.0);
    rt
}
fn invariant(rt: &Runtime<State>, article: &ElementInfo, markdown: &ElementInfo, scroll: [f32; 2]) {
    let current = el(rt, "source-article");
    assert_eq!(
        current.path, article.path,
        "an overlay cannot reparent the original source"
    );
    for i in [0, 2] {
        assert!(
            (current.rect[i] - article.rect[i]).abs() <= 0.5,
            "source geometry changed: {:?} -> {:?}",
            article.rect,
            current.rect
        );
    }
    assert_eq!(
        el(rt, "source-markdown").rect,
        markdown.rect,
        "preview changed source geometry"
    );
    let now = rt.state.reader.scroll.get();
    assert!(
        (now[1] - scroll[1]).abs() <= 0.5,
        "preview changed reader offset: {scroll:?} -> {now:?}"
    );
}

#[test]
fn source_first_entry_and_revisit_land_without_page_motion() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width);
            let first = el(&rt, "source-article");
            let markdown = el(&rt, "source-markdown");
            for _ in 0..60 {
                rt.frame(STEP);
                let current = el(&rt, "source-article");
                assert_eq!(
                    current.path, first.path,
                    "first-frame layout must have its final source ancestry"
                );
                assert_eq!(
                    current.rect, first.rect,
                    "source entry must not animate: {:?} -> {:?}",
                    first.rect, current.rect
                );
                assert_eq!(el(&rt, "source-markdown").rect, markdown.rect);
            }
            rt.update(|state, tx| {
                state.ai.summary = Some("## Overview\n\nA saved result.".into());
                state.ai.status = Some("ready".into());
                tx.instant();
            });
            rt.frame(0.0);
            click(&mut rt, "overview-read-summary");
            assert_eq!(rt.state.ai.view, crate::ai::AiView::Summary);
            click(&mut rt, "document-content-switch/segment0");
            let returned = el(&rt, "source-article").rect;
            for _ in 0..60 {
                rt.frame(STEP);
                assert_eq!(
                    el(&rt, "source-article").rect,
                    returned,
                    "returning to source must land still"
                );
            }
        }
    }
}

#[test]
fn related_context_hover_near_reader_end_never_moves_the_source() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width);
            frames(&mut rt, 50);
            rt.update(|_, tx| tx.scroll_to_bottom_instant("source-scroll-one"));
            rt.frame(0.0);
            frames(&mut rt, 30);
            assert!(rt.state.reader.scroll.get()[1] > 1000.0);
            let article = el(&rt, "source-article");
            let markdown = el(&rt, "source-markdown");
            let scroll = rt.state.reader.scroll.get();
            let key = format!("related-link-one-{URL}");
            let (x, y) = rt.find(&key).expect("related link is visible at bottom");
            rt.pointer_move(x, y);
            rt.frame(0.0);
            for _ in 0..72 {
                rt.frame(STEP);
                invariant(&rt, &article, &markdown, scroll);
            }
            assert!(rt.find("related-context-preview").is_some());
            rt.pointer_leave();
            rt.frame(0.0);
            for _ in 0..40 {
                rt.frame(STEP);
                invariant(&rt, &article, &markdown, scroll);
            }
            assert!(rt.find("related-context-preview").is_none());
        }
    }
}

#[test]
fn body_link_hover_with_late_preview_pixels_preserves_nonzero_reader_position() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width);
            frames(&mut rt, 50);
            let paragraph = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.text.as_deref()
                        == Some("Before a native link after, with the original context intact.")
                })
                .unwrap();
            let path = paragraph.path;
            rt.update(move |_, tx| tx.scroll_center_in_instant("source-scroll-one", path));
            rt.frame(0.0);
            frames(&mut rt, 30);
            let article = el(&rt, "source-article");
            let markdown = el(&rt, "source-markdown");
            let scroll = rt.state.reader.scroll.get();
            assert!(scroll[1] > 1000.0);
            let paragraph = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.text.as_deref()
                        == Some("Before a native link after, with the original context intact.")
                })
                .unwrap();
            let r = rt.text_range_anchor(&paragraph.path, 9..20).unwrap().rects[0];
            rt.pointer_move(r[0] + 5.0, r[1] + r[3] * 0.5);
            rt.frame(0.0);
            assert!(rt.state.unfurls.hover.is_some());
            rt.update(|s, _| s.unfurls.hover.as_mut().unwrap().due = std::time::Instant::now());
            rt.frame(0.0);
            rt.state.worker().send(crate::Event::Unfurled(
                URL.into(),
                Some(crate::unfurl::Preview {
                    title: "Destination title".into(),
                    description: Some("The original destination’s description.".into()),
                    image: Some("https://example.test/cover.png".into()),
                    site: "Example".into(),
                    final_url: URL.into(),
                }),
            ));
            rt.frame(0.0);
            assert!(rt.find("body-link-preview").is_none());
            let decoder = rune::ImageCache::new(std::sync::Arc::new(|| {}));
            let image = decoder.rgba(320, 180, vec![180; 320 * 180 * 4]);
            image.wait().unwrap();
            rt.state.images.as_ref().unwrap().insert_ready(
                crate::image_store::Key::Thumbnail(
                    "https://example.test/cover.png".into(),
                    crate::thumbnails::Style::default(),
                ),
                image,
            );
            rt.state.worker().send(crate::Event::ImagesChanged);
            rt.frame(0.0);
            assert!(rt.find("body-link-preview").is_some());
            for _ in 0..60 {
                rt.frame(STEP);
                invariant(&rt, &article, &markdown, scroll);
            }
            rt.pointer_leave();
            rt.frame(0.0);
            for _ in 0..40 {
                rt.frame(STEP);
                invariant(&rt, &article, &markdown, scroll);
            }
        }
    }
}

#[test]
fn late_hero_pixels_do_not_insert_new_space_above_the_source() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            for duplicate_in_source in [false, true] {
                let mut state = State::default();
                crate::scenes::annotations_scene(&mut state);
                state.annotations.open = false;
                state.images = Some(crate::image_store::Store::for_tests());
                state
                    .library
                    .documents
                    .iter_mut()
                    .find(|d| d.id == "one")
                    .unwrap()
                    .thumbnail_url = Some("https://example.test/late-hero.png".into());
                if duplicate_in_source {
                    let original = state.reader.sources["one"].1.clone();
                    let raw =
                        format!("![Cover image](https://example.test/late-hero.png)\n\n{original}");
                    for annotation in &mut state.annotations.items {
                        let start = raw.find(&annotation.anchor.exact).unwrap();
                        annotation.anchor.start = start;
                        annotation.anchor.end = start + annotation.anchor.exact.len();
                        annotation.anchor.order = start;
                    }
                    state.insert_source("one".into(), "preview".into(), raw);
                }
                state.update_source();
                let mut rt = Runtime::new(state, view, (width, 900.0), Env::new(dark, 1.0));
                rt.poll = Some(crate::poll);
                rt.frame(0.0);
                frames(&mut rt, 40);
                let article = el(&rt, "source-article");
                let markdown = el(&rt, "source-markdown");
                let mark = el(&rt, "annotation-mark-one");
                let raw = rt.state.reader.sources.clone();
                let annotation = &rt.state.annotations.items[0];
                let source_range = annotation.anchor.start..annotation.anchor.end;
                let display_range = rt
                    .state
                    .reader
                    .source_mapping
                    .as_ref()
                    .unwrap()
                    .display_range(source_range.clone())
                    .unwrap();
                let scroll = rt.state.reader.scroll.get();
                let decoder = rune::ImageCache::new(std::sync::Arc::new(|| {}));
                let image = decoder.rgba(320, 180, vec![180; 320 * 180 * 4]);
                image.wait().unwrap();
                rt.state.images.as_ref().unwrap().insert_ready(
                    crate::image_store::Key::original("https://example.test/late-hero.png"),
                    image,
                );
                rt.state.worker().send(crate::Event::ImagesChanged);
                rt.frame(0.0);
                for _ in 0..60 {
                    rt.frame(STEP);
                    invariant(&rt, &article, &markdown, scroll);
                    assert_eq!(
                        el(&rt, "annotation-mark-one").rect,
                        mark.rect,
                        "decoded artwork must not move the native text anchor"
                    );
                    assert_eq!(
                        rt.state
                            .reader
                            .source_mapping
                            .as_ref()
                            .unwrap()
                            .display_range(source_range.clone()),
                        Some(display_range.clone()),
                        "readiness must not change source-to-display annotation mapping"
                    );
                }
                assert!(rt.find("source-cover").is_some());
                assert_eq!(
                    rt.state.reader.sources, raw,
                    "display deduplication must preserve the immutable source"
                );
            }
        }
    }
}

#[test]
fn native_document_switch_and_revisit_never_grow_the_whole_source() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut rt = scene(dark, width);
            frames(&mut rt, 40);
            rt.update(|_, tx| tx.scroll_to_bottom_instant("source-scroll-one"));
            rt.frame(0.0);
            frames(&mut rt, 30);
            click(&mut rt, "doc-two");
            let article = el(&rt, "source-article").rect;
            for _ in 0..40 {
                rt.frame(STEP);
                assert_eq!(el(&rt, "source-article").rect, article);
            }
            click(&mut rt, "doc-one");
            let article = el(&rt, "source-article");
            let markdown = el(&rt, "source-markdown");
            let scroll = rt.state.reader.scroll.get();
            for _ in 0..60 {
                rt.frame(STEP);
                invariant(&rt, &article, &markdown, scroll);
            }
        }
    }
}

#[test]
fn native_inventory_source_entry_draws_opaque_on_its_first_frame() {
    fn sample() -> State {
        let mut s = State::default();
        crate::scenes::annotations_scene(&mut s);
        s.annotations.open = false;
        s
    }
    for dark in [false, true] {
        let spec = rune::AppSpec::new(
            "Reader entry acceptance",
            (1600.0, 1000.0),
            sample,
            super::view,
        );
        let mut rt = rune::App::new(spec)
            .playground(crate::playground::build())
            .headless_runtime((1600.0, 1000.0), Env::new(dark, 1.0));
        rt.frame(0.0);
        rt.open_playground("Inventory/All components", None);
        frames(&mut rt, 40);
        let key = format!("inventory-open-{}", rune::playground::slug("Reader/Source"));
        let target = key.clone();
        rt.update(move |_, tx| tx.scroll_into_view(target));
        rt.frame(0.0);
        frames(&mut rt, 40);
        click(&mut rt, &key);
        let source = el(&rt, "source-reader");
        let markdown = el(&rt, "source-markdown");
        assert_eq!(
            source.opacity, 1.0,
            "native Inventory→Reader/Source must not fade the page on entry"
        );
        assert_eq!(
            markdown.opacity, 1.0,
            "source text must draw whole on entry"
        );
        let pose = rt.presented_pose("source-reader").unwrap();
        assert_eq!(pose.rotation(), 0.0);
        for _ in 0..60 {
            rt.frame(STEP);
            let current = el(&rt, "source-reader");
            assert_eq!(current.rect, source.rect);
            assert_eq!(current.opacity, 1.0);
            assert_eq!(el(&rt, "source-markdown").rect, markdown.rect);
        }
    }
}

#[test]
fn a_late_cached_source_arrives_opaque_without_growing_the_page() {
    for dark in [false, true] {
        for width in [780.0, 1600.0] {
            let mut state = State::default();
            crate::scenes::annotations_scene(&mut state);
            state.annotations.open = false;
            let (_, raw) = state.reader.sources.remove("one").unwrap();
            state.reader.source = None;
            state.reader.source_mapping = None;
            state.reader.loading_reading = true;
            let mut rt = Runtime::new(state, view, (width, 900.0), Env::new(dark, 1.0));
            rt.poll = Some(crate::poll);
            rt.frame(0.0);
            frames(&mut rt, 24);
            rt.state
                .worker()
                .send(crate::Event::Update(crate::Update::Source {
                    id: "one".into(),
                    key: "preview".into(),
                    content: raw,
                }));
            rt.frame(0.0);
            let article = el(&rt, "source-article");
            let markdown = el(&rt, "source-markdown");
            assert_eq!(el(&rt, "source-reader").opacity, 1.0);
            assert_eq!(markdown.opacity, 1.0);
            for _ in 0..60 {
                rt.frame(STEP);
                assert_eq!(el(&rt, "source-article").rect, article.rect);
                assert_eq!(el(&rt, "source-markdown").rect, markdown.rect);
                assert_eq!(el(&rt, "source-markdown").opacity, 1.0);
            }
        }
    }
}
