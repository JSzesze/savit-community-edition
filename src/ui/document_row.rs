use crate::{State, client::Document, theme::ResolvedTheme};
use rune::{El, Transition, col, el, icon, row, text};

fn detail(state: &State, document: &Document) -> Option<String> {
    if let Some(import) = state.capture.imports.get(&document.id) {
        let label = match import.stage.as_str() {
            "cancelled" => Some("Extraction cancelled"),
            "unavailable" => Some("Updates unavailable"),
            _ if import.error.is_some() => Some("Extraction failed"),
            "failed" => Some("Extraction failed"),
            "queued" => Some("Waiting to extract…"),
            "uploading" => Some("Uploading…"),
            "cleaning" => Some("Finishing extraction…"),
            "completed" => None,
            _ => Some("Extracting…"),
        };
        if let Some(label) = label {
            return Some(label.into());
        }
    }
    document
        .source_url
        .as_deref()
        .and_then(super::source::http_host)
}

pub(super) fn detailed_height(theme: &ResolvedTheme) -> f32 {
    2.0 * theme.space.row_pad
        + (theme.type_.row_title.line_px() + theme.space.row_gap + theme.type_.caption.line_px()).max(20.0)
}

pub(super) fn height(state: &State, document: &Document, theme: &ResolvedTheme) -> f32 {
    // Imports reserve their metadata line through completion, including local
    // files without a host, so terminal receipts never shift adjacent rows.
    let detail =
        state.capture.imports.contains_key(&document.id) || detail(state, document).is_some();
    let text = theme.type_.row_title.line_px()
        + if detail {
            theme.space.row_gap + theme.type_.caption.line_px()
        } else {
            0.0
        };
    2.0 * theme.space.row_pad + text.max(20.0)
}

pub(super) fn build(state: &State, document: &Document, theme: &ResolvedTheme) -> El {
    let title = super::source::display_title(state, document);
    let document_type = document.document_type();
    let selected = state.reader.selected.as_ref() == Some(&document.id);
    let loading = state
        .capture
        .imports
        .get(&document.id)
        .is_some_and(crate::capture::Import::loading);
    let image = state
        .site_icon_key(document, theme.colors.page.r < 0.2)
        .and_then(|key| state.images.as_ref()?.get_snapshot(&key).image);
    let identity = if loading {
        el().key("processing-logo-icon")
            .size(20.0, 20.0)
            .inert()
            .child(
                crate::effects::loading(
                    theme.colors.accent,
                    theme.colors.muted,
                    if selected {
                        super::states::sidebar_selection(theme)
                    } else {
                        theme.colors.reader_bg
                    },
                )
                .absolute(-6.0, -6.0),
            )
    } else if let Some(image) = image {
        el().key("site-icon")
            .size(20.0, 20.0)
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
            .radius(4.0)
            .a11y_hidden()
            .inert()
    } else {
        el().key("source-icon")
            .size(20.0, 20.0)
            .center()
            .child(
                icon(super::icons::source(document_type), 17.0)
                    .color(theme.colors.muted)
                    .a11y_hidden(),
            )
            .inert()
    };
    let id = document.id.clone();
    let menu_id = id.clone();
    let keyboard_id = id.clone();
    let import = state.capture.imports.get(&document.id);
    let detail = detail(state, document);
    let failed = import.is_some_and(|import| {
        import.stage == "failed"
            || (import.error.is_some()
                && !matches!(import.stage.as_str(), "cancelled" | "unavailable"))
    });
    let metadata = (import.is_some() || detail.is_some()).then(|| {
        let stage = import
            .map(|import| import.stage.as_str())
            .unwrap_or("source");
        el().key(format!("doc-detail-slot-{}", document.id))
            .w_full()
            .h(theme.type_.caption.line_px())
            .min_w(0.0)
            .children(detail.map(|detail| {
                text(detail)
                    .key(format!("doc-detail-{}-{stage}-{}", document.id, failed))
                    .absolute(0.0, 0.0)
                    .w_full()
                    .min_w(0.0)
                    .font(theme.type_.caption)
                    .color(if failed {
                        theme.colors.danger
                    } else {
                        theme.colors.muted
                    })
                    .truncate()
                    .transition(Transition::opacity().springs(super::processing::presence()))
            }))
    });
    let help = import
        .and_then(|import| import.error.as_deref())
        .map(|error| format!("{title}\n{error}"))
        .unwrap_or_else(|| format!("{title}\n{}", super::source::metadata(document, document_type)));
    super::states::sidebar_item(row(), selected, theme)
        .hover_held(
            state
                .document_menu
                .as_ref()
                .is_some_and(|menu| menu.id == document.id),
        )
        .key(format!("doc-{}", document.id))
        .w_full()
        .h(height(state, document, theme))
        .padding(theme.space.row_pad)
        .gap(theme.space.md)
        .center_y()
        .radius(theme.radius.md)
        .role("listitem")
        .label(title)
        .help(help)
        .focus_selected(selected)
        .focusable(true)
        .on_secondary_press(move |s: &mut State, point, tx| {
            s.open_document_menu(menu_id.clone(), format!("doc-{menu_id}"), point, tx);
        })
        .on_key(move |s: &mut State, event, tx| s.list_document_key(&keyboard_id, event, tx))
        .on_press_tx(move |state: &mut State, tx| {
            tx.instant();
            state.reading.user_changed = true;
            state.select(id.clone());
            state.restore_reading(tx);
            // Accessibility activation goes through on_press without the
            // pointer's focus transfer. Every row activation owns list focus.
            tx.focus(format!("doc-{id}"), tx.by_keys());
        })
        .child(
            el().key(format!("doc-identity-slot-{}", document.id))
                .size(20.0, 20.0)
                // Terminal receipts remove the live shader immediately. Only
                // the replacement identity fades in; no retired spinner ticks.
                .child_exit(Transition::none())
                .child(
                    identity
                        .transition(Transition::opacity().springs(super::processing::presence())),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme.space.row_gap)
                .child(
                    text(title)
                        .key(format!("doc-title-{}", document.id))
                        .font(theme.type_.row_title)
                        .color(theme.colors.text)
                        .truncate(),
                )
                .children(metadata),
        )
}
