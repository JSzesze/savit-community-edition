//! Interaction feedback for the desktop sidebar.
use crate::theme::ResolvedTheme;
use rune::{Color, El};

pub(super) fn sidebar_selection(theme: &ResolvedTheme) -> Color {
    let strength = if theme.kit.dark { 0.05 } else { 0.12 };
    theme.colors.page.mix(theme.colors.accent, strength)
}

pub(super) fn sidebar_item(element: El, selected: bool, theme: &ResolvedTheme) -> El {
    let colors = &theme.colors;
    let base = if selected {
        sidebar_selection(theme)
    } else {
        colors.page
    };
    // Rune draws hover and press over the resting fill. Give each its own
    // opaque color so the pressed surface stays consistent as hover fades.
    let (hover, press) = if theme.kit.dark {
        (0.012, 0.022)
    } else {
        (0.045, 0.075)
    };
    element
        .fill(if selected { base } else { Color::TRANSPARENT })
        .hover(base.mix(colors.text, hover))
        .press(base.mix(colors.text, press))
        .focus_ring(1.5, 0.0, colors.focus)
}
