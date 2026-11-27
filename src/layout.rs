//! Device layout preferences and Rune Kit pane state for the three-column shell.
use rune_kit::PaneState;
use serde::{Deserialize, Serialize};

pub(crate) const NAVIGATION_WIDTH: f32 = 56.0;
pub(crate) const COLLECTION_NAVIGATION_WIDTH: f32 = 184.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryView {
    List,
    #[default]
    Gallery,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayoutSettings {
    // Keep reading saved rail widths so existing layouts still load.
    pub navigation_width: f32,
    pub sources_width: f32,
    pub navigation_collapsed: Option<bool>,
    pub sources_visible: bool,
    pub library_view: LibraryView,
    pub gallery_dither: bool,
}
impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            navigation_width: 184.0,
            sources_width: 286.0,
            navigation_collapsed: None,
            sources_visible: true,
            library_view: LibraryView::default(),
            gallery_dither: false,
        }
    }
}
impl LayoutSettings {
    pub fn valid(self) -> bool {
        self.navigation_width.is_finite()
            && (160.0..=280.0).contains(&self.navigation_width)
            && self.sources_width.is_finite()
            && (220.0..=420.0).contains(&self.sources_width)
    }
}

pub(crate) struct ShellState {
    pub sources: PaneState,
    pub navigation_collapsed: Option<bool>,
    pub width: f32,
    pub height: f32,
    pub dragging: Option<f32>,
    pub frame_registered: bool,
    pub library_view: LibraryView,
    pub gallery_dither: bool,
}
impl Default for ShellState {
    fn default() -> Self {
        let mut state = Self {
            sources: PaneState::new(286.0).range(220.0, 420.0),
            navigation_collapsed: None,
            width: 1120.0,
            height: 760.0,
            dragging: None,
            frame_registered: false,
            library_view: LibraryView::default(),
            gallery_dither: false,
        };
        state.restore(LayoutSettings::default());
        state
    }
}
impl ShellState {
    pub fn restore(&mut self, settings: LayoutSettings) {
        self.navigation_collapsed = settings.navigation_collapsed;
        self.sources.set_width(settings.sources_width);
        self.sources.set_open(settings.sources_visible);
        self.library_view = settings.library_view;
        self.gallery_dither = settings.gallery_dither;
    }
    pub fn settings(&self) -> LayoutSettings {
        LayoutSettings {
            navigation_collapsed: self.navigation_collapsed,
            sources_width: self.sources.width(),
            sources_visible: self.sources.is_open(),
            library_view: self.library_view,
            gallery_dither: self.gallery_dither,
            ..LayoutSettings::default()
        }
    }
    pub fn max_sources_width(&self, navigation_width: f32) -> f32 {
        (self.width - navigation_width - 340.0)
            .clamp(self.sources.min_width(), self.sources.max_width())
    }
    pub fn sources_width(&self, navigation_width: f32) -> f32 {
        self.sources.width().min(self.max_sources_width(navigation_width))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_layout_is_bounded_and_preserves_a_readable_narrow_window() {
        assert!(
            !LayoutSettings {
                sources_width: f32::NAN,
                ..Default::default()
            }
            .valid()
        );
        let mut shell = ShellState::default();
        shell.restore(LayoutSettings {
            navigation_width: 280.0,
            navigation_collapsed: Some(false),
            sources_width: 420.0,
            ..Default::default()
        });
        shell.width = 780.0;
        assert_eq!(shell.sources_width(NAVIGATION_WIDTH), 384.0);
        shell.sources.set_open(false);
        assert_eq!(shell.sources_width(NAVIGATION_WIDTH), 384.0);
    }
}
