//! One chrome vocabulary; callers own composition and semantic content.
use crate::theme::ResolvedTheme;
use rune::{Color, El};
use std::rc::Rc;

fn chrome(element: El, background: Color, theme: &ResolvedTheme) -> El {
    element
        .radius(theme.surface.radius)
        .fill(background)
        .border(0.5, theme.surface.border)
}

/// A card on the page canvas, such as Notebook content and Settings groups.
pub(crate) fn panel(element: El, theme: &ResolvedTheme) -> El {
    chrome(element, theme.surface.panel, theme)
}

/// A quiet section within the reading surface, such as Overview and Summary options.
pub(crate) fn inset(element: El, theme: &ResolvedTheme) -> El {
    chrome(element, theme.surface.inset, theme)
}

/// A floating preview or drawer; one stroke and one restrained elevation.
pub(crate) fn overlay(element: El, theme: &ResolvedTheme) -> El {
    elevated(chrome(element, theme.surface.overlay, theme), theme)
}

fn elevated(element: El, theme: &ResolvedTheme) -> El {
    element.shadow(4.0, 16.0, theme.surface.shadow)
}

/// Passage notes remain reading text on a colored rule, without card chrome.
pub(crate) fn reading_note(element: El, color: Color, theme: &ResolvedTheme) -> El {
    element
        .radius(theme.radius.sm)
        .border_sides([0.0, 0.0, 0.0, 2.0], color.alpha(0.8))
}

/// Quiet reading chrome; the hit area stays fixed as the presentation lifts.
/// Idle notes carry a neutral hairline. Color and texture belong to interaction.
pub(crate) fn interactive_reading_note(
    content: El,
    color: Color,
    theme: &ResolvedTheme,
    lift: Rc<rune::Live<[f32; 2]>>,
    accents: bool,
) -> El {
    let presentation = rune::col()
        .w_full()
        .min_w(0.0)
        .live_offset(lift.smooth(rune::Spring::new(0.30, 0.0)))
        .child(
            rune::el()
                .w(1.0)
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .fill(theme.colors.muted.alpha(0.18))
                .inert()
                .a11y_hidden(),
        )
        .child(
            rune::el()
                .w(1.0)
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .fill(color.alpha(0.65))
                .group_opacity(0.0, 1.0)
                .inert()
                .a11y_hidden(),
        )
        .child(
            crate::effects::card_glow(color, theme.kit.dark)
                .radius(0.0)
                .opacity(if accents { 0.45 } else { 0.0 }),
        )
        .child(
            crate::effects::reader_note_edge(color, theme.colors.reader_bg)
                .opacity(1.0)
                .group_opacity(0.0, if accents { 0.14 } else { 0.0 }),
        )
        .child(content.w_full().min_w(0.0));
    rune::col()
        .w_full()
        .min_w(0.0)
        .hover_group()
        .hover_group_focus()
        .hover_motion(rune::Spring::new(0.30, 0.0), rune::Spring::new(0.20, 0.0))
        .on_hover_change_any(move |inside, tx| {
            lift.set([0.0, if inside { -1.0 } else { 0.0 }]);
            tx.live_only();
        })
        .press_scale(0.998)
        .child(presentation)
}
