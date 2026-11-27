use crate::{State, theme::ResolvedTheme};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox};

pub(super) fn build(state: &State, document: &str, theme: &ResolvedTheme) -> Option<El> {
    let entry = state.originals.entries.get(document)?;
    let cached = entry.snapshot.local_path.is_some();
    let status = if entry.busy {
        if entry.received > 0 {
            if let Some(total) = entry.total {
                format!("Downloading {} of {}", size(entry.received), size(total))
            } else {
                format!("Downloading {}", size(entry.received))
            }
        } else if cached {
            "Updating offline preference…".into()
        } else {
            "Preparing original…".into()
        }
    } else if let Some(error) = &entry.error {
        error.clone()
    } else if cached {
        "Available offline".into()
    } else if state.is_local_library() {
        "Original file unavailable".into()
    } else if entry.snapshot.pinned && state.sync.offline {
        "Will download when connected".into()
    } else if let Some(bytes) = entry.snapshot.file.size {
        format!("{} · Download on open", size(bytes))
    } else {
        "Download on open".into()
    };
    let open_id = document.to_owned();
    let pin_id = document.to_owned();
    let body = col()
        .key("original-file")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(
            text("Original file")
                .font(theme.type_.small)
                .color(theme.colors.muted),
        )
        .child(
            text(&entry.snapshot.file.file_name)
                .key("original-filename")
                .font(theme.type_.body)
                .color(theme.colors.text)
                .truncate()
                .help(&entry.snapshot.file.file_name),
        )
        .child(
            text(status)
                .key("original-status")
                .role("status")
                .font(theme.type_.small)
                .color(if entry.error.is_some() {
                    theme.colors.danger
                } else {
                    theme.colors.muted
                })
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .children((!state.is_local_library()).then(|| {
                    Checkbox::new(entry.snapshot.pinned)
                        .label("Keep offline")
                        .disabled(state.library.trash)
                        .on_toggle_tx(move |s: &mut State, tx| {
                            if let Some(entry) = s.originals.entries.get(&pin_id) {
                                s.request_original(
                                    pin_id.clone(),
                                    false,
                                    Some(!entry.snapshot.pinned),
                                    tx,
                                );
                            }
                        })
                        .build(&theme.kit)
                        .key("original-pin")
                }))
                .child(rune::el().grow(1.0))
                .child(
                    Button::new(if entry.error.is_some() && !cached {
                        "Try again"
                    } else {
                        "Open file"
                    })
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(entry.busy || (state.sync.offline && !cached) || state.library.trash)
                    .on_press_tx(move |s: &mut State, tx| {
                        s.request_original(open_id.clone(), true, None, tx)
                    })
                    .build(&theme.kit)
                    .key("original-open"),
                ),
        );
    Some(body)
}
fn size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}
