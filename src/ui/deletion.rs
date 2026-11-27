use crate::{State, theme::ResolvedTheme};
use rune::{El, row};
use rune_kit::{Button, ControlSize, Toast, ToastRegion};

pub(super) fn build(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    if state.deletion.notices.is_empty() && state.x_bookmark_refresh_notice.is_none() {
        return;
    }
    let kit = super::popover_form::kit(theme);
    let mut region = ToastRegion::new();
    for notice in state.deletion.notices.iter().rev().take(3).rev() {
        let id = notice.id.clone();
        let busy = state.deletion.pending.contains_key(&id);
        let undoing = state
            .deletion
            .pending
            .get(&id)
            .is_some_and(|p| !p.trashed || p.undo_requested);
        let title = if notice.error.is_some() {
            if notice.trashed {
                "Couldn’t move to Trash"
            } else {
                "Couldn’t restore source"
            }
        } else if undoing || !notice.trashed {
            "Restoring source…"
        } else if busy && state.is_local_library() {
            "Moving to Trash…"
        } else {
            "Moved to Trash"
        };
        let toast = Toast::new(format!("trash-notice-{id}"), title)
            .description(notice.error.as_deref().unwrap_or(&notice.title))
            .on_close({
                let id = id.clone();
                move |s: &mut State| s.deletion.notices.retain(|n| n.id != id)
            });
        let hover_id = id.clone();
        let mut toast = toast
            .build(&kit)
            .on_hover_change(move |s: &mut State, inside, tx| {
                if let Some(notice) = s.deletion.notices.iter_mut().find(|n| n.id == hover_id) {
                    notice.hovered = inside;
                }
                s.poll_trash_notices(std::time::Instant::now(), tx);
            });
        if notice.error.is_some() && !busy {
            let trashed = notice.trashed;
            let key = format!("trash-retry-{id}");
            toast = toast.child(
                row().pl(28.0).child(
                    Button::new("Retry")
                        .control_size(ControlSize::Regular)
                        .on_press_tx(move |s: &mut State, tx| s.change_trash(&id, trashed, tx))
                        .build(&kit)
                        .key(key),
                ),
            );
        } else if notice.trashed && !undoing {
            let key = format!("trash-undo-{id}");
            toast = toast.child(
                row().pl(28.0).child(
                    Button::new("Undo")
                        .control_size(ControlSize::Regular)
                        .on_press_tx(move |s: &mut State, tx| s.undo_trash(&id, tx))
                        .build(&kit)
                        .key(key),
                ),
            );
        }
        region = region.toast(toast);
    }
    if let Some((message, _)) = &state.x_bookmark_refresh_notice {
        region = region.toast(
            Toast::new("x-bookmark-refresh-notice", "Refresh X Bookmarks")
                .description(message)
                .on_close(|state: &mut State| state.x_bookmark_refresh_notice = None)
                .build(&kit),
        );
    }
    overlays.push(region.build(&kit));
}
