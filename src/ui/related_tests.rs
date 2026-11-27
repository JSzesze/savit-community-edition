use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

const GUIDE: &str = "related-link-one-https://example.test/guide";
const OTHER: &str = "related-link-one-https://example.test/other";
const OPEN_GUIDE: &str = "related-link-one-https://example.test/guide-open";

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let theme = ResolvedTheme::get(state.appearance.settings, cx.system_dark());
    let mut overlays = Vec::new();
    let section = related::build(state, theme, &mut overlays);
    rune::col()
        .w_full()
        .h_full()
        .child(reader::scroll_content(
            rune::col().key("source-article").w_full().children(section),
            theme,
        ))
        .children(overlays)
}

fn scene(collapsed: bool, reduced: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    state.reader.related = crate::related_links::extract(
        "[Guide](https://example.test/guide) and [Other](https://example.test/other).",
        None,
    );
    state.reader.related_for = Some(("one".into(), "preview".into()));
    state.reader.related_collapsed = collapsed;
    let mut rt = Runtime::new(state, view, (600.0, 500.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn toggle(rt: &mut Runtime<State>) {
    let (x, y) = rt.find("related-toggle").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn related_rows_start_settled_and_stagger_downward_with_reduced_motion_support() {
    for reduced in [false, true] {
        let initial = scene(false, reduced);
        for key in [GUIDE, OTHER] {
            let row = element(&initial, key);
            assert_eq!(row.opacity, 1.0, "first paint never fades");
            assert_eq!(row.rect, row.target, "first paint never moves");
        }

        let mut rt = scene(true, reduced);
        toggle(&mut rt);
        rt.frame(1.0 / 120.0);
        let guide = element(&rt, GUIDE);
        let other = element(&rt, OTHER);
        assert!(guide.opacity > 0.0 && guide.opacity < 1.0);
        assert!(
            guide.opacity > other.opacity,
            "the first link leads the ripple"
        );
        assert_eq!(
            other.opacity, 0.0,
            "the next link waits for its stagger cue"
        );
        if reduced {
            assert_eq!(
                guide.rect, guide.target,
                "Reduce Motion keeps only the fade"
            );
        } else {
            assert!(
                guide.rect[1] < guide.target[1],
                "unfolds downward from above"
            );
        }
        for _ in 0..120 {
            rt.frame(1.0 / 120.0);
        }
        assert_eq!(element(&rt, GUIDE).opacity, 1.0);
        assert_eq!(element(&rt, GUIDE).rect, element(&rt, GUIDE).target);
    }
}

#[test]
fn related_rows_fade_out_and_revive_when_collapse_is_reversed() {
    let mut rt = scene(false, false);
    let expanded_height = element(&rt, "source-article").rect[3];
    toggle(&mut rt);
    let folding = element(&rt, "source-article");
    assert!(
        folding.rect[3] > folding.target[3] + 1.0,
        "collapse retains its presented height"
    );
    assert!(
        (folding.rect[3] - expanded_height).abs() < 1.0,
        "no first-frame collapse jump"
    );
    rt.frame(1.0 / 120.0);
    let leaving = element(&rt, GUIDE);
    assert!(leaving.exiting && leaving.opacity > 0.0 && leaving.opacity < 1.0);
    assert!(
        rt.find(GUIDE).is_none(),
        "exiting links cannot be activated"
    );
    toggle(&mut rt);
    assert!(!element(&rt, GUIDE).exiting);
    assert!(
        (element(&rt, GUIDE).opacity - leaving.opacity).abs() < 0.001,
        "reversal preserves the current opacity before the next spring step"
    );
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(element(&rt, GUIDE).opacity, 1.0);
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some(GUIDE))
            .count(),
        1
    );
    toggle(&mut rt);
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some(GUIDE))
    );
    assert_eq!(element(&rt, "source-article").rect[3], 64.0);
}

#[test]
fn related_collapse_near_the_article_end_changes_scroll_extent_smoothly() {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let prose = "A paragraph to keep the reader well below the top of the document.\n\n".repeat(80);
    let links = (0..40)
        .map(|i| format!("[Link {i}](https://example.test/{i}) "))
        .collect::<String>();
    state.insert_source("one".into(), "preview".into(), format!("{prose}{links}"));
    state.update_source();
    let mut rt = Runtime::new(state, super::view, (1120.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_center_in_instant("source-scroll-one", "related-toggle"));
    rt.frame(0.0);
    let before = element(&rt, "related-toggle").rect[1];
    assert!(
        before > 100.0 && before < 500.0,
        "header starts inside the scrolled reader: {before}"
    );
    toggle(&mut rt);
    let first = element(&rt, "related-toggle").rect[1];
    assert!(
        (first - before).abs() < 1.0,
        "the collapse commit cannot jump the page: {before} -> {first}"
    );
    let mut previous = first;
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
        let y = element(&rt, "related-toggle").rect[1];
        assert!(
            (y - previous).abs() < 40.0,
            "scroll extent must glide: {previous} -> {y}"
        );
        previous = y;
    }
    let article = element(&rt, "source-article");
    assert_eq!(article.rect[3], article.target[3]);
    assert!(rt.find("related-toggle").is_some());
    let toggle = element(&rt, "related-toggle");
    assert_eq!(toggle.expanded, Some(false));
    assert!(
        toggle.rect[2] > 500.0 && toggle.rect[3] == 44.0,
        "the whole disclosure header is a target"
    );
    assert_eq!(
        element(&rt, "related-toggle-action").text.as_deref(),
        Some("Show links")
    );
}

#[test]
fn related_focus_and_preview_follow_the_url_after_reordering() {
    let mut rt = scene(false, false);
    rt.update(|_, tx| tx.focus(OPEN_GUIDE, true));
    rt.frame(0.0);
    let path = element(&rt, OPEN_GUIDE).path;
    rt.update(|state, tx| {
        state.reader.related.swap(0, 1);
        tx.animated();
    });
    rt.frame(1.0 / 120.0);
    let guide = element(&rt, OPEN_GUIDE);
    assert_eq!(guide.path, path);
    assert!(
        guide.focused,
        "focus stays on the guide, rather than the old index"
    );
    rt.key(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(rt.state.reader.related_preview, Some(1));
    assert_eq!(rt.state.reader.related[1].url, "https://example.test/guide");
    assert!(
        rt.find("related-context-preview").is_some(),
        "preview uses the stable row anchor"
    );
}
