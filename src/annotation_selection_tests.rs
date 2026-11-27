use rune::{Cx, El, Env, Runtime};
use rune_kit::{Markdown, MarkdownStyle};
#[derive(Default)]
struct Probe {
    range: Option<std::ops::Range<usize>>,
}
fn view(_: &Probe, _cx: &mut Cx<Probe>) -> El {
    let src = "# Heading\n\nCafé **bold** &amp; repeated.\n\n- one\n- two\n\n> quote\n\n| Head | Other |\n|---|---|\n| Cell | Value |";
    Markdown::new(src)
        .selectable(true)
        .render(&MarkdownStyle::neutral(false))
        .key("sample")
        .on_selection_change(move |s: &mut Probe, change, _| {
            s.range = change
                .selection()
                .and_then(|sel| rune_kit::markdown::selection_source_range(src, "sample", sel));
        })
}
#[test]
fn annotation_native_selection_maps_entities_formatting_nested_lists_and_tables() {
    let mut rt = Runtime::new(Probe::default(), view, (600.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    for (key, range, expected) in [
        ("sample/b1", 6..10, "bold"),
        ("sample/b1", 11..12, "&amp;"),
        ("sample/b2/i1/b0", 0..3, "two"),
        ("sample/b3/b0", 0..5, "quote"),
    ] {
        rt.update(|_, tx| tx.select_text(key, range.clone()));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            rt.selected_text().is_some(),
            "Source mapping preserves native Copy selection"
        );
        let src = "# Heading\n\nCafé **bold** &amp; repeated.\n\n- one\n- two\n\n> quote\n\n| Head | Other |\n|---|---|\n| Cell | Value |";
        assert_eq!(
            rt.state.range.clone().map(|r| &src[r]),
            Some(expected),
            "{key}"
        );
    }
}

#[test]
fn annotation_source_range_spans_blocks_and_table_cells_without_quote_search() {
    let mut rt = Runtime::new(Probe::default(), view, (600.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.select_all_text("sample/b4/r0/c0"));
    rt.frame(0.0);
    rt.frame(0.0);
    let src = "# Heading\n\nCafé **bold** &amp; repeated.\n\n- one\n- two\n\n> quote\n\n| Head | Other |\n|---|---|\n| Cell | Value |";
    assert_eq!(rt.state.range.clone().map(|r| &src[r]), Some("Cell"));
    rt.update(|_, tx| tx.select_all_text("sample"));
    rt.frame(0.0);
    rt.frame(0.0);
    let r = rt.state.range.clone().unwrap();
    assert_eq!(r.start, 2);
    assert_eq!(r.end, src.rfind("Value").unwrap() + 5);
}

#[derive(Default)]
struct HitProbe {
    point: Option<[f32; 2]>,
    selected: Option<String>,
    links: usize,
}
fn hit_view(_: &HitProbe, _: &mut Cx<HitProbe>) -> El {
    let source = "A long paragraph has a [normal link](https://example.com/) inside highlighted words and wraps over several lines.";
    Markdown::new(source)
        .selectable(true)
        .highlights([(
            5..source.len() - 10,
            rune_kit::markdown::Highlight::new().key("annotation-one"),
        )])
        .on_link(|s: &mut HitProbe, _| s.links += 1)
        .render(&MarkdownStyle::neutral(false))
        .key("sample")
        .w(170.0)
        .on_pointer_move(|s: &mut HitProbe, p| s.point = Some([p.x, p.y]))
        .on_background_press_tx(|s: &mut HitProbe, tx| {
            if tx.text_selection().is_some() {
                return;
            }
            if let Some([x, y]) = s.point {
                tx.element_at_in_with(
                    "sample",
                    x,
                    y,
                    rune::Pick::default().highlights(true),
                    |s: &mut HitProbe, p, _| {
                        s.selected = p.and_then(|p| p.key().map(str::to_string))
                    },
                );
            }
        })
}
#[test]
fn annotation_hit_picking_uses_actual_line_boxes_and_retains_link_priority() {
    let mut rt = Runtime::new(
        HitProbe::default(),
        hit_view,
        (240.0, 600.0),
        Env::new(false, 1.0),
    );
    rt.frame(0.0);
    let boxes = rt.text_range_anchor("sample/b0", 5..70).unwrap().rects;
    let r = boxes[0];
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    assert_eq!(
        rt.element_at_in_with("sample", x, y, rune::Pick::default().highlights(true))
            .unwrap()
            .key(),
        Some("annotation-one")
    );
    let prefix = rt
        .element_at_in_with(
            "sample",
            r[0] - 2.0,
            y,
            rune::Pick::default().highlights(true),
        )
        .unwrap();
    assert_ne!(prefix.key(), Some("annotation-one"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.selected.as_deref(), Some("annotation-one"));
    let (lx, ly) = rt.find("https://example.com/").unwrap();
    rt.pointer_move(lx, ly);
    rt.pointer_down(lx, ly);
    rt.pointer_up(lx, ly);
    rt.frame(0.0);
    assert_eq!(rt.state.links, 1);
}

#[test]
fn authored_selection_offsets_preserve_native_geometry_and_text_case_expansion() {
    struct AuthoredProbe {
        content: String,
        uppercase: bool,
    }
    fn view(s: &AuthoredProbe, _: &mut Cx<AuthoredProbe>) -> El {
        let start = s.content.find("365").unwrap();
        let label = rune::text(&s.content)
            .isolate(start..start + 3, rune::Direction::Ltr)
            .selectable(true)
            .key("authored-text");
        if s.uppercase {
            label.text_case(rune::TextCase::Uppercase)
        } else {
            label
        }
    }
    for uppercase in [false, true] {
        let content = "Straße 365 after";
        let mut rt = Runtime::new(
            AuthoredProbe {
                content: content.into(),
                uppercase,
            },
            view,
            (500.0, 200.0),
            Env::new(false, 2.0),
        );
        rt.frame(0.0);
        rt.update(|_, tx| tx.select_all_text("authored-text"));
        rt.frame(0.0);
        let selection = rt.selection().unwrap();
        let piece = selection.texts().iter().find(|t| t.is_selected()).unwrap();
        assert_eq!(piece.authored_range(), 0..content.len());
        assert!(piece.range().end > piece.authored_range().end);
        assert_eq!(rt.selected_text().as_deref(), Some(content));
        assert!(
            !rt.text_range_anchor(piece.path(), piece.range())
                .unwrap()
                .rects
                .is_empty()
        );
    }
}
