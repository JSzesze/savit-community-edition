//! The desktop's semantic design tokens. Appearance chooses light/dark; a
//! variant chooses a palette. Components share the same cached Rune Kit.

use rune::{Color, Spring, TextStyle};
pub(crate) fn pane_spring() -> Spring {
    Spring::new(0.18, 0.0)
}
use rune_kit::{Kit, MarkdownStyle, PaletteSeed};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVariant {
    #[default]
    Savit,
    Paper,
    Slate,
}

impl ThemeVariant {
    pub const ALL: [Self; 3] = [Self::Savit, Self::Paper, Self::Slate];
    pub fn description(self) -> &'static str {
        match self {
            Self::Savit => "Warm light surfaces and a quiet black dark theme",
            Self::Paper => "Soft paper tones and a warm neutral accent",
            Self::Slate => "Cool neutral surfaces and a blue accent",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Savit => "Savit",
            Self::Paper => "Paper",
            Self::Slate => "Slate",
        }
    }
    fn index(self) -> usize {
        match self {
            Self::Savit => 0,
            Self::Paper => 1,
            Self::Slate => 2,
        }
    }
}

/// Accent overrides are independent of the surface palette and appearance.
/// Each family has an ink suited to light surfaces and one suited to dark ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Default,
    Blue,
    Violet,
    Teal,
    Green,
    Amber,
    Coral,
    Graphite,
}
impl Accent {
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::Blue,
        Self::Violet,
        Self::Teal,
        Self::Green,
        Self::Amber,
        Self::Coral,
        Self::Graphite,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Teal => "Teal",
            Self::Green => "Green",
            Self::Amber => "Amber",
            Self::Coral => "Coral",
            Self::Graphite => "Graphite",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Coral => "coral",
            Self::Graphite => "graphite",
        }
    }
    fn index(self) -> usize {
        Self::ALL.iter().position(|&a| a == self).unwrap()
    }
    pub(crate) fn resolve(self, default: Color, dark: bool) -> Color {
        let pair = match self {
            Self::Default => return default,
            Self::Blue => ["#275ac7", "#6e9fff"],
            Self::Violet => ["#7340bd", "#b88aff"],
            Self::Teal => ["#176b63", "#45d4b8"],
            Self::Green => ["#376547", "#80d66e"],
            Self::Amber => ["#875b06", "#f1b942"],
            Self::Coral => ["#aa423c", "#ff8275"],
            Self::Graphite => ["#555b63", "#c0c6ce"],
        };
        color(pair[usize::from(dark)])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeSettings {
    pub appearance: Appearance,
    pub variant: ThemeVariant,
    pub accent: Accent,
}

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub page: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub accent_soft: Color,
    pub surface: Color,
    pub list_bg: Color,
    pub selected: Color,
    pub hover: Color,
    pub pressed: Color,
    pub border: Color,
    pub danger: Color,
    pub reader_bg: Color,
    pub reader_text: Color,
    pub heading: Color,
    pub code_bg: Color,
    pub focus: Color,
    pub scrim: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Typography {
    pub titlebar: TextStyle,
    pub caption: TextStyle,
    pub caption_medium: TextStyle,
    pub body: TextStyle,
    pub body_large: TextStyle,
    pub label: TextStyle,
    pub section: TextStyle,
    pub page_title: TextStyle,
    pub reader_title: TextStyle,
    pub reader_body: TextStyle,
    pub reader_meta: TextStyle,
    pub error: TextStyle,
    pub small: TextStyle,
    pub pairing_logo: TextStyle,
    pub pairing_title: TextStyle,
    pub pairing_code: TextStyle,
    pub row_title: TextStyle,
    pub empty: TextStyle,
}

#[derive(Clone, Copy, Debug)]
pub struct Spacing {
    pub sm: f32,
    pub md: f32,
    pub reader_x: f32,
    pub reader_top: f32,
    pub reader_bottom: f32,
    pub sidebar_x: f32,
    pub sidebar_heading_top: f32,
    pub row_pad: f32,
    pub row_gap: f32,
    pub list_pad: f32,
    pub list_gap: f32,
    pub panel_gap: f32,
    pub settings_pad: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Radii {
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub card: f32,
}

/// Shared chrome for content cards, inset sections, and floating panels.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceTokens {
    pub panel: Color,
    pub inset: Color,
    pub overlay: Color,
    pub border: Color,
    pub shadow: Color,
    pub radius: f32,
    pub padding: f32,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct LayoutTokens {
    pub titlebar_height: f32,
    pub titlebar_left: f32,
    pub titlebar_right: f32,
    pub settings_width: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct PairingTokens {
    pub width: f32,
    pub padding: f32,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ReaderTokens {
    pub title_gap: f32,
    pub header_gap: f32,
    pub hero_radius: f32,
    pub hero_ratio: f32,
}

pub struct ResolvedTheme {
    pub kit: Kit,
    pub colors: Colors,
    pub type_: Typography,
    pub space: Spacing,
    pub radius: Radii,
    pub surface: SurfaceTokens,
    pub layout: LayoutTokens,
    pub pairing: PairingTokens,
    pub reader: ReaderTokens,
}

// One registry owns the variants and their two appearances. Adding a palette
// here does not create a separate component tree or change appearance handling.
struct PaletteDefinition {
    page: &'static str,
    text: &'static str,
    muted: &'static str,
    accent: &'static str,
    surface: &'static str,
    list_bg: &'static str,
    hover: &'static str,
    pressed: &'static str,
    border: &'static str,
    reader_bg: &'static str,
    reader_text: &'static str,
    heading: &'static str,
    code_bg: &'static str,
}

const PALETTES: [[PaletteDefinition; 2]; 3] = [
    [
        PaletteDefinition {
            page: "#f7f5f0",
            text: "#242827",
            muted: "#596360",
            accent: "#315b49",
            surface: "#ffffff",
            list_bg: "#fcfaf6",
            hover: "#edf0eb",
            pressed: "#e2e7df",
            border: "#d9dcd7",
            reader_bg: "#ffffff",
            reader_text: "#525252",
            heading: "#171717",
            code_bg: "#f5f5f5",
        },
        PaletteDefinition {
            page: "#090909",
            text: "#f3f3f3",
            muted: "#a6a6a6",
            accent: "#d1d1d1",
            surface: "#151515",
            list_bg: "#090909",
            hover: "#202020",
            pressed: "#303030",
            border: "#292929",
            reader_bg: "#191919",
            reader_text: "#bdbdbd",
            heading: "#fafafa",
            code_bg: "#252525",
        },
    ],
    [
        PaletteDefinition {
            page: "#f1ede5",
            text: "#292925",
            muted: "#59564f",
            accent: "#66513e",
            surface: "#ffffff",
            list_bg: "#fbf7ef",
            hover: "#eeebe4",
            pressed: "#e4dfd5",
            border: "#d8d1c5",
            reader_bg: "#fffdf8",
            reader_text: "#55514a",
            heading: "#25231f",
            code_bg: "#f3efe6",
        },
        PaletteDefinition {
            page: "#090909",
            text: "#efeee9",
            muted: "#b7b5ae",
            accent: "#c6b7a3",
            surface: "#252523",
            list_bg: "#090909",
            hover: "#2d2d29",
            pressed: "#353530",
            border: "#484840",
            reader_bg: "#1b1916",
            reader_text: "#c5c3bc",
            heading: "#f2f1eb",
            code_bg: "#272724",
        },
    ],
    [
        PaletteDefinition {
            page: "#f1f4f5",
            text: "#20282e",
            muted: "#52616a",
            accent: "#315e7a",
            surface: "#ffffff",
            list_bg: "#f7fafb",
            hover: "#eaf0f3",
            pressed: "#dde5e9",
            border: "#d1dbe0",
            reader_bg: "#ffffff",
            reader_text: "#4b5963",
            heading: "#1b242b",
            code_bg: "#f0f4f6",
        },
        PaletteDefinition {
            page: "#090909",
            text: "#eef1f3",
            muted: "#aebbc2",
            accent: "#95bbd1",
            surface: "#22272b",
            list_bg: "#090909",
            hover: "#293137",
            pressed: "#303b43",
            border: "#414e57",
            reader_bg: "#171d22",
            reader_text: "#c2cbd0",
            heading: "#f2f5f7",
            code_bg: "#222a30",
        },
    ],
];

// Bound tinted surfaces by the contrast of the small labels drawn on them.
// The mix is linear light, so its luminance and contrast limit are linear too.
fn tinted_surface(base: Color, accent: Color, ink: Color, strength: f32, dark: bool) -> Color {
    let start = base.luminance();
    let delta = accent.luminance() - start;
    let limit = if dark {
        (ink.luminance() + 0.05) / 4.6 - 0.05
    } else {
        (ink.luminance() + 0.05) * 4.6 - 0.05
    };
    let strength = if (dark && delta > 0.0) || (!dark && delta < 0.0) {
        strength.min(((limit - start) / delta).clamp(0.0, 1.0))
    } else {
        strength
    };
    base.mix(accent, strength)
}

fn color(value: &str) -> Color {
    rune::color::hex(value).expect("theme colors are valid RGB literals")
}
fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

impl ResolvedTheme {
    pub fn get(settings: ThemeSettings, system_dark: bool) -> &'static Self {
        // Build just the requested palette. Each cell lives in static storage;
        // constructing all 48 Kits together exceeds a normal worker/test stack.
        // A completed cell remains allocation-free to read during rendering.
        static THEMES: [OnceLock<ResolvedTheme>; 48] = [const { OnceLock::new() }; 48];
        let variant = settings.variant.index();
        let dark = usize::from(settings.appearance.is_dark(system_dark));
        let index = (variant * Accent::ALL.len() + settings.accent.index()) * 2 + dark;
        THEMES[index]
            .get_or_init(|| Self::build(&PALETTES[variant][dark], dark == 1, settings.accent))
    }

    fn build(p: &PaletteDefinition, dark: bool, choice: Accent) -> Self {
        let accent = choice.resolve(color(p.accent), dark);
        let list_bg = color(p.list_bg);
        let deep_bg = color(p.reader_bg);
        let reader_bg = if dark {
            list_bg.mix(deep_bg, 0.3)
        } else {
            list_bg
        };
        let on_accent = if accent.luminance() > 0.179 {
            color("#090909")
        } else {
            color("#ffffff")
        };
        let colors = Colors {
            page: color(p.page),
            text: color(p.text),
            muted: color(p.muted),
            accent,
            on_accent,
            accent_soft: tinted_surface(color(p.surface), accent, color(p.muted), 0.10, dark),
            surface: color(p.surface),
            list_bg,
            selected: if choice == Accent::Default {
                color(if dark { "#202020" } else { p.hover })
            } else {
                tinted_surface(
                    color(if dark { p.page } else { p.surface }),
                    accent,
                    color(p.muted),
                    if dark { 0.035 } else { 0.065 },
                    dark,
                )
            },
            hover: color(p.hover),
            pressed: color(p.pressed),
            border: color(p.border),
            danger: color(if dark { "#ffafa4" } else { "#a82d24" }),
            reader_bg,
            reader_text: color(p.reader_text),
            heading: color(p.heading),
            code_bg: color(p.code_bg),
            focus: accent,
            scrim: color(p.page).alpha(0.9),
        };
        let mut kit = Kit::from_palette(PaletteSeed {
            bg: colors.page,
            fg: colors.text,
            accent: colors.accent,
        });
        // Seed generation deliberately has a faint 3:1 role. Savit's small
        // controls use the same readable secondary ink for all secondary roles.
        let c = &mut kit.c;
        c.page = colors.page;
        c.bg_base = colors.page;
        c.bg_deep = deep_bg;
        c.layer_01 = colors.surface;
        c.layer_02 = colors.hover;
        c.layer_03 = colors.pressed;
        c.layer_04 = colors.pressed;
        c.bg_button_neutral = colors.surface;
        c.bg_inverse = colors.text;
        c.bg_contrast = colors.accent;
        c.bg_icon_button_contrast = colors.accent;
        c.bg_accent = colors.accent;
        c.text_base = colors.text;
        c.text_muted = colors.muted;
        c.text_faint = colors.muted;
        c.text_strong = colors.text;
        c.text_weak = colors.muted;
        c.text_accent = colors.accent;
        c.text_inverse = colors.surface;
        c.text_contrast = colors.on_accent;
        c.text_invert_strong = colors.surface;
        c.submit_fg = colors.on_accent;
        c.submit_icon = colors.on_accent;
        c.icon_base = colors.text;
        c.icon_muted = colors.muted;
        c.icon_faint = colors.muted;
        c.icon_weaker = colors.muted;
        c.icon_accent = colors.accent;
        c.icon_inverse = colors.surface;
        c.icon_contrast = colors.on_accent;
        c.surface_base = colors.surface;
        c.surface_weak = colors.page;
        c.surface_hover = colors.hover;
        c.surface_raised = colors.surface;
        c.surface_raised_base = colors.surface;
        c.surface_raised_hover = colors.hover;
        c.surface_float = colors.surface;
        c.surface_disabled = colors.surface;
        // Kit ghost controls use the same quiet wash as navigation and rows.
        c.hover = colors.selected.alpha(0.55);
        c.pressed = colors.selected.alpha(0.85);
        c.border_base = colors.border;
        c.border_muted = colors.border;
        c.border_weak = colors.border;
        c.border_strong = colors.muted;
        c.border_hover = colors.muted;
        c.border_active = colors.focus;
        c.border_focus = colors.focus;
        c.scrim = colors.scrim;
        c.std_text = colors.text;
        c.std_icon = colors.muted;
        c.std_icon_strong = colors.text;
        c.std_icon_invert = colors.surface;
        c.danger.fg = colors.danger;
        c.danger.icon = colors.danger;
        c.danger.bg = colors.surface;
        c.danger.border = colors.danger;
        for state in [&mut c.success, &mut c.warning, &mut c.info] {
            state.fg = colors.accent;
            state.icon = colors.accent;
            state.bg = colors.surface;
            state.border = colors.accent;
        }
        kit.dark = dark;
        kit.motion.control = Spring::new(0.10, 0.0);
        kit.motion.overlay = Spring::new(0.14, 0.0);
        kit.motion.disclosure = pane_spring();
        let type_ = Typography {
            titlebar: font(14.0, 600.0),
            caption: font(11.0, 400.0),
            caption_medium: font(11.0, 450.0),
            body: font(14.0, 400.0),
            body_large: font(15.0, 400.0),
            label: font(14.0, 550.0),
            section: font(17.0, 600.0),
            page_title: font(28.0, 600.0).lh(34.0),
            reader_title: TextStyle {
                line_height: 30.0,
                tracking: -0.6,
                ..font(24.0, 600.0)
            },
            reader_body: font(crate::reader_settings::TextSize::Standard.points(), 400.0)
                .lh(28.0),
            reader_meta: font(12.0, 400.0),
            error: font(13.0, 500.0),
            small: font(12.0, 400.0),
            pairing_logo: font(40.0, 600.0),
            pairing_title: font(26.0, 600.0),
            pairing_code: font(30.0, 600.0),
            row_title: font(13.0, 500.0),
            empty: font(20.0, 500.0),
        };
        kit.ty.ui = font(13.0, 400.0).lh(20.0);
        kit.ty.ui_medium = font(13.0, 550.0).lh(20.0);
        kit.ty.ui_compact = font(13.0, 400.0).lh(16.0);
        kit.ty.small = type_.caption;
        kit.ty.small_medium = type_.caption_medium;
        kit.ty.body = type_.body;
        kit.ty.body_medium = type_.label;
        kit.ty.text_small = font(13.0, 400.0);
        kit.ty.text_small_medium = font(13.0, 550.0);
        kit.ty.text_xsmall = type_.small;
        kit.ty.text_xsmall_medium = font(12.0, 550.0);
        let space = Spacing {
            sm: 8.0,
            md: 12.0,
            reader_x: 32.0,
            reader_top: 48.0,
            reader_bottom: 80.0,
            sidebar_x: 12.0,
            sidebar_heading_top: 12.0,
            row_pad: 10.0,
            row_gap: 3.0,
            list_pad: 8.0,
            list_gap: 2.0,
            panel_gap: 18.0,
            settings_pad: 24.0,
        };
        let radius = Radii {
            sm: 4.0,
            md: 7.0,
            lg: 10.0,
            card: 12.0,
        };
        let surface = SurfaceTokens {
            panel: colors.surface,
            inset: colors.page,
            overlay: colors.surface,
            border: colors.border.alpha(0.7),
            shadow: Color::BLACK.alpha(if dark { 0.28 } else { 0.10 }),
            radius: radius.card,
            padding: 16.0,
            gap: 12.0,
        };
        kit.radius.xs = 2.0;
        kit.radius.sm = radius.sm;
        kit.radius.md = radius.md;
        kit.radius.lg = surface.radius;
        kit.radius.xl = radius.card;
        kit.c.std_border = surface.border;
        let floating_shadow = vec![rune::Shadow {
            y: 4.0,
            blur: 16.0,
            color: surface.shadow,
            ..Default::default()
        }];
        kit.elevation.md = floating_shadow.clone();
        kit.elevation.floating = floating_shadow.clone();
        kit.elevation.overlay = floating_shadow;
        let layout = LayoutTokens {
            titlebar_height: 44.0,
            titlebar_left: 88.0,
            titlebar_right: 20.0,
            settings_width: 700.0,
        };
        let pairing = PairingTokens {
            width: 430.0,
            padding: 36.0,
            gap: 18.0,
        };
        let reader = ReaderTokens {
            title_gap: 16.0,
            header_gap: 10.0,
            hero_radius: 7.0,
            hero_ratio: 16.0 / 9.0,
        };
        Self {
            kit,
            colors,
            type_,
            space,
            radius,
            surface,
            layout,
            pairing,
            reader,
        }
    }

    pub fn reader_body_style(&self, settings: crate::reader_settings::ReaderSettings) -> TextStyle {
        let size = settings.text_size.points();
        TextStyle {
            size,
            line_height: size * settings.line_spacing.factor(),
            ..self.type_.reader_body
        }
    }

    pub fn markdown_style(
        &self,
        settings: crate::reader_settings::ReaderSettings,
    ) -> MarkdownStyle {
        let c = self.colors;
        let body = self.reader_body_style(settings);
        let scale = body.size / crate::reader_settings::TextSize::Standard.points();
        let half_line = body.line_height * 0.5;
        MarkdownStyle::from_kit(&self.kit)
            .text(c.reader_text)
            .muted(c.muted)
            .link(c.accent)
            .link_underline(c.accent.alpha(0.45))
            .body_font(body)
            .prose_margins(
                half_line,
                [
                    [half_line * 2.5, half_line],
                    [half_line * 2.0, half_line],
                    [half_line * 1.5, half_line * 0.75],
                    [half_line * 1.5, half_line * 0.75],
                ],
            )
            .heading_font(
                1,
                TextStyle {
                    line_height: 34.0 * scale,
                    tracking: -0.6,
                    ..font(28.0 * scale, 600.0)
                },
            )
            .heading_font(
                2,
                TextStyle {
                    line_height: 30.0 * scale,
                    tracking: -0.5,
                    ..font(24.0 * scale, 600.0)
                },
            )
            .heading_font(
                3,
                TextStyle {
                    line_height: 27.0 * scale,
                    tracking: -0.3,
                    ..font(20.0 * scale, 600.0)
                },
            )
            .heading_font(4, font(18.0 * scale, 600.0).lh(24.0 * scale))
            .inline_code_bg(c.code_bg)
            .code_block(c.code_bg, c.border.alpha(0.3))
            .code_block_text(c.heading)
            .plain_code_text(c.heading)
            .quote_rule(c.border)
            .rule(c.border)
            .quote(c.border, 3.0, 14.0, c.reader_text)
            .list(22.0, 5.0)
            .table(c.border, c.code_bg)
            .table_header_text(c.heading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(c: Color) -> f32 {
        0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
    }
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    fn readable(ink: Color, fill: Color, label: &str) {
        assert!(
            contrast(ink, fill) >= 4.5,
            "{label}: contrast {}",
            contrast(ink, fill)
        );
    }

    #[test]
    fn all_variants_keep_reader_and_control_text_readable() {
        for variant in ThemeVariant::ALL {
            for dark in [false, true] {
                let t = ResolvedTheme::get(
                    ThemeSettings {
                        appearance: Appearance::System,
                        variant,
                        ..Default::default()
                    },
                    dark,
                );
                let c = t.colors;
                let k = &t.kit.c;
                if dark {
                    assert_eq!(c.list_bg, c.page);
                } else {
                    assert_ne!(c.list_bg, c.page);
                }
                assert_ne!(c.list_bg, t.surface.overlay);
                assert_ne!(
                    c.reader_bg, c.page,
                    "reader surface stands apart from the canvas"
                );
                for fill in [
                    c.page,
                    c.surface,
                    c.selected,
                    c.list_bg,
                    c.hover,
                    c.pressed,
                    c.reader_bg,
                    c.code_bg,
                ] {
                    readable(c.text, fill, "primary");
                    readable(c.muted, fill, "secondary/tertiary");
                    for ink in [
                        k.text_base,
                        k.text_muted,
                        k.text_faint,
                        k.text_weak,
                        k.text_strong,
                        k.icon_base,
                        k.icon_muted,
                        k.icon_faint,
                    ] {
                        readable(ink, fill, "Kit normal text/icon");
                    }
                }
                readable(c.reader_text, c.reader_bg, "source body/link");
                readable(c.heading, c.reader_bg, "source heading");
                readable(c.heading, c.code_bg, "source code");
                readable(c.danger, c.surface, "error");
                readable(k.text_contrast, k.bg_contrast, "contrast button");
                readable(k.submit_fg, k.bg_icon_button_contrast, "submit button");
                readable(k.text_accent, c.surface, "accent label");
                readable(k.text_base, k.bg_button_neutral, "neutral button");
                assert_ne!(c.page, c.surface, "light cards remain distinct");
            }
        }
    }

    #[test]
    fn appearance_and_variant_are_independent_and_cached() {
        for variant in ThemeVariant::ALL {
            let settings = ThemeSettings {
                appearance: Appearance::System,
                variant,
                ..Default::default()
            };
            assert!(std::ptr::eq(
                ResolvedTheme::get(settings, false),
                ResolvedTheme::get(
                    ThemeSettings {
                        appearance: Appearance::Light,
                        variant,
                        ..Default::default()
                    },
                    true
                )
            ));
            assert!(std::ptr::eq(
                ResolvedTheme::get(settings, true),
                ResolvedTheme::get(
                    ThemeSettings {
                        appearance: Appearance::Dark,
                        variant,
                        ..Default::default()
                    },
                    false
                )
            ));
            assert!(!std::ptr::eq(
                ResolvedTheme::get(settings, false),
                ResolvedTheme::get(settings, true)
            ));
        }
        assert_eq!(
            ThemeSettings::default(),
            ThemeSettings {
                appearance: Appearance::System,
                variant: ThemeVariant::Savit,
                ..Default::default()
            }
        );
    }

    #[test]
    fn every_accent_is_readable_and_preserves_the_surface_palette() {
        for variant in ThemeVariant::ALL {
            for dark in [false, true] {
                let baseline = ResolvedTheme::get(
                    ThemeSettings {
                        variant,
                        ..Default::default()
                    },
                    dark,
                );
                for accent in Accent::ALL {
                    let settings = ThemeSettings {
                        appearance: Appearance::System,
                        variant,
                        accent,
                    };
                    let t = ResolvedTheme::get(settings, dark);
                    let c = t.colors;
                    assert_eq!(c.page, baseline.colors.page, "accent must not tint page");
                    assert_eq!(
                        c.reader_bg, baseline.colors.reader_bg,
                        "accent must not tint reader"
                    );
                    assert_eq!(
                        c.list_bg, baseline.colors.list_bg,
                        "accent must not tint list"
                    );
                    assert_eq!(
                        c.surface, baseline.colors.surface,
                        "accent must not tint surfaces"
                    );
                    readable(c.accent, c.surface, "accent label");
                    readable(c.accent, c.reader_bg, "reader link");
                    readable(c.on_accent, c.accent, "on-accent button ink");
                    readable(c.text, c.selected, "selected label");
                    readable(c.muted, c.selected, "selected metadata");
                    readable(c.text, c.accent_soft, "soft accent label");
                    readable(c.muted, c.accent_soft, "soft accent metadata");
                    assert!(std::ptr::eq(t, ResolvedTheme::get(settings, dark)));
                }
            }
        }
    }

    #[test]
    fn legacy_theme_settings_gain_the_default_accent() {
        let settings: ThemeSettings =
            serde_json::from_str(r#"{"appearance":"dark","variant":"savit"}"#).unwrap();
        assert_eq!(settings.accent, Accent::Default);
        assert_eq!(settings.appearance, Appearance::Dark);
        assert_eq!(
            ResolvedTheme::get(settings, false).colors.page,
            color("#090909")
        );
        assert!(serde_json::from_str::<ThemeSettings>(r#"{"accent":"unknown"}"#).is_err());
        for accent in Accent::ALL {
            let settings = ThemeSettings {
                accent,
                ..Default::default()
            };
            assert_eq!(
                serde_json::from_str::<ThemeSettings>(&serde_json::to_string(&settings).unwrap())
                    .unwrap(),
                settings
            );
        }
    }

    #[test]
    fn settings_have_stable_strict_serialization() {
        let settings = ThemeSettings {
            appearance: Appearance::Dark,
            variant: ThemeVariant::Paper,
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&settings).unwrap(),
            r#"{"appearance":"dark","variant":"paper","accent":"default"}"#
        );
        assert_eq!(
            serde_json::from_str::<ThemeSettings>("{}").unwrap(),
            ThemeSettings::default()
        );
        assert!(serde_json::from_str::<ThemeSettings>(r#"{"appearance":"future"}"#).is_err());
        assert!(serde_json::from_str::<ThemeSettings>(r#"{"unrecognized":true}"#).is_err());
    }
}
