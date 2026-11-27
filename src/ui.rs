//! Reader components share one resolved theme and prepare sources outside rendering.
mod ai;
mod annotation_margin;
mod annotations;
mod appearance;
mod attached_note;
mod capture;
mod deletion;
mod document_content;
#[cfg(test)]
mod document_content_tests;
mod document_row;
mod gallery;
mod gallery_collections;
pub(crate) mod gallery_drag;
pub(crate) mod gallery_grouping;
mod gallery_header;
mod gallery_preview;
mod highlight_excerpt;
mod icons;
mod info;
mod info_tags;
mod import_feedback;
pub(crate) mod import_feedback_fixture;
mod meeting;
mod meeting_attached_notes;
mod meeting_cards;
mod meeting_credits;
#[cfg(test)]
mod meeting_tests;
mod menu;
mod navigation;
mod note_pill;
mod organization;
#[cfg(test)]
mod organization_tests;
mod original_file;
mod overview;
mod passage_lens;
pub(crate) mod playground;
mod popover_form;
mod processing;
mod reader;
pub(crate) mod reader_find;
pub(crate) mod reader_minimap;
#[cfg(test)]
mod reader_minimap_tests;
mod reading_controls;
mod recorder_card;
mod recorder_scope;
mod recorder_timeline;
mod related;
mod resize;
mod search_palette;
#[cfg(test)]
mod search_palette_tests;
mod segmented_picker;
#[cfg(test)]
mod segmented_picker_tests;
mod selection_lens;
mod settings;
mod shell;
mod sidebar;
mod source;
mod source_excerpt;
mod source_list;
#[cfg(test)]
mod source_list_tests;
mod states;
pub(crate) mod surfaces;
mod unfurl;
mod workspace_picker;
mod x_bookmarks;
mod x_content;
#[cfg(target_os = "macos")]
mod youtube;

use crate::{State, theme::ResolvedTheme};
use rune::{Cx, El};
pub(crate) use source::http_host;
pub(crate) use source::{PreparedSource, prepare_source_mapped};
pub(crate) use source_list::SourceListCache;

pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    state.meeting.recorder_motion.mounted.set(false);
    let theme = ResolvedTheme::get(state.appearance.settings, cx.system_dark());
    cx.foreground(theme.colors.text);
    cx.focus_ring(2.0, 2.0, theme.colors.focus);
    let root = shell::build(state, theme, cx)
        .hover_motion_within(rune::Spring::new(0.16, 0.0), rune::Spring::new(0.20, 0.0))
        .on_paste_content(State::paste_content);
    if state.can_import_files() {
        root
            .on_drop_files(State::drop_files)
            .on_drop_hover(|s: &mut State, over, _| s.files.over = over)
            .on_drop_urls(State::drop_links)
    } else {
        root
    }
}

#[cfg(test)]
mod gallery_tests;
#[cfg(test)]
mod interaction_tests;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod related_tests;

#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod info_tests;

#[cfg(test)]
mod annotation_tests;

#[cfg(test)]
mod annotation_margin_tests;

#[cfg(test)]
mod overview_tests;

#[cfg(test)]
mod selection_regression_tests;

#[cfg(test)]
mod attached_flow_tests;

#[cfg(test)]
mod notebook_attachment_tests;

#[cfg(test)]
mod annotation_motion_tests;

#[cfg(test)]
mod capture_polish_tests;
#[cfg(test)]
mod control_system_tests;
#[cfg(test)]
mod notebook_motion_tests;
#[cfg(test)]
mod overview_motion_tests;
#[cfg(test)]
mod processing_motion_tests;
#[cfg(test)]
mod reader_alignment_tests;
#[cfg(test)]
mod reader_continuity_tests;
