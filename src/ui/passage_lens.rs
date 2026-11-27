//! One native surface changes modes without discarding its presented geometry.
use crate::{
    State,
    ai::AiView,
    theme::{Appearance, ResolvedTheme, ThemeSettings},
};
use rune::{Align, Cx, El, ScrollSpec, Side, Spring, SpringPair, Transition, col, el};

pub(super) fn presence() -> SpringPair {
    SpringPair::new(Spring::new(0.14, 0.0), Spring::new(0.10, 0.0))
}

fn source_visible(state: &State) -> bool {
    state.ai.view == AiView::Source
        && !state.ai.show_cleaned
        && !state.library.trash
        && state.page == crate::state::Page::Library
        && !state.is_gallery()
}

pub(super) fn overlay(
    state: &State,
    _theme: &ResolvedTheme,
    cx: &Cx<State>,
    overlays: &mut Vec<El>,
) {
    let editing = state.annotations.attached_open;
    if !source_visible(state)
        || state.capture.open
        || state.info.open
        || (!editing
            && (state.annotations.selection_dragging
                || (state.annotations.selection.is_none()
                    && state.annotations.lens_highlight.is_none())))
    {
        return;
    }
    let Some(document) = &state.reader.selected else {
        return;
    };
    let Some([vx, vy, vw, vh]) = cx.window_layout(&format!("source-scroll-{document}")) else {
        return;
    };
    let key = if editing {
        if state.annotations.pending_note.is_some() {
            Some("pending-note-anchor".to_owned())
        } else {
            state
                .annotations
                .selected
                .as_ref()
                .map(|id| format!("annotation-{id}"))
        }
    } else {
        state
            .annotations
            .lens_highlight
            .as_ref()
            .map(|id| format!("annotation-{id}"))
    };
    let rect = key
        .as_deref()
        .and_then(|key| cx.window_layout(key))
        .or_else(|| {
            if editing {
                return None;
            }
            // A common union keeps the anchor stable when native selection becomes
            // a saved/pending highlight, including wrapped passages.
            cx.selection_rects().into_iter().reduce(|a, b| {
                let x = a[0].min(b[0]);
                let y = a[1].min(b[1]);
                [
                    x,
                    y,
                    (a[0] + a[2]).max(b[0] + b[2]) - x,
                    (a[1] + a[3]).max(b[1] + b[3]) - y,
                ]
            })
        });
    let cached = state.annotations.lens_anchor.get();
    // Clearing native selection and painting its pending mark share a commit.
    // Reuse the last real trigger for that first frame instead of unmounting.
    let anchor = rect
        .map(|[x, y, w, h]| {
            let center = if h > 36.0 {
                x + 40.0_f32.min(w / 2.0)
            } else {
                x + w / 2.0
            };
            [center, y, 0.0, h]
        })
        .or_else(|| {
            (editing && state.annotations.pending_note.is_some() && cached[3] > 0.0)
                .then_some(cached)
        })
        .or_else(|| {
            if !editing || !state.annotations.open {
                return None;
            }
            let selected = state.annotations.selected.as_ref()?;
            let entry = cx.window_layout(&format!("annotation-card-{selected}"))?;
            Some([
                vx + vw - 24.0,
                entry[1].clamp(vy, vy + vh - 24.0),
                0.0,
                20.0,
            ])
        });
    let Some([x, y, _, h]) = anchor else {
        return;
    };
    if y + h <= vy || y >= vy + vh {
        return;
    }
    let width = (if editing { 300.0_f32 } else { 268.0_f32 }).min(vw - 24.0);
    let top = y.max(vy + 12.0);
    let bottom = (y + h).min(vy + vh - 12.0).max(top);
    let room = (top - vy - 22.0).max(vy + vh - bottom - 22.0);
    let (ay, ah, gap, max_height) = if room >= 80.0 {
        (top, bottom - top, 10.0, room)
    } else {
        (vy + 12.0, 0.0, 0.0, (vh - 24.0).max(80.0))
    };
    let dark = ResolvedTheme::get(
        ThemeSettings {
            appearance: Appearance::Dark,
            ..state.appearance.settings
        },
        true,
    );
    let content = if editing {
        let Some(note) = super::attached_note::selected_card(state, dark) else {
            return;
        };
        col()
            .key("attached-note-popover")
            .role("complementary")
            .label("Attached passage note")
            .w_full()
            .child(note)
    } else {
        super::selection_lens::actions(state, width)
    };
    let radius = if editing { 14.0 } else { 11.0 };
    overlays.push(
        el().key("passage-lens-placement")
            .absolute(x, ay)
            .size(0.0, ah)
            .drawn_rect_into(&state.annotations.lens_anchor)
            .instant_changes()
            .inert(),
    );
    overlays.push(
        col()
            .key("passage-lens")
            .drawn_rect_into(if editing {
                &state.annotations.note_bounds
            } else {
                &state.annotations.actions_bounds
            })
            .anchored("passage-lens-placement", Side::Top, Align::Center, gap)
            .anchor_bounds([vx, vy, vw, vh])
            .w(width)
            .max_h(max_height)
            .radius(radius)
            .fill(dark.colors.surface)
            .border(0.5, dark.colors.border)
            .shadow(5.0, 18.0, dark.kit.c.black.alpha(0.20))
            .motion(dark.kit.motion.overlay)
            .transition(
                Transition::scale_anchor(0.97, rune::Vec2::new(0.5, 1.0)).springs(presence()),
            )
            .keeps_text_selection()
            .child(
                col()
                    .key("passage-lens-content")
                    .w_full()
                    .min_h(0.0)
                    .max_h(max_height)
                    .clip_rounded(radius)
                    // The shell carries the morph. Remove outgoing mode contents
                    // immediately so preview text never doubles over the editor.
                    .child_exit(Transition::none())
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(content.transition(Transition::opacity().springs(presence()))),
            ),
    );
}
