//! Image navigation regressions exercise an actual intervening reader frame.
//! No network, credential or account-cache access is needed.
use super::*;
use image_store::{Consumer, Key, Phase, Store};
use rune::{Env, Image, ImageCache, Runtime};
use std::sync::{Condvar, Mutex, atomic::AtomicUsize};

const LOGO: &str = "https://example.com/yogurt-header.svg";
const SHOT: &str = "https://example.com/yogurt-screenshot.webp";

fn picture(rt: &Runtime<State>, label: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.role == "image" && element.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing image {label}"))
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

type Pictures = Vec<(Key, Image)>;

fn fixture() -> (Runtime<State>, Pictures) {
    let mut state = State::default();
    library_scene(&mut state);
    state.library.documents[0].thumbnail_url = None;
    state.insert_source("one".into(), state.library.documents[0].source_key.clone(),
        format!("![Yogurt logo]({LOGO})\n\nPrivate AI meeting notes.\n\n![Yogurt screenshot]({SHOT})\n\nBody after screenshot."));
    state.update_source();
    // Real Yogurt image dimensions; different image handles ensure the result
    // cannot pass by accidentally resolving both URLs to the hero's pixels.
    let decoder = ImageCache::new(Arc::new(|| {}));
    let logo = decoder.rgba(424, 172, vec![128; 424 * 172 * 4]);
    let screenshot = decoder.rgba(2192, 1359, vec![240; 2192 * 1359 * 4]);
    logo.wait().unwrap();
    screenshot.wait().unwrap();
    state.images = Some(Store::for_tests());
    state.request_reader_images();
    let loaded = vec![
        (Key::original(LOGO), logo),
        (Key::original(SHOT), screenshot),
    ];
    let mut rt = Runtime::new(state, ui::view, (1120.0, 760.0), Env::new(false, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    (rt, loaded)
}

fn deliver(rt: &mut Runtime<State>, loaded: Pictures) {
    for (key, image) in loaded {
        rt.state.images.as_ref().unwrap().insert_ready(key, image);
    }
    rt.state.worker().send(Event::ImagesChanged);
    rt.frame(1.0 / 60.0);
}

#[test]
fn book_cover_replaces_scanned_title_leaves_when_the_pixels_are_ready() {
    let (mut rt, _) = fixture();
    let id = rt.state.reader.selected.clone().unwrap();
    let key = rt.state.library.document(&id).unwrap().source_key.clone();
    let scanned = "Scanned text 🐳\n\n";
    let body = "© 2026 An Author\n\nA preface remains readable.";
    let raw = format!("{scanned}{body}");
    rt.update(|state, tx| {
        state.insert_source(id.clone(), key.clone(), raw.clone());
        state.book_outline_received(id.clone(), key.clone(), crate::book_outline::Presentation {
            sections: Vec::new(),
            cover_start: Some(scanned.encode_utf16().count()),
            pdf: None,
        }, tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.reader.source.as_deref(), Some(raw.as_str()));
    let decoder = ImageCache::new(Arc::new(|| {}));
    let image = decoder.rgba(60, 90, vec![160; 60 * 90 * 4]);
    image.wait().unwrap();
    let cover = Key::original(crate::assets::book_cover_key(&id, &key));
    deliver(&mut rt, vec![(cover, image)]);
    picture(&rt, "Book cover");
    assert_eq!(rt.state.reader.source.as_deref(), Some(body));
    let prepared = rt.state.reader.source_mapping.as_ref().unwrap();
    let source = prepared.source_range(0..body.len()).unwrap();
    assert_eq!(&raw[source], body);
    assert_eq!(rt.state.reader.sources[&id].1, raw);
}

#[test]
fn image_completion_while_away_is_available_in_the_first_return_frame() {
    let (mut rt, _) = fixture();
    let directory = tempfile::tempdir().unwrap();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (started, receive) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch_gate = gate.clone();
    let fetch_calls = calls.clone();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2192,
        1359,
        image::Rgba([240; 4]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let png = png.into_inner();
    rt.state.images = Some(Store::with_fetch_for_tests(
        Cache {
            api: "https://image-navigation.test.convex.site".into(),
            user: "image-navigation".into(),
            root: Some(directory.path().into()),
        },
        rt.state.worker(),
        Arc::new(move |url| {
            fetch_calls.fetch_add(1, Ordering::SeqCst);
            started.send(()).unwrap();
            let mut released = fetch_gate.0.lock().unwrap();
            while !*released {
                released = fetch_gate.1.wait(released).unwrap();
            }
            if url == LOGO {
                Some(br##"<svg xmlns="http://www.w3.org/2000/svg" width="212" height="86"><rect width="212" height="86" fill="#808080"/></svg>"##.to_vec())
            } else {
                Some(png.clone())
            }
        }),
    ));
    rt.state
        .images
        .as_ref()
        .unwrap()
        .set_requests(Consumer::Reader, [Key::original(LOGO), Key::original(SHOT)]);
    // Both jobs have actually started; this is not a fabricated completion.
    for _ in 0..2 {
        receive.recv_timeout(Duration::from_secs(3)).unwrap();
    }
    click(&mut rt, "next-source");
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
    assert!(
        rt.state
            .images
            .as_ref()
            .unwrap()
            .requested_keys(Consumer::Reader)
            .is_empty()
    );
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let images = rt.state.images.as_ref().unwrap();
        if [LOGO, SHOT]
            .into_iter()
            .all(|url| images.get_snapshot(&Key::original(url)).phase == Phase::Ready)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "offscreen image work did not complete"
        );
        std::thread::yield_now();
    }
    // Decode completes while another article is mounted, in the same account.
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
    click(&mut rt, "previous-source");
    let first_logo = picture(&rt, "Yogurt logo").rect;
    let first_shot = picture(&rt, "Yogurt screenshot").rect;
    assert_eq!(
        first_logo[3], 172.0,
        "return must draw the ready logo, not its 28-point alt row"
    );
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        assert_eq!(picture(&rt, "Yogurt logo").rect, first_logo);
        assert_eq!(picture(&rt, "Yogurt screenshot").rect, first_shot);
    }
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "return must reuse the completed work"
    );
}

#[test]
fn ready_inline_pixels_and_geometry_survive_a_full_reader_unmount() {
    let (mut rt, loaded) = fixture();
    deliver(&mut rt, loaded.clone());
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let before_logo = picture(&rt, "Yogurt logo").rect;
    let before_shot = picture(&rt, "Yogurt screenshot").rect;
    for _ in 0..3 {
        click(&mut rt, "next-source");
        assert_eq!(rt.state.reader.selected.as_deref(), Some("two"));
        click(&mut rt, "previous-source");
        for _ in 0..30 {
            assert_eq!(picture(&rt, "Yogurt logo").rect, before_logo);
            assert_eq!(picture(&rt, "Yogurt screenshot").rect, before_shot);
            assert!([LOGO, SHOT].into_iter().all(|url| {
                rt.state
                    .images
                    .as_ref()
                    .unwrap()
                    .get_snapshot(&Key::original(url))
                    .image
                    .as_ref()
                    .is_some_and(Image::is_ready)
            }));
            rt.frame(1.0 / 60.0);
        }
    }
}

#[test]
fn ready_inline_image_pixels_are_present_in_the_first_gpu_return_frame() {
    use rune::compose::{Compositor, Frame};
    use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};

    let (mut rt, loaded) = fixture();
    deliver(&mut rt, loaded);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    rt.track_marks = true;
    let gpu = Gpu::headless();
    let target = Offscreen::new(&gpu.device, 2240, 1520);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut fx = effects::GalleryFx::default();
    let mut capture = |rt: &mut Runtime<State>| {
        // Match Rune's native/headless host prelude: compositors draw images
        // only after the host uploads the runtime's image atlas.
        renderer.upload_images(&gpu.device, &gpu.queue, &mut rt.images);
        renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (2240, 1520));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        fx.render(&mut Frame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &target.view,
            format: OFFSCREEN_FORMAT,
            size: (2240, 1520),
            dt: 0.0,
            update_ms: 0.0,
            rt,
            ui: &mut renderer,
        });
        target.copy(&mut encoder);
        gpu.queue.submit([encoder.finish()]);
        target.read(&gpu.device)
    };
    let logo = picture(&rt, "Yogurt logo").rect;
    let sample = |pixels: &[u8]| {
        // A patch well inside the image, excluding radius/edge antialiasing.
        let x = (logo[0] as usize + 20) * 2;
        let y = (logo[1] as usize + 20) * 2;
        let mut result = Vec::new();
        for row in y..y + 80 {
            let start = (row * 2240 + x) * 4;
            result.extend_from_slice(&pixels[start..start + 160 * 4]);
        }
        result
    };
    let before = sample(&capture(&mut rt));
    assert!(
        before
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| (60..245).contains(&pixel[0])),
        "the fixture must actually draw pixels"
    );
    click(&mut rt, "next-source");
    let away = sample(&capture(&mut rt));
    assert_ne!(
        away, before,
        "the sampled patch must distinguish the shown image from the intervening article"
    );
    click(&mut rt, "previous-source");
    let first_return = sample(&capture(&mut rt));
    assert!(
        first_return == before,
        "ready pixels must match on the first GPU return frame ({} differing bytes)",
        first_return
            .iter()
            .zip(&before)
            .filter(|(a, b)| a != b)
            .count()
    );
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(sample(&capture(&mut rt)), before);
}

