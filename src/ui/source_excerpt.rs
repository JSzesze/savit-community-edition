//! The shared source-context window used by links and minimap highlights.
use crate::theme::ResolvedTheme;
use rune::{El, Span, col, el, text};
use std::ops::Range;

pub(super) struct Preview<'a> {
    pub context: &'a str,
    pub highlight: Range<usize>,
    pub color: rune::Color,
    pub underline: bool,
    pub key: &'static str,
    pub label: &'static str,
}

/// The excerpt is a window onto the source, with its marked passage in the clear
/// center of an eased mask. Measure using the same native font and wrap width as
/// the text itself; long labels and non-Latin prose need real line geometry.
pub(super) fn build(preview: Preview<'_>, theme: &ResolvedTheme, width: f32) -> El {
    let Preview {
        context,
        highlight,
        color,
        underline,
        key,
        label,
    } = preview;
    let style = rune::TextStyle {
        line_height: 22.0,
        ..rune::TextStyle::new(14.0, 400.0)
    };
    let c = theme.colors;
    let version = rune::memo::digest(&(
        "source-context-v3",
        key,
        label,
        color,
        underline,
        context,
        &highlight,
        width.to_bits(),
        c.muted,
        c.text,
        c.accent,
        c.surface,
    ));
    rune::memo::cached(version, || {
        let wrap = width - 48.0;
        let measure = |end| rune::text::measure(&context[..end], &[], style, Some(wrap)).1;
        let total = measure(context.len());
        let height = (total + 24.0).clamp(104.0, 208.0);
        let start = (measure(highlight.start) - style.line_height).max(0.0);
        let end = measure(highlight.end);
        let offset = if total <= height - 24.0 {
            (height - total) * 0.5
        } else {
            height * 0.5 - (start + end) * 0.5
        };
        let ink = if c.page.r < 0.2 {
            c.muted.mix(c.surface, 0.18)
        } else {
            c.muted
        };
        col()
            .key(format!("{key}-preview"))
            .role("tooltip")
            .label(label)
            .w(width)
            .px(24.0)
            .child(
                el().key(format!("{key}-window"))
                    .w_full()
                    .h(height)
                    .clip_fade(0.0, height * 0.28, 0.0, height * 0.32)
                    .child(
                        text(context)
                            .key(format!("{key}-text"))
                            .absolute(0.0, offset)
                            .w_full()
                            .min_w(0.0)
                            .font(style)
                            .color(ink)
                            .wrap()
                            .spans(vec![
                                Span::new(highlight.start, highlight.end)
                                    .color(c.text)
                                    .bg(color.alpha(0.18), 2.0)
                                    .underline(if underline {
                                        color
                                    } else {
                                        rune::Color::TRANSPARENT
                                    }),
                            ]),
                    ),
            )
    })
}
