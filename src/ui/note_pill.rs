//! A floating note editor. Callers supply context, editing behavior, and actions;
//! the surface has no knowledge of meetings or note persistence.
use crate::theme::ResolvedTheme;
use rune::{El, col, row};

pub(super) const DOCK_INSET: f32 = 16.0;

pub(super) fn build(
    context: El,
    editor: El,
    action: El,
    feedback: Option<El>,
    theme: &ResolvedTheme,
) -> El {
    col()
        .key("document-note-pill")
        .role("group")
        .label("Note composer")
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(10.0)
        .gap(4.0)
        .radius(24.0)
        .fill(theme.surface.overlay)
        .border(0.5, theme.surface.border)
        .shadow(4.0, 18.0, theme.surface.shadow)
        .child(context)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .min_h(28.0)
                .center_y()
                .gap(8.0)
                .child(editor.w(0.0).grow(1.0).min_w(0.0))
                .child(action),
        )
        .children(feedback)
}