#[test]
fn image_readiness_commits_without_interpolating_inline_geometry() {
    let (mut rt, loaded) = fixture();
    deliver(&mut rt, loaded);
    let first = picture(&rt, "Yogurt logo").rect;
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let settled = picture(&rt, "Yogurt logo").rect;
    eprintln!("ready commit first={first:?}, settled={settled:?}");
    assert_eq!(
        first, settled,
        "image readiness is a data commit, not a layout animation"
    );
}

#[test]
fn removing_the_selected_last_document_releases_reader_interest() {
    let (mut rt, loaded) = fixture();
    deliver(&mut rt, loaded);
    rt.update(|state, _| state.select("one".into()));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .images
            .as_ref()
            .unwrap()
            .requested_keys(Consumer::Reader)
            .len(),
        2
    );
    rt.state
        .worker()
        .send(Event::Update(Update::Documents(Vec::new())));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.reader.selected.is_none());
    assert!(
        rt.state
            .images
            .as_ref()
            .unwrap()
            .requested_keys(Consumer::Reader)
            .is_empty(),
        "a reader with no source must not keep deleted-document requests pinned"
    );
}

#[test]
fn a_thumbnail_url_change_cannot_reuse_a_previous_hero_after_completion() {
    let (mut rt, loaded) = fixture();
    let logo = loaded[0].1.clone();
    deliver(&mut rt, loaded);
    rt.update(|state, _| {
        state.library.documents[0].thumbnail_url = Some(LOGO.into());
        state.select("one".into());
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("source-cover").is_some());
    let mut documents = rt.state.library.documents.clone();
    let new_url = "https://example.com/replacement-hero.png";
    documents[0].thumbnail_url = Some(new_url.into());
    rt.state
        .worker()
        .send(Event::Update(Update::Documents(documents)));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("source-cover").is_none(),
        "the old cached URL cannot stand in for a new hero"
    );
    assert!(
        rt.state
            .images
            .as_ref()
            .unwrap()
            .requested_keys(Consumer::Reader)
            .contains(&Key::original(new_url))
    );
    rt.state
        .images
        .as_ref()
        .unwrap()
        .insert_ready(Key::original(new_url), logo);
    rt.state.worker().send(Event::ImagesChanged);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("source-cover").is_some());
}

