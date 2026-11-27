//! Shared, bounded feedback for real background work. No invented percentages.
use crate::theme::ResolvedTheme;
use rune::{El, Spring, SpringPair, Transition, col, icon, row, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Working,
    Ready,
    Failed,
    Offline,
}

pub(super) fn presence() -> SpringPair {
    SpringPair::new(Spring::new(0.14, 0.0), Spring::new(0.10, 0.0))
}

pub(super) fn status(key: &str, label: &str, phase: Phase, theme: &ResolvedTheme) -> El {
    let tone = match phase {
        Phase::Working => theme.colors.accent,
        Phase::Ready => theme.kit.c.success.icon,
        Phase::Failed => theme.colors.danger,
        Phase::Offline => theme.colors.muted,
    };
    let background = tone.alpha(0.08);
    let symbol = match phase {
        Phase::Working => {
            crate::effects::loading(tone, theme.colors.muted, background).size(18.0, 18.0)
        }
        Phase::Ready => icon(theme.kit.glyph.check_small, 14.0).color(tone),
        Phase::Failed => icon(theme.kit.glyph.close, 13.0).color(tone),
        Phase::Offline => text("–").font(theme.type_.body).color(tone),
    };
    row()
        .key(key)
        .role("status")
        .label(label)
        .help(label)
        .h(24.0)
        .max_w(260.0)
        .min_w(0.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(12.0)
        .fill(background)
        .motion(theme.kit.motion.control)
        .transition(Transition::opacity().springs(presence()))
        .child(
            col()
                .key(format!("{key}-symbol"))
                .size(18.0, 18.0)
                .center()
                .child_exit(Transition::none())
                .child(
                    symbol
                        .key(format!("{key}-symbol-{phase:?}"))
                        .transition(Transition::opacity().springs(presence())),
                ),
        )
        .child(
            col().min_w(0.0).child_exit(Transition::none()).child(
                text(label)
                    .key(format!("{key}-label-{phase:?}"))
                    .font(theme.type_.caption_medium)
                    .color(theme.colors.text)
                    .truncate()
                    .transition(Transition::opacity().springs(presence())),
            ),
        )
}
