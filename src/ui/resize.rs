//! Accessible dividers backed by Rune Kit PaneState; direct drags never animate.
use crate::{State, theme::ResolvedTheme};
use rune::{Color, Cursor, El, Phase, el};

pub(super) fn grip(state: &State, theme: &ResolvedTheme) -> El {
    let model = &state.shell.sources;
    let straight_edge = theme.surface.radius;
    el().key("sources-grip")
        .role("separator")
        .label("Resize sources")
        .range_value(
            model.width() as f64,
            model.min_width() as f64,
            model.max_width() as f64,
        )
        .range_step(8.0)
        .cursor(Cursor::ResizeColumn)
        .w(6.0)
        .pin(None, Some(straight_edge), Some(0.0), Some(straight_edge))
        .raise()
        .fill(Color::TRANSPARENT)
        .hover(theme.colors.border)
        .transition(rune::Transition::none())
        .on_drag(|s: &mut State, drag, tx| {
            tx.instant();
            match drag.phase {
                Phase::Down => {
                    s.appearance.begin_layout_change();
                    s.shell.dragging = Some(s.shell.sources.width());
                }
                Phase::Move => {
                    if let Some(start) = s.shell.dragging {
                        let max = s.shell.max_sources_width(s.navigation_width());
                        s.shell.sources.set_width((start + drag.dx).min(max));
                    }
                }
                Phase::Up => {
                    if let Some(start) = s.shell.dragging.take()
                        && drag.cancelled()
                    {
                        s.shell.sources.set_width(start);
                    }
                    s.save_layout();
                }
            }
        })
        .on_double_press(|s: &mut State| {
            s.shell.sources.reset_width();
            s.save_layout();
        })
        .on_step(|s: &mut State, steps, tx| {
            tx.instant();
            let p = &mut s.shell.sources;
            p.set_width(p.width() + steps as f32 * 8.0);
            s.save_layout();
        })
}