#[test]
fn evicted_pixels_keep_hero_and_inline_geometry_from_the_same_store_entry() {
    let (mut rt, mut loaded) = fixture();
    let hero_url = "https://example.com/yogurt-hero.png";
    let decoder = ImageCache::new(Arc::new(|| {}));
    let hero = decoder.rgba(1200, 600, vec![240; 1200 * 600 * 4]);
    hero.wait().unwrap();
    loaded.push((Key::original(hero_url), hero));
    rt.update(|state, _| {
        state.library.documents[0].thumbnail_url = Some(hero_url.into());
        state.request_reader_images();
    });
    deliver(&mut rt, loaded.clone());
    let before_cover = rt.find("source-cover").unwrap();
    let before_logo = picture(&rt, "Yogurt logo").rect;
    let before_shot = picture(&rt, "Yogurt screenshot").rect;
    let verge_url = "https://example.com/verge-hero.jpg";
    let rune_sizes = [
        (1920, 1080),
        (2560, 1640),
        (2560, 1600),
        (1800, 1240),
        (1280, 720),
        (1240, 1040),
    ];
    let rune_body = rune_sizes
        .iter()
        .enumerate()
        .map(|(i, _)| format!("![Rune {i}](https://example.com/rune-{i}.png)"))
        .collect::<Vec<_>>()
        .join("\n\n");
    rt.update(|state, _| {
        state.library.documents[1].thumbnail_url = Some(verge_url.into());
        state.insert_source(
            "three".into(),
            state.library.documents[2].source_key.clone(),
            rune_body,
        );
    });
    rt.frame(1.0 / 60.0);
    click(&mut rt, "next-source");
    let verge = decoder.rgba(1200, 625, vec![180; 1200 * 625 * 4]);
    verge.wait().unwrap();
    deliver(&mut rt, vec![(Key::original(verge_url), verge)]);
    click(&mut rt, "next-source");
    let rune_images = rune_sizes
        .into_iter()
        .enumerate()
        .map(|(index, (w, h))| {
            let image = decoder.rgba(w, h, vec![200; (w * h * 4) as usize]);
            image.wait().unwrap();
            (
                Key::original(format!("https://example.com/rune-{index}.png")),
                image,
            )
        })
        .collect();
    deliver(&mut rt, rune_images);
    // Actual-sized three-article demand exceeds the store's pixel budget;
    // the previous hero/logo/screenshot pixels are legitimately evicted.
    let mut evicted = 0;
    for (key, _) in &loaded {
        let snapshot = rt.state.images.as_ref().unwrap().get_snapshot(key);
        evicted += usize::from(snapshot.image.is_none());
        assert!(snapshot.dimensions.is_some());
    }
    assert!(
        evicted > 0,
        "actual-sized neighbors must exercise pixel eviction"
    );
    click(&mut rt, "previous-source");
    click(&mut rt, "previous-source");
    assert_eq!(
        rt.find("source-cover"),
        Some(before_cover),
        "eviction must not remove a known hero's layout slot"
    );
    assert_eq!(picture(&rt, "Yogurt logo").rect, before_logo);
    assert_eq!(picture(&rt, "Yogurt screenshot").rect, before_shot);
    deliver(&mut rt, loaded);
    assert_eq!(rt.find("source-cover"), Some(before_cover));
    assert_eq!(picture(&rt, "Yogurt logo").rect, before_logo);
    assert_eq!(picture(&rt, "Yogurt screenshot").rect, before_shot);
}

