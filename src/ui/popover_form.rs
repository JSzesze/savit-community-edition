//! Shared metrics and control treatment for popover forms.
use crate::theme::ResolvedTheme;
use rune::{El, Shadow, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

// Rune Kit's Popover caps its surface at 320pt, including the body padding.
// Keep this relationship explicit so a field can never widen its surface.
pub(super) const WIDTH: f32 = 320.0;
pub(super) const PADDING: f32 = 16.0;
pub(super) const BODY_WIDTH: f32 = WIDTH - 2.0 * PADDING;
pub(super) const CONTROL_HEIGHT: f32 = 28.0;
pub(super) const GAP: f32 = 12.0;

pub(super) fn kit(theme: &ResolvedTheme) -> Kit {
    let mut kit = theme.kit.clone();
    let field = theme.surface.inset;
    kit.c.bg_base = field;
    kit.c.bg_button_neutral = field;
    kit.c.hover = theme.colors.text.alpha(0.055);
    kit.c.pressed = theme.colors.text.alpha(0.10);
    kit.radius.md = theme.radius.md;
    let edge = Shadow {
        spread: 0.5,
        inset: true,
        color: theme.colors.border,
        ..Default::default()
    };
    kit.elevation.button_neutral = vec![edge];
    kit.elevation = kit.elevation.with_input(vec![edge]);
    kit
}

pub(super) fn body() -> El {
    col().w(BODY_WIDTH).min_w(0.0).gap(GAP)
}

pub(super) fn heading(value: &str, theme: &ResolvedTheme) -> El {
    text(value).font(theme.type_.label).color(theme.colors.text)
}

pub(super) fn label(value: &str, kit: &Kit) -> El {
    text(value)
        .font(kit.ty.small_medium)
        .color(kit.c.text_muted)
}

pub(super) fn field(name: &str, control: El, kit: &Kit) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(label(name, kit))
        .child(control)
}

pub(super) fn input(edit: &rune::TextEdit) -> TextInput {
    TextInput::new(edit).width(None).height(CONTROL_HEIGHT)
}

pub(super) fn button(title: &str) -> Button {
    Button::new(title)
        .control_size(ControlSize::Regular)
        .variant(ButtonVariant::Neutral)
}

pub(super) fn actions() -> El {
    row().w_full().min_w(0.0).justify_end().center_y().gap(8.0)
}

pub(super) fn divider(theme: &ResolvedTheme) -> El {
    el().w_full().h(0.5).fill(theme.colors.border)
}

pub(super) fn property(name: &str, value: El, kit: &Kit) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(12.0)
        .child(label(name, kit).w(64.0))
        .child(value.grow(1.0).shrink().min_w(0.0))
}

pub(super) fn value(value: &str, kit: &Kit) -> El {
    text(value)
        .font(kit.ty.ui)
        .color(kit.c.text_base)
        .wrap_anywhere()
}
