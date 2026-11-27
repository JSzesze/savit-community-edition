//! The app's compact, smooth configuration of the local Rune segmented picker.
use crate::{
    State,
    segmented::{Segmented, SegmentedMaterial},
    theme::ResolvedTheme,
};
use rune::{El, Spring, Tx};

pub(super) fn build(
    key: &str,
    label: &str,
    labels: &[&str],
    selected: Option<usize>,
    theme: &ResolvedTheme,
    on_pick: impl Fn(&mut State, usize, &mut Tx) + 'static,
) -> El {
    Segmented::new_tx(
        key,
        labels.iter().copied(),
        selected.unwrap_or(0),
        move |state, index, tx| {
            on_pick(state, index, tx);
            if tx.by_keys() {
                tx.instant();
            } else {
                tx.animated();
            }
        },
    )
    .spring(Spring::new(0.4, 0.0))
    .material(SegmentedMaterial::Solid)
    .dark(theme.kit.dark)
    .accent(theme.colors.accent)
    .segment_width((super::popover_form::BODY_WIDTH - 6.0) / labels.len().max(1) as f32)
    .a11y_label(label)
    .build()
}
