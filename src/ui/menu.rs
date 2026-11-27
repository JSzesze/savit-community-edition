//! Shared menu styling on Rune Kit's navigation, modal and anchoring primitives.
use crate::{State, menus::DocumentAction, theme::ResolvedTheme};
use rune::{El, el};
use rune_kit::{Kit, Menu, MenuItem};

pub(super) fn kit(theme: &ResolvedTheme) -> Kit {
    let mut kit = theme.kit.clone();
    kit.ty.text_small_medium = theme.type_.body;
    kit
}

pub(super) fn document(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    let Some(context) = &state.document_menu else {
        return;
    };
    if state.page != crate::state::Page::Library || state.capture.open {
        return;
    }
    let Some(document) = state
        .library
        .visible_documents()
        .find(|d| d.id == context.id && state.matches_search(d))
    else {
        return;
    };
    let link = crate::menus::source_url(document).is_some();
    let kit = kit(theme);
    if state.library.trash {
        let id = context.id.clone();
        let _ = Menu::new("document-actions")
            .standard()
            .min_width(200.0)
            .at(context.point.x, context.point.y)
            .open(true)
            .item(
                MenuItem::new("Restore")
                    .disabled(state.deletion.pending.contains_key(&id))
                    .on_select_tx(move |s: &mut State, tx| s.change_trash(&id, false, tx)),
            )
            .on_close(|s: &mut State| s.document_menu = None)
            .build(&kit, overlays);
        return;
    }
    let item = |label: &str, glyph: &'static rune::Icon, action: DocumentAction, enabled: bool| {
        let id = context.id.clone();
        MenuItem::new(label)
            .icon(glyph)
            .disabled(!enabled)
            .on_select_tx(move |s: &mut State, tx| action.run(s, &id, tx))
    };
    // The original row/card remains in its existing tree; the menu gets a point
    // anchor at the root, so virtual gallery rows and list geometry stay stable.
    let menu = Menu::new("document-actions")
        .standard()
        .min_width(224.0)
        .at(context.point.x, context.point.y)
        .open(true)
        .item(item(
            "Open in reader",
            &super::icons::ARTICLE,
            DocumentAction::Read,
            true,
        ))
        .item(item(
            "Open original",
            &super::icons::EXTERNAL,
            DocumentAction::Original,
            state.can_open_original(&context.id),
        ))
        .separator()
        .item(item(
            "Copy link",
            &super::icons::LINK,
            DocumentAction::CopyLink,
            link,
        ))
        .item(item(
            "Copy title",
            &super::icons::COPY,
            DocumentAction::CopyTitle,
            true,
        ))
        .separator()
        .item({
            let id = context.id.clone();
            MenuItem::new("Move to Trash")
                .icon(&super::icons::TRASH)
                .danger(true)
                .disabled(state.info.busy.is_some() || state.deletion.pending.contains_key(&id)
                    || state.local_recording_in_progress(&id))
                .on_select_tx(move |s: &mut State, tx| s.change_trash(&id, true, tx))
        });
    let _ = menu
        .on_close(|s: &mut State| s.document_menu = None)
        .build(&kit, overlays);
    if let Some(surface) = overlays.last_mut() {
        *surface = std::mem::replace(surface, el())
            .label("Document actions")
            .focus_return(&context.origin);
    }
}
