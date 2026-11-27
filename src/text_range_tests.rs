//! The framework extension is tested through real shaping and input, not synthetic rectangles.
use rune::{Cx, El, Env, Link, Runtime, ScrollSpec, col, el, text};
#[derive(Default)]
struct Probe {
    hover: Option<rune::LinkHover>,
    enters: usize,
    clicks: usize,
}
const TEXT: &str = "Café — a wrapped link with enough words to cross several lines — after.";
fn view(_: &Probe, _: &mut Cx<Probe>) -> El {
    col()
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_link_hover(|s: &mut Probe, link, _| {
            if link.is_some() {
                s.enters += 1;
            }
            s.hover = link;
        })
        .child(
            text(TEXT)
                .key("range-text")
                .w(160.0)
                .wrap()
                .font(rune::TextStyle::new(16.0, 400.0))
                .link(Link::new(10..65, "https://example.com/"))
                .on_link(|s: &mut Probe, _, _| s.clicks += 1),
        )
        .child(el().h(900.0))
}
#[test]
fn wrapped_native_ranges_anchor_hover_and_keep_normal_link_clicks() {
    let mut rt = Runtime::new(Probe::default(), view, (240.0, 240.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let anchor = rt.text_range_anchor("range-text", 10..65).unwrap();
    assert!(
        anchor.rects.len() >= 2,
        "wrapped ranges expose their separate native line boxes"
    );
    assert!(
        rt.text_range_anchor("range-text", 4..5).is_none(),
        "UTF-8 continuation bytes cannot become ranges"
    );
    let r = anchor.rects[1];
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    let hovered = rt.state.hover.as_ref().unwrap();
    assert_eq!(hovered.anchor, anchor);
    assert_eq!(hovered.hit_rect, r);
    rt.frame(0.2);
    assert_eq!(rt.state.enters, 1, "idle hover does not emit continuously");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.clicks, 1);
    rt.pointer_move(x + 1.0, y);
    rt.frame(0.0);
    assert!(rt.state.hover.is_some());
    rt.pointer_leave();
    rt.frame(0.0);
    assert!(rt.state.hover.is_none());
}
#[test]
fn scrolling_dismisses_ranges_and_does_not_hover_new_links_under_a_stationary_pointer() {
    let mut rt = Runtime::new(Probe::default(), view, (240.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let r = rt.text_range_anchor("range-text", 10..65).unwrap().rects[1];
    rt.pointer_move(r[0] + 5.0, r[1] + 5.0);
    rt.frame(0.0);
    assert!(rt.state.hover.is_some());
    rt.wheel(80.0, 100.0, -150.0);
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.hover.is_none());
}
