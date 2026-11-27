//! Selection actions must handle complete formatted paragraphs, not only short plain spans.
use super::*;
use rune::{Env, ImageCache, Runtime};
use std::sync::Arc;

const PARAGRAPH: &str = "Service is recovering for Microsoft Outlook and 365 after an [almost two-day outage](https://www.theverge.com/tech/1032226/microsoft-outlook-is-down) impacting millions of users around the world. While some apps and features are still running in a degraded state on Friday morning, some people (including *Verge* staffers) reported that access to their emails had been restored, though the flow of Outlook mail might be delayed.";
const HERO: &str = "https://example.com/outlook-cover.png";
fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.3);
    rt.frame(0.0);
}
fn scene(hero: bool, dark: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.items.clear();
    state.annotations.open = false;
    state.ai.summary=Some("## Summary\n\nService recovery is progressing.\n\n- Restoration prioritizes stability.\n- Some users still see delays.".into());
    state.ai.status = Some("ready".into());
    let raw = if hero {
        format!(
            "![Outlook cover]({HERO})\n\n{PARAGRAPH}\n\nA following paragraph keeps the source readable."
        )
    } else {
        format!("{PARAGRAPH}\n\nA following paragraph keeps the source readable.")
    };
    state.reader.sources.get_mut("one").unwrap().1 = raw;
    if hero {
        state
            .library
            .documents
            .iter_mut()
            .find(|d| d.id == "one")
            .unwrap()
            .thumbnail_url = Some(HERO.into());
        state.images = Some(crate::image_store::Store::for_tests());
        state.request_reader_images();
        let decoder = ImageCache::new(Arc::new(|| {}));
        let image = decoder.rgba(1600, 900, vec![120; 1600 * 900 * 4]);
        image.wait().unwrap();
        state
            .images
            .as_ref()
            .unwrap()
            .insert_ready(crate::image_store::Key::original(HERO), image);
    }
    state.update_source();
    let mut rt = Runtime::new(state, view, (1120., 760.), Env::new(dark, 1.));
    settle(&mut rt);
    if hero {
        rt.update(|_, tx| tx.scroll_into_view("source-markdown/b0"));
        settle(&mut rt);
    }
    rt
}
fn paragraph(rt: &Runtime<State>) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| {
            e.text
                .as_deref()
                .is_some_and(|t| t.starts_with("Service is recovering"))
        })
        .unwrap()
}
fn assert_actions(rt: &Runtime<State>) {
    assert!(
        rt.selected_text().is_some(),
        "selection remains available to native Copy"
    );
    assert!(
        !rt.state.annotations.selection_dragging,
        "release must finish selection drag"
    );
    assert!(
        rt.state.annotations.selection.is_some(),
        "a valid formatted passage must map to original Markdown bytes"
    );
    let toolbar = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("annotation-selection-toolbar") && !e.exiting)
        .expect("selection toolbar");
    assert!(
        toolbar.visible[2] > 0. && toolbar.visible[3] > 0.,
        "toolbar must be visible inside reader"
    );
    let selection = rt.state.annotations.selection.as_ref().unwrap();
    assert!(selection.anchor.exact.contains("almost two-day outage"));
}
#[test]
fn whole_formatted_paragraph_selection_keeps_exact_source_and_toolbar() {
    for hero in [false, true] {
        for dark in [false, true] {
            let mut rt = scene(hero, dark);
            let source = rt.state.reader.sources.clone();
            let path = paragraph(&rt).path;
            rt.update(|_, tx| tx.select_all_text(&path));
            settle(&mut rt);
            assert_actions(&rt);
            assert_eq!(
                rt.state
                    .annotations
                    .selection
                    .as_ref()
                    .unwrap()
                    .anchor
                    .exact,
                PARAGRAPH
            );
            assert_eq!(rt.state.reader.sources, source);
        }
    }
}
#[test]
fn forward_and_backward_drags_across_link_and_italic_show_actions_after_release() {
    for backward in [false, true] {
        let mut rt = scene(true, false);
        let p = paragraph(&rt);
        let len = p.text.as_ref().unwrap().len();
        let first = rt.text_range_anchor(&p.path, 0..1).unwrap().rects[0];
        let last = rt.text_range_anchor(&p.path, len - 1..len).unwrap().rects[0];
        let mut a = (first[0] + 0.1, first[1] + first[3] * 0.5);
        let mut b = (last[0] + last[2] - 0.1, last[1] + last[3] * 0.5);
        if backward {
            std::mem::swap(&mut a, &mut b);
        }
        rt.pointer_move(a.0, a.1);
        rt.pointer_down(a.0, a.1);
        rt.pointer_move(b.0, b.1);
        rt.frame(0.0);
        rt.pointer_up(b.0, b.1);
        settle(&mut rt);
        assert_actions(&rt);
    }
}
#[test]
fn triple_click_on_formatted_paragraph_after_large_hero_shows_toolbar() {
    let mut rt = scene(true, true);
    let p = paragraph(&rt);
    let hit = rt.text_range_anchor(&p.path, 0..1).unwrap().rects[0];
    let (x, y) = (hit[0] + 1., hit[1] + hit[3] * 0.5);
    for _ in 0..3 {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.08);
    }
    settle(&mut rt);
    assert_actions(&rt);
    assert_eq!(
        rt.state
            .annotations
            .selection
            .as_ref()
            .unwrap()
            .anchor
            .exact,
        PARAGRAPH
    );
}