#[test]
fn an_evicted_hero_keeps_its_slot_when_another_reader_pins_the_pixel_budget() {
    let (mut rt, mut loaded) = fixture();
    let hero_url = "https://example.com/hero-to-evict.png";
    let decoder = ImageCache::new(Arc::new(|| {}));
    let hero = decoder.rgba(1200, 600, vec![240; 1200 * 600 * 4]);
    hero.wait().unwrap();
    loaded.push((Key::original(hero_url), hero));
    rt.update(|state, _| {
        state.library.documents[0].thumbnail_url = Some(hero_url.into());
        state.insert_source("two".into(), state.library.documents[1].source_key.clone(),
            "![First](https://example.com/large-first.png)\n\n![Second](https://example.com/large-second.png)".into());
        state.request_reader_images();
    });
    deliver(&mut rt, loaded.clone());
    let before_cover = rt.find("source-cover").unwrap();
    let before_logo = picture(&rt, "Yogurt logo").rect;
    let before_shot = picture(&rt, "Yogurt screenshot").rect;
    click(&mut rt, "next-source");
    let large = decoder.rgba(4096, 2048, vec![180; 4096 * 2048 * 4]);
    large.wait().unwrap();
    deliver(
        &mut rt,
        vec![
            (
                Key::original("https://example.com/large-first.png"),
                large.clone(),
            ),
            (Key::original("https://example.com/large-second.png"), large),
        ],
    );
    let snapshot = rt
        .state
        .images
        .as_ref()
        .unwrap()
        .get_snapshot(&Key::original(hero_url));
    assert!(
        snapshot.image.is_none(),
        "active neighboring images must evict the old hero pixels"
    );
    assert_eq!(snapshot.dimensions, Some([1200, 600]));
    click(&mut rt, "previous-source");
    for _ in 0..30 {
        assert_eq!(rt.find("source-cover"), Some(before_cover));
        assert_eq!(picture(&rt, "Yogurt logo").rect, before_logo);
        assert_eq!(picture(&rt, "Yogurt screenshot").rect, before_shot);
        rt.frame(1.0 / 120.0);
    }
    deliver(&mut rt, loaded);
    assert_eq!(rt.find("source-cover"), Some(before_cover));
    assert_eq!(picture(&rt, "Yogurt logo").rect, before_logo);
    assert_eq!(picture(&rt, "Yogurt screenshot").rect, before_shot);
}

