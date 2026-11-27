//! Searchable multi-select stays open while tags update the document chips.
use super::popover_form as form;
use crate::{State, info::Change, theme::ResolvedTheme};
use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{ButtonVariant, ControlSize, Placement, Popover};

/// The same selected-tag controls live in Info when closed and inside the
/// selector while open. There is only one interactive chip for each tag.
pub(super) fn chips(state: &State, theme: &ResolvedTheme, width: f32) -> El {
    let kit = form::kit(theme);
    let mut chips = row()
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .gap(6.0)
        .key("info-tag-chips");
    let Some(document) = state.info_document() else {
        return chips;
    };
    for (index, tag) in document.tags.iter().enumerate() {
        let value = tag.clone();
        chips = chips.child(
            form::button(tag)
                .control_size(ControlSize::Regular)
                .label_with(move |font, ink| {
                    row()
                        .min_w(0.0)
                        .center_y()
                        .gap(6.0)
                        .child(
                            text(&value)
                                .font(font)
                                .color(ink)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(text("×").font(font).color(ink))
                })
                .disabled(state.info.busy.is_some() || state.info.title_dirty)
                .on_press_tx({
                    let value = tag.clone();
                    move |s: &mut State, tx| {
                        let Some(document) = s.info_document() else {
                            return;
                        };
                        let tags = document
                            .tags
                            .iter()
                            .filter(|tag| **tag != value)
                            .cloned()
                            .collect();
                        s.save_info(Change::Tags(tags), tx);
                    }
                })
                .build(&kit)
                .preserve_focus_on_press(state.info.tag_open)
                .max_w(width)
                .min_w(0.0)
                .label(format!("Remove tag {tag}"))
                .help(format!("Remove {tag}"))
                .key(format!("info-tag-{index}")),
        );
    }
    chips
}

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) -> El {
    let kit = form::kit(theme);
    let busy = state.info.busy.is_some();
    let choices = state.info_tag_choices();
    let mut rows = col()
        .w_full()
        .min_w(0.0)
        .role("menu")
        .label("Tags")
        .focus_group();
    for (index, choice) in choices.iter().enumerate() {
        let label = if choice.create {
            format!("Create “{}”", choice.name)
        } else {
            choice.name.clone()
        };
        // Match Rune Kit's combobox rows: a quiet highlight and a trailing check.
        let option = row()
            .role("menuitemcheckbox")
            .label(&label)
            .checked(choice.selected)
            .focusable(true)
            .preserve_focus_on_press(true)
            .disabled(busy)
            .on_press_tx(move |s: &mut State, tx| s.choose_info_tag(index, tx))
            .w_full()
            .min_w(0.0)
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(theme.radius.md)
            .fill(if index == state.info.tag_active {
                kit.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(kit.c.hover)
            .on_hover(move |s: &mut State| s.info.tag_active = index)
            .child(
                text(label)
                    .font(kit.ty.ui_compact)
                    .color(kit.c.text_base)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                icon(kit.glyph.check_small, 14.0)
                    .color(kit.c.icon_base)
                    .opacity(if choice.selected { 1.0 } else { 0.0 })
                    .a11y_hidden(),
            )
            .key(format!("info-tag-option-{index}"));
        rows = rows.child(option);
    }
    let selected_count = state
        .info_document()
        .map_or(0, |document| document.tags.len());
    // Reserve two rows from first paint. Selection adds chips inside this fixed
    // viewport, so the search, options and Add anchor never move as tags wrap.
    let selected = col()
        .key("info-tag-selection")
        .role("group")
        .label("Selected tags")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text("Selected tags")
                        .font(kit.ty.small_medium)
                        .color(kit.c.text_muted),
                )
                .child(
                    text(selected_count.to_string())
                        .key("info-tag-selected-count")
                        .font(kit.ty.small)
                        .color(kit.c.text_muted),
                ),
        )
        .child(
            col()
                .key("info-tag-selected-scroll")
                .w_full()
                .min_h(0.0)
                .h(64.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(if selected_count > 0 {
                    chips(state, theme, 272.0)
                } else {
                    text("Choose tags below. Selections save immediately.")
                        .key("info-tag-selection-empty")
                        .font(kit.ty.ui)
                        .color(kit.c.text_muted)
                        .wrap()
                }),
        );
    let mut body = col()
        .w(272.0)
        .min_w(0.0)
        .gap(6.0)
        .child(selected)
        .child(form::divider(theme))
        .child(
            form::input(&state.info.tag)
                .plain()
                .leading_icon(kit.glyph.search)
                .label("Find or create tags")
                .placeholder("Find or create a tag…")
                .on_edit(|s: &mut State| &mut s.info.tag)
                .on_change(|s: &mut State, tx| {
                    s.info.tag_active = 0;
                    s.info.error = None;
                    tx.instant();
                })
                .on_key(State::info_tag_key)
                .build(&kit)
                .key("info-tag-search")
                .autofocus(),
        )
        .child(form::divider(theme));
    if choices.is_empty() {
        body = body.child(
            text(if state.info.tag_loading {
                "Loading tags…"
            } else {
                "Type a name to create a tag."
            })
            .font(kit.ty.ui)
            .color(kit.c.text_muted)
            .padding(8.0)
            .wrap(),
        );
    } else {
        body = body.child(
            col()
                .key("info-tag-results")
                .w_full()
                .min_h(0.0)
                .h((choices.len() as f32 * 28.0).min(196.0))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows),
        );
    }
    if let Some(error) = &state.info.tag_error {
        body = body
            .child(
                text(error)
                    .font(kit.ty.small)
                    .color(kit.c.text_muted)
                    .wrap(),
            )
            .child(
                form::button("Retry")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(State::load_info_tags)
                    .build(&kit)
                    .key("info-tags-retry"),
            );
    }
    if let Some(error) = &state.info.error {
        body = body.child(
            text(error)
                .font(kit.ty.small)
                .color(theme.colors.danger)
                .wrap()
                .key("info-tag-error"),
        );
    }
    let trigger = form::button("Add")
        .control_size(ControlSize::Regular)
        .variant(ButtonVariant::Outline)
        .icon(&super::icons::ADD)
        .disabled(state.info.title_dirty)
        .on_press_tx(State::toggle_info_tags)
        .build(&kit)
        .role("combobox")
        .label("Add tags")
        .expanded(state.info.tag_open)
        .key("info-tag-add");
    let trigger = Popover::new("info-tags")
        .label("Choose tags")
        .trigger(trigger)
        .padding(8.0)
        .child(body)
        .open(state.info.tag_open)
        .placement(Placement::BottomEnd)
        .on_close(|s: &mut State| s.info.tag_open = false)
        .build(&kit, overlays);
    if state.info.tag_open
        && let Some(surface) = overlays.last_mut()
    {
        *surface = std::mem::replace(surface, el())
            .key("info-tags-surface")
            .modal_tx(true, |s: &mut State, tx| {
                s.info.tag_open = false;
                tx.focus("info-tag-add", tx.by_keys());
                // Escape returns the chips to Info immediately. Retaining a
                // fading modal here would block their next native activation.
                if tx.by_keys() {
                    tx.instant();
                }
            })
            .focus_return("info-tag-add");
    }
    trigger
}
