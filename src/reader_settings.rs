//! Saved reading typography, independent of the app's chrome and account data.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    #[default]
    Standard,
    Large,
    ExtraLarge,
}
impl TextSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Standard, Self::Large, Self::ExtraLarge];
    pub fn points(self) -> f32 {
        match self {
            Self::Small => 15.0,
            Self::Standard => 17.0,
            Self::Large => 19.0,
            Self::ExtraLarge => 22.0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "15",
            Self::Standard => "17",
            Self::Large => "19",
            Self::ExtraLarge => "22",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineSpacing {
    Compact,
    #[default]
    Comfortable,
    Roomy,
}
impl LineSpacing {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Comfortable, Self::Roomy];
    pub fn factor(self) -> f32 {
        match self {
            Self::Compact => 1.5,
            Self::Comfortable => 28.0 / TextSize::Standard.points(),
            Self::Roomy => 2.0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Default",
            Self::Roomy => "Roomy",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingWidth {
    Narrow,
    #[default]
    Standard,
    Wide,
}
impl ReadingWidth {
    pub const ALL: [Self; 3] = [Self::Narrow, Self::Standard, Self::Wide];
    pub fn points(self) -> f32 {
        match self {
            Self::Narrow => 520.0,
            Self::Standard => 560.0,
            Self::Wide => 760.0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Narrow => "Narrow",
            Self::Standard => "Default",
            Self::Wide => "Wide",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReaderSettings {
    pub text_size: TextSize,
    pub line_spacing: LineSpacing,
    pub width: ReadingWidth,
}