/// Local diagnostic uses only the three explicitly copied public articles.
/// `snapshots` is ignored; the ordinary suite has no user-cache dependency.
#[test]
#[ignore = "requires snapshots/image-lifecycle/actual-public/input.json"]
fn actual_yogurt_after_verge_and_rune_has_stable_first_return_layout() {
    #[derive(serde::Deserialize)]
    struct Article {
        document: Document,
        body: String,
        images: std::collections::HashMap<String, String>,
    }
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("snapshots/image-lifecycle/actual-public");
    let articles: Vec<Article> =
        serde_json::from_slice(&std::fs::read(fixture.join("input.json")).unwrap()).unwrap();
    assert_eq!(articles.len(), 3);
    let mut state = State::default();
    library_scene(&mut state);
    state.appearance.settings = theme::ThemeSettings {
        appearance: theme::Appearance::Dark,
        variant: theme::ThemeVariant::Savit,
        accent: theme::Accent::Coral,
    };
    state.library.documents = articles.iter().map(|a| a.document.clone()).collect();
    state.library.workspace = None;
    state.reader.selected = None;
    state.reader.source = None;
    state.reader.sources.clear();
    state.reader.source_order.clear();
    for article in &articles {
        state.insert_source(
            article.document.id.clone(),
            article.document.source_key.clone(),
            article.body.clone(),
        );
    }
    let temporary = tempfile::tempdir().unwrap();
    let cache = Cache {
        api: "https://actual-public.test.convex.site".into(),
        user: "public-navigation".into(),
        root: Some(temporary.path().into()),
    };
    for article in &articles {
        for (url, filename) in &article.images {
            assets::write(
                &cache,
                url,
                &std::fs::read(fixture.join(filename)).unwrap(),
                &|| true,
            );
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch_calls = calls.clone();
    state.images = Some(Store::with_fetch_for_tests(
        cache,
        state.worker(),
        Arc::new(move |_| {
            fetch_calls.fetch_add(1, Ordering::SeqCst);
            None
        }),
    ));
    state.select(articles[0].document.id.clone());
    let mut rt = Runtime::new(state, ui::view, (1728.0, 1002.0), Env::new(false, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);

    fn settle(rt: &mut Runtime<State>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let images = rt.state.images.as_ref().unwrap();
            let keys = images.requested_keys(Consumer::Reader);
            if keys
                .iter()
                .all(|key| matches!(images.get_snapshot(key).phase, Phase::Ready | Phase::Failed))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "actual public article image load timed out"
            );
            rt.frame(1.0 / 120.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..60 {
            rt.frame(1.0 / 120.0);
        }
    }
    fn source_nodes(rt: &Runtime<State>, id: &str) -> Vec<serde_json::Value> {
        let key = format!("source-scroll-{id}");
        rt.elements().into_iter().filter(|e| e.path.contains(&key) && e.visible[2] > 0.0 && e.visible[3] > 0.0)
            .map(|e| serde_json::json!({"path":e.path,"key":e.key,"role":e.role,"rect":e.rect,"visible":e.visible,"scrolled":e.scrolled,"opacity":e.opacity})).collect()
    }
    fn phases(rt: &Runtime<State>, article: &Article) -> Vec<serde_json::Value> {
        assets::requested_urls(&article.document, &article.body).into_iter().map(|url| {
            let snapshot = rt.state.images.as_ref().unwrap().get_snapshot(&Key::original(&url));
            serde_json::json!({"url":url,"phase":format!("{:?}",snapshot.phase),"dimensions":snapshot.dimensions,"ready":snapshot.image.is_some()})
        }).collect()
    }
    settle(&mut rt);
    let yogurt_id = &articles[0].document.id;
    let baseline = source_nodes(&rt, yogurt_id);
    let yogurt_initial = phases(&rt, &articles[0]);
    click(&mut rt, "next-source");
    settle(&mut rt);
    click(&mut rt, "next-source");
    settle(&mut rt);
    let yogurt_after_rune = phases(&rt, &articles[0]);
    let rune_phases = phases(&rt, &articles[2]);
    click(&mut rt, "previous-source");
    settle(&mut rt);
    click(&mut rt, "previous-source");
    let first_return = source_nodes(&rt, yogurt_id);
    let first_phases = phases(&rt, &articles[0]);
    let mut frames =
        vec![serde_json::json!({"frame":0,"nodes":first_return,"images":first_phases})];
    let deadline = Instant::now() + Duration::from_secs(5);
    for index in 1..=120 {
        rt.frame(1.0 / 120.0);
        frames.push(serde_json::json!({"frame":index,"nodes":source_nodes(&rt,yogurt_id),"images":phases(&rt,&articles[0])}));
        if phases(&rt, &articles[0]).iter().all(|p| p["ready"] == true) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut rt);
    let settled = source_nodes(&rt, yogurt_id);
    let report = serde_json::json!({"window":[1728,1002],"scale":2,"baseline":baseline,"yogurtInitially":yogurt_initial,"yogurtAfterRune":yogurt_after_rune,"runeImages":rune_phases,"firstReturn":first_return,"settledReturn":settled,"frames":frames,"networkFetches":calls.load(Ordering::SeqCst)});
    let report_path = fixture.parent().unwrap().join("actual-navigation.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    eprintln!(
        "actual public navigation images after Rune: {}",
        report["yogurtAfterRune"]
    );
    eprintln!(
        "first-return equals baseline: {}, settled-return equals baseline: {}, network requests: {}",
        first_return == baseline,
        settled == baseline,
        report["networkFetches"]
    );
    assert!(
        first_return == baseline,
        "actual public image layout changed after the documented two-neighbor visit; report: {}",
        report_path.display()
    );
    assert!(
        report["frames"]
            .as_array()
            .unwrap()
            .iter()
            .all(|frame| frame["nodes"] == report["baseline"]),
        "actual public image geometry changed on a later pixel-readiness frame; report: {}",
        report_path.display()
    );
    assert!(settled == baseline);
}