#[test]
fn double_click_on_a_number_uses_authored_bytes_for_highlight_actions() {
    let mut rt = scene(true, false);
    let p = paragraph(&rt);
    let start = p.text.as_ref().unwrap().find("365").unwrap();
    let hit = rt
        .text_range_anchor(&p.path, start..start + 3)
        .unwrap()
        .rects[0];
    let (x, y) = (hit[0] + hit[2] * 0.5, hit[1] + hit[3] * 0.5);
    for _ in 0..2 {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.08);
    }
    settle(&mut rt);
    assert_eq!(rt.selected_text().as_deref(), Some("365"));
    let selected = rt
        .state
        .annotations
        .selection
        .as_ref()
        .expect("numeric word maps to authored source");
    assert_eq!(selected.anchor.exact, "365");
    assert!(rt.find("annotation-selection-toolbar").is_some());
}

#[test]
fn partial_selection_after_a_number_maps_the_requested_words_not_a_shifted_passage() {
    let mut rt = scene(false, false);
    let p = paragraph(&rt);
    let phrase = "impacting millions";
    let start = p.text.as_ref().unwrap().find(phrase).unwrap();
    rt.update(|_, tx| tx.select_text(&p.path, start..start + phrase.len()));
    settle(&mut rt);
    assert_eq!(rt.selected_text().as_deref(), Some(phrase));
    let selected = rt
        .state
        .annotations
        .selection
        .as_ref()
        .expect("partial source range");
    assert_eq!(selected.anchor.exact, phrase);
    assert_eq!(selected.anchor.quote, phrase);
    assert!(rt.find("annotation-selection-toolbar").is_some());
}

#[test]
fn generated_isolates_do_not_remove_inline_code_padding_or_authored_direction_marks() {
    let samples = [
        (
            "Before `src/app.ts`, number 365, and an `--flag` afterwards.",
            "src/app.ts",
        ),
        (
            "Before \u{2068}authored\u{2069} and number 365 afterwards.",
            "\u{2068}authored\u{2069}",
        ),
    ];
    for (source, phrase) in samples {
        let mut rt = scene(false, false);
        rt.update(|state, tx| {
            state.reader.sources.get_mut("one").unwrap().1 = source.into();
            state.update_source();
            tx.instant();
        });
        settle(&mut rt);
        let p = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Before ")))
            .unwrap();
        let start = p.text.as_ref().unwrap().find(phrase).unwrap();
        rt.update(|_, tx| tx.select_text(&p.path, start..start + phrase.len()));
        settle(&mut rt);
        assert_eq!(rt.selected_text().as_deref(), Some(phrase));
        let selected = rt
            .state
            .annotations
            .selection
            .as_ref()
            .expect("authored range");
        assert_eq!(selected.anchor.exact, phrase);
        assert!(rt.find("annotation-selection-toolbar").is_some());
        rt.update(|_, tx| tx.select_all_text(&p.path));
        settle(&mut rt);
        assert_eq!(
            rt.state
                .annotations
                .selection
                .as_ref()
                .unwrap()
                .anchor
                .exact,
            source
        );
    }
}
