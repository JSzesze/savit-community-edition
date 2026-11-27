//! Real Rune Kit controls, resolved with Savit's production semantic tokens.
//! Each story owns only disposable view state and a copy of palette preferences.
use crate::theme::{Accent, Appearance, ResolvedTheme, ThemeSettings, ThemeVariant};
use rune::{Cx, El, Playground, Story, TextEdit, col, el, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant, Placement,
    Popover, SegmentedControl, Select, SelectAppearance, State as ControlState, TextArea,
    TextInput,
};

pub(crate) const INVENTORY: &[(&str, &[&str])] = &[
    ("Foundations/Surfaces", &["Surface roles"]),
    ("Foundations/Colors", &["Semantic palette"]),
    ("Foundations/Typography", &["Reading and interface"]),
    ("Foundations/Spacing and radii", &["Production scale"]),
    ("Foundations/Icons", &["Kit glyphs"]),
    ("Foundations/Motion roles", &["At rest", "Expanded"]),
    (
        "Controls/Buttons",
        &["Rest", "Hover", "Pressed", "Focus", "Disabled"],
    ),
    (
        "Controls/Icon buttons",
        &["Rest", "Hover", "Pressed", "Focus", "Disabled"],
    ),
    (
        "Controls/Text input",
        &["Empty", "Filled", "Invalid", "Disabled", "Long value"],
    ),
    (
        "Controls/Textarea",
        &["Empty", "Filled", "Invalid", "Disabled", "Long value"],
    ),
    (
        "Controls/Checkbox",
        &["Unchecked", "Checked", "Mixed", "Disabled"],
    ),
    (
        "Controls/Segmented control",
        &["Source", "Summary", "Disabled option"],
    ),
    (
        "Controls/Select",
        &["Closed", "Open", "Disabled", "Invalid"],
    ),
    ("Controls/Popover", &["Closed", "Open"]),
];

struct Fixture {
    theme: ThemeSettings,
    visual: ControlState,
    input: TextEdit,
    search: TextEdit,
    note: TextEdit,
    invalid: bool,
    checked: bool,
    mixed: bool,
    segment: usize,
    choice: usize,
    open: bool,
    expanded: bool,
    presses: usize,
    accent_open: bool,
}

impl Fixture {
    fn from_app(app: &crate::State) -> Self {
        Self {
            theme: ThemeSettings {
                appearance: Appearance::System,
                ..app.appearance.settings
            },
            visual: ControlState::Rest,
            input: TextEdit::default(),
            search: TextEdit::default(),
            note: TextEdit::default(),
            invalid: false,
            checked: false,
            mixed: false,
            segment: 0,
            choice: 0,
            open: false,
            expanded: false,
            presses: 0,
            accent_open: false,
        }
    }

    fn theme(&self, cx: &Cx<Self>) -> &'static ResolvedTheme {
        ResolvedTheme::get(self.theme, cx.system_dark())
    }
}

fn heading(title: &str, description: &str, theme: &ResolvedTheme) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(
            text(title)
                .font(theme.type_.page_title)
                .color(theme.colors.heading)
                .wrap(),
        )
        .child(
            text(description)
                .font(theme.type_.body)
                .color(theme.colors.muted)
                .wrap(),
        )
}

fn canvas(key: &str, title: &str, description: &str, body: El, theme: &ResolvedTheme) -> El {
    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(24.0)
        .fill(theme.colors.page)
        .child(heading(title, description, theme))
        .child(body)
}

fn field(label: &str, control: El, theme: &ResolvedTheme) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(text(label).font(theme.type_.label).color(theme.colors.text))
        .child(control)
}

fn story(
    name: &'static str,
    source: &'static str,
    usage: &'static str,
    view: fn(&Fixture, &mut Cx<Fixture>) -> El,
) -> Story<Fixture> {
    Story::from_real(name, Fixture::from_app, view)
        .stage(rune::playground::Stage::Scroll)
        .side(move |state, cx| {
            let theme = state.theme(cx);
            let palette_labels: Vec<_> = ThemeVariant::ALL.iter().map(|v| v.label()).collect();
            let palettes = SegmentedControl::new(&palette_labels, ThemeVariant::ALL.iter().position(|v| *v == state.theme.variant))
                .label("Fixture palette").width(None)
                .on_pick(|s: &mut Fixture, index, tx| { if let Some(value) = ThemeVariant::ALL.get(index) { s.theme.variant = *value; } tx.instant(); })
                .build(&theme.kit).key("primitive-palette");
            let accents: Vec<_> = Accent::ALL.iter().map(|v| v.label()).collect();
            let mut overlays = Vec::new();
            let accent = Select::new("primitive-accent", &accents).label("Fixture accent")
                .appearance(SelectAppearance::Field).width(216.0).current(Some(state.theme.accent.label()))
                .open(state.accent_open).placement(Placement::BottomStart)
                .on_toggle(|s: &mut Fixture| s.accent_open = !s.accent_open)
                .on_close(|s: &mut Fixture| s.accent_open = false)
                .on_choose(|s: &mut Fixture, label, tx| { if let Some(value) = Accent::ALL.iter().find(|v| v.label() == label) { s.theme.accent = *value; } s.accent_open = false; tx.instant(); })
                .build(&theme.kit, &mut overlays);
            let panel = col().w_full().min_w(0.0).gap(12.0)
                .child(text("Fixture palette").font(theme.type_.label).color(theme.colors.heading))
                .child(palettes)
                .child(text("Accent").font(theme.type_.label).color(theme.colors.heading))
                .child(accent)
                .child(text("Component source").font(theme.type_.label).color(theme.colors.heading))
                .child(text(source).font(theme.type_.small).color(theme.colors.muted).wrap())
                .child(text("Used in Savit").font(theme.type_.label).color(theme.colors.heading))
                .child(text(usage).font(theme.type_.body).color(theme.colors.text).wrap())
                .child(text("These controls change this fixture only. Replay restores its selected state.")
                    .font(theme.type_.small).color(theme.colors.muted).wrap())
                .child(text(format!("Interactions: {}", state.presses)).key("primitive-interactions")
                    .font(theme.type_.caption).color(theme.colors.muted));
            // A side panel measures to its content. Kit's window-sized root
            // would consume the whole column before native replay controls.
            el().key("primitive-side").w_full().child(panel).children(overlays)
        })
}

fn states(story: Story<Fixture>) -> Story<Fixture> {
    story
        .variant("Rest", |s| s.visual = ControlState::Rest)
        .variant("Hover", |s| s.visual = ControlState::Hover)
        .variant("Pressed", |s| s.visual = ControlState::Pressed)
        .variant("Focus", |s| s.visual = ControlState::Focus)
        .variant("Disabled", |s| s.visual = ControlState::Disabled)
}

fn edits(story: Story<Fixture>) -> Story<Fixture> {
    story.variant("Empty", |_| {})
        .variant("Filled", |s| { s.input = TextEdit::new("https://example.com/reading"); s.search = TextEdit::new("designing"); s.note = TextEdit::new("Keep the useful part, with its original context."); })
        .variant("Invalid", |s| { s.invalid = true; s.input = TextEdit::new("an incomplete link"); })
        .variant("Disabled", |s| s.visual = ControlState::Disabled)
        .variant("Long value", |s| { s.input = TextEdit::new("https://example.com/reading/a-long-source-title-that-needs-native-scrolling-and-selection"); s.search = TextEdit::new("a longer phrase to find across every saved source"); s.note = TextEdit::new("A longer thought grows over several lines.\n\nNative editing should keep the caret, selection, and every typed character immediate.\n\nThe surrounding surface can still change size with its own motion."); })
        .trigger('c', "Clear text", |s, play| { play.clear(); s.input = TextEdit::default(); s.search = TextEdit::default(); s.note = TextEdit::default(); s.invalid = false; play.instant(); })
}

pub(crate) fn register(p: Playground<crate::State>) -> Playground<crate::State> {
    let p = p.story(story(
        "Foundations/Surfaces", "src/ui/surfaces.rs · theme::SurfaceTokens",
        "Shared content cards, inset reading sections, floating panels, and passage notes. Change the owner to update every consuming component.",
        surfaces,
    ).variant("Surface roles", |_| {}));
    p.story(story("Foundations/Colors", "src/theme.rs · ResolvedTheme::colors", "All surfaces, reading text, selection, focus, and feedback.", colors).variant("Semantic palette", |_| {}))
        .story(story("Foundations/Typography", "src/theme.rs · Typography", "Reader, source rows, section headings, metadata, and controls.", typography).variant("Reading and interface", |_| {}))
        .story(story("Foundations/Spacing and radii", "src/theme.rs · Spacing / Radii", "Rows, reading column, Settings, cards, and popovers.", spacing).variant("Production scale", |_| {}))
        .story(story("Foundations/Icons", "vendor/rune-kit/src/glyphs.rs · Kit::glyph", "Checkboxes, disclosure, close, search, and copy controls. App-specific source/navigation glyphs are shown in the product stories.", icons).variant("Kit glyphs", |_| {}))
        .story(story("Foundations/Motion roles", "src/theme.rs · Kit::motion / pane_spring", "Control 100 ms, overlay 140 ms, disclosure 180 ms. Zero bounce; native Reduce Motion snaps geometry.", motion)
            .variant("At rest", |_| {}).variant("Expanded", |s| s.expanded = true)
            .trigger('p', "Play motion roles", |s, play| {
                play.clear(); s.expanded = true; play.animated();
                play.after(0.65, |s, play| { s.expanded = false; play.animated(); });
                play.after(1.3, |s, play| { s.expanded = true; play.animated(); });
            }).trigger('t', "Toggle", |s, play| { play.clear(); s.expanded = !s.expanded; play.animated(); }))
        .story(states(story("Controls/Buttons", "vendor/rune-kit/src/actions.rs · Button", "Primary/secondary actions, summary generation, capture, retry, and account actions.", buttons)))
        .story(states(story("Controls/Icon buttons", "vendor/rune-kit/src/actions.rs · IconButton", "Reader toolbar, navigation toggles, disclosure and popup controls.", icon_buttons)))
        .story(edits(story("Controls/Text input", "vendor/rune-kit/src/text_input.rs · TextInput", "Source search, capture URL, metadata editing, and filters.", input)))
        .story(edits(story("Controls/Textarea", "vendor/rune-kit/src/text_input.rs · TextArea", "Native multi-line editing primitive. The passage note uses the app's compact borderless editor; inspect that production story to compare.", textarea)))
        .story(story("Controls/Checkbox", "vendor/rune-kit/src/checkbox.rs · Checkbox", "Include notes in the document summary.", checkbox)
            .variant("Unchecked", |_| {}).variant("Checked", |s| s.checked = true)
            .variant("Mixed", |s| s.mixed = true).variant("Disabled", |s| { s.checked = true; s.visual = ControlState::Disabled; })
            .trigger('t', "Toggle checked", |s, play| { s.checked = !s.checked; s.mixed = false; play.animated(); }))
        .story(story("Controls/Segmented control", "vendor/rune-kit/src/segmented.rs · SegmentedControl", "Source / Summary, appearance, text size, line spacing, and reading width.", segmented)
            .variant("Source", |_| {}).variant("Summary", |s| s.segment = 1)
            .variant("Disabled option", |s| s.visual = ControlState::Disabled)
            .trigger('p', "Play selection", |s, play| {
                play.clear(); s.segment = 1; play.animated();
                play.after(0.65, |s, play| { s.segment = 0; play.animated(); });
            }))
        .story(story("Controls/Select", "vendor/rune-kit/src/select.rs · Select", "Workspace selection, summary format, and metadata workspace changes.", select)
            .variant("Closed", |_| {}).variant("Open", |s| s.open = true)
            .variant("Disabled", |s| s.visual = ControlState::Disabled)
            .variant("Invalid", |s| s.invalid = true)
            .trigger('t', "Open / close", |s, play| { s.open = !s.open; play.instant(); }))
        .story(story("Controls/Popover", "vendor/rune-kit/src/overlay.rs · Popover", "Anchored reading appearance and metadata surfaces use the same floating card recipe as select menus and dialogs.", popover)
            .variant("Closed", |_| {}).variant("Open", |s| s.open = true)
            .trigger('t', "Open / close", |s, play| { s.open = !s.open; play.instant(); }))
}

fn surfaces(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let sample = |name: &str, use_case: &str| {
        col()
            .w_full()
            .min_w(0.0)
            .padding(t.surface.padding)
            .gap(t.surface.gap)
            .child(text(name).font(t.type_.section).color(t.colors.heading))
            .child(
                text(use_case)
                    .font(t.type_.body)
                    .color(t.colors.text)
                    .wrap(),
            )
    };
    let body = col()
        .w_full()
        .min_w(0.0)
        .gap(24.0)
        .child(crate::ui::surfaces::panel(
            sample("Content card", "Gallery, Settings, and page content."),
            t,
        ))
        .child(crate::ui::surfaces::inset(
            sample(
                "Inset section",
                "Overview, Summary options, and cards inside Notebook.",
            ),
            t,
        ))
        .child(crate::ui::surfaces::overlay(
            sample(
                "Floating panel",
                "Context previews and the Notebook drawer.",
            ),
            t,
        ))
        .child(crate::ui::surfaces::reading_note(
            sample(
                "Attached note",
                "Reading text remains beside its passage, with a highlight-colored rule.",
            ),
            t.colors.accent,
            t,
        ));
    canvas(
        "primitive-surfaces",
        "Surface roles",
        "One radius and edge treatment, with explicit backgrounds for each role.",
        body,
        t,
    )
}

fn colors(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let entries = [
        ("page", t.colors.page),
        ("surface", t.colors.surface),
        ("list_bg", t.colors.list_bg),
        ("reader_bg", t.colors.reader_bg),
        ("text", t.colors.text),
        ("muted", t.colors.muted),
        ("heading", t.colors.heading),
        ("reader_text", t.colors.reader_text),
        ("accent", t.colors.accent),
        ("on_accent", t.colors.on_accent),
        ("accent_soft", t.colors.accent_soft),
        ("selected", t.colors.selected),
        ("hover", t.colors.hover),
        ("pressed", t.colors.pressed),
        ("border", t.colors.border),
        ("focus", t.colors.focus),
        ("danger", t.colors.danger),
        ("code_bg", t.colors.code_bg),
        ("scrim", t.colors.scrim),
    ];
    let body = col()
        .w_full()
        .gap(9.0)
        .children(entries.map(|(name, color)| {
            row()
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .center_y()
                .child(
                    el().size(32.0, 28.0)
                        .radius(5.0)
                        .fill(color)
                        .border(0.5, t.colors.border),
                )
                .child(text(name).font(t.type_.body).color(t.colors.text).grow(1.0))
                .child(
                    text(color.hex())
                        .font(t.type_.caption)
                        .color(t.colors.muted),
                )
        }));
    canvas(
        "primitive-colors",
        "Semantic colors",
        "The exact resolved palette used by Savit. Change the stage theme to compare light and dark.",
        body,
        t,
    )
}

fn typography(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let styles = [
        ("page_title", t.type_.page_title),
        ("reader_title", t.type_.reader_title),
        ("section", t.type_.section),
        ("reader_body", t.type_.reader_body),
        ("body_large", t.type_.body_large),
        ("body", t.type_.body),
        ("label", t.type_.label),
        ("row_title", t.type_.row_title),
        ("reader_meta", t.type_.reader_meta),
        ("caption_medium", t.type_.caption_medium),
        ("caption", t.type_.caption),
        ("small", t.type_.small),
        ("titlebar", t.type_.titlebar),
        ("empty", t.type_.empty),
        ("error", t.type_.error),
        ("pairing_title", t.type_.pairing_title),
        ("pairing_code", t.type_.pairing_code),
        ("pairing_logo", t.type_.pairing_logo),
    ];
    let body = col()
        .w_full()
        .gap(20.0)
        .children(styles.map(|(name, style)| {
            col()
                .w_full()
                .min_w(0.0)
                .gap(5.0)
                .child(
                    text(format!(
                        "{name} · {} pt / {} pt",
                        style.size,
                        style.line_px()
                    ))
                    .font(t.type_.caption)
                    .color(t.colors.muted),
                )
                .child(
                    text("Keep the things worth keeping.")
                        .font(style)
                        .color(t.colors.text)
                        .wrap(),
                )
        }));
    canvas(
        "primitive-typography",
        "Typography",
        "Compare the production reading and interface roles before consolidating them.",
        body,
        t,
    )
}

fn spacing(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let entries = [
        ("sm", t.space.sm),
        ("md", t.space.md),
        ("row_pad", t.space.row_pad),
        ("row_gap", t.space.row_gap),
        ("list_pad", t.space.list_pad),
        ("list_gap", t.space.list_gap),
        ("panel_gap", t.space.panel_gap),
        ("settings_pad", t.space.settings_pad),
        ("reader_x", t.space.reader_x),
        ("reader_top", t.space.reader_top),
        ("reader_bottom", t.space.reader_bottom),
        ("sidebar_x", t.space.sidebar_x),
        ("sidebar_heading_top", t.space.sidebar_heading_top),
    ];
    let body = col()
        .w_full()
        .gap(12.0)
        .children(entries.map(|(name, value)| {
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    text(format!("{name} · {value} pt"))
                        .w(138.0)
                        .font(t.type_.body)
                        .color(t.colors.text),
                )
                .child(el().w(value).h(12.0).radius(2.0).fill(t.colors.accent))
        }))
        .child(
            text("Corner radii")
                .font(t.type_.section)
                .color(t.colors.heading)
                .pt(12.0),
        )
        .child(
            row().gap(18.0).children(
                [
                    ("sm", t.radius.sm),
                    ("md", t.radius.md),
                    ("lg", t.radius.lg),
                    ("card", t.radius.card),
                ]
                .map(|(name, radius)| {
                    col()
                        .gap(6.0)
                        .child(
                            el().size(56.0, 40.0)
                                .radius(radius)
                                .fill(t.colors.accent_soft)
                                .border(0.5, t.colors.border),
                        )
                        .child(
                            text(format!("{name} · {radius}"))
                                .font(t.type_.caption)
                                .color(t.colors.muted),
                        )
                }),
            ),
        );
    canvas(
        "primitive-spacing",
        "Spacing and radii",
        "Actual semantic token values, rather than an independent fixture scale.",
        body,
        t,
    )
}

fn icons(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let glyphs = [
        ("check", t.kit.glyph.check),
        ("check_small", t.kit.glyph.check_small),
        ("chevron_down", t.kit.glyph.chevron_down),
        ("close", t.kit.glyph.close),
        ("search", &rune_kit::glyphs::SEARCH),
        ("copy", &rune_kit::glyphs::COPY),
    ];
    let body = col()
        .w_full()
        .gap(20.0)
        .children(glyphs.map(|(name, glyph)| {
            col()
                .w_full()
                .gap(10.0)
                .child(text(name).font(t.type_.body).color(t.colors.text))
                .child(row().gap(24.0).children([14.0, 16.0, 20.0].map(|size| {
                    col()
                        .gap(6.0)
                        .items_center()
                        .child(icon(glyph, size).color(t.colors.muted))
                        .child(
                            text(format!("{size} pt"))
                                .font(t.type_.caption)
                                .color(t.colors.muted),
                        )
                })))
        }));
    canvas(
        "primitive-icons",
        "Control glyphs",
        "Actual Kit glyphs at the sizes used by Savit controls.",
        body,
        t,
    )
}

fn motion(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let body = col()
        .w_full()
        .gap(22.0)
        .children(
            [
                ("Control · 100 ms", t.kit.motion.control),
                ("Overlay · 140 ms", t.kit.motion.overlay),
                ("Disclosure · 180 ms", t.kit.motion.disclosure),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (name, spring))| {
                col()
                    .w_full()
                    .gap(8.0)
                    .child(text(name).font(t.type_.label).color(t.colors.text))
                    .child(
                        el().key(format!("primitive-motion-{i}"))
                            .w(if s.expanded { 220.0 } else { 64.0 })
                            .h(36.0)
                            .radius(t.radius.md)
                            .fill(t.colors.accent_soft)
                            .border(0.5, t.colors.border)
                            .motion(spring),
                    )
            }),
        )
        .child(
            row().child(
                Button::new("Toggle motion")
                    .on_press_tx(|s: &mut Fixture, tx| {
                        s.expanded = !s.expanded;
                        s.presses += 1;
                        tx.animated();
                    })
                    .build(&t.kit)
                    .key("primitive-motion-toggle"),
            ),
        );
    canvas(
        "primitive-motion",
        "Motion roles",
        "Play the same measured width change on Savit's three production springs.",
        body,
        t,
    )
}

fn buttons(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let variants = [
        ("Neutral", ButtonVariant::Neutral),
        ("Submit", ButtonVariant::Submit),
        ("Ghost", ButtonVariant::Ghost),
        ("Ghost muted", ButtonVariant::GhostMuted),
        ("Ghost faint", ButtonVariant::GhostFaint),
        ("Danger", ButtonVariant::Danger),
        ("Outline", ButtonVariant::Outline),
        ("Contrast", ButtonVariant::Contrast),
        ("Warning", ButtonVariant::Warning),
        ("Loading", ButtonVariant::Loading),
    ];
    let body = col()
        .w_full()
        .gap(14.0)
        .children(
            variants
                .into_iter()
                .enumerate()
                .map(|(i, (name, variant))| {
                    row()
                        .w_full()
                        .gap(14.0)
                        .center_y()
                        .child(
                            text(name)
                                .font(t.type_.caption)
                                .color(t.colors.muted)
                                .w(100.0),
                        )
                        .child(
                            Button::new("Keep note")
                                .variant(variant)
                                .state(s.visual)
                                .on_press(|s: &mut Fixture| s.presses += 1)
                                .build(&t.kit)
                                .key(format!("primitive-button-{i}")),
                        )
                }),
        )
        .child(
            text(format!("Activated {} times", s.presses))
                .key("primitive-press-count")
                .font(t.type_.body)
                .color(t.colors.text),
        );
    canvas(
        "primitive-buttons",
        "Buttons",
        "One actual button implementation. Compare all styles and inspect native hover, press, focus, and disabled states.",
        body,
        t,
    )
}

fn icon_buttons(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let variants = [
        ("Neutral", IconButtonVariant::Neutral),
        ("Submit", IconButtonVariant::Submit),
        ("Ghost", IconButtonVariant::Ghost),
        ("Ghost muted", IconButtonVariant::GhostMuted),
        ("Contrast", IconButtonVariant::Contrast),
    ];
    let body = col()
        .w_full()
        .gap(18.0)
        .children(
            variants
                .into_iter()
                .enumerate()
                .map(|(i, (name, variant))| {
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(text(name).font(t.type_.caption).color(t.colors.muted))
                        .child(
                            row().gap(12.0).center_y().children(
                                [
                                    ControlSize::Mini,
                                    ControlSize::Small,
                                    ControlSize::Regular,
                                    ControlSize::Large,
                                    ControlSize::ExtraLarge,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(j, size)| {
                                    IconButton::new(t.kit.glyph.check_small)
                                        .label("Keep note")
                                        .help(format!("{name} · {size:?}"))
                                        .variant(variant)
                                        .control_size(size)
                                        .state(s.visual)
                                        .on_press(|s: &mut Fixture| s.presses += 1)
                                        .build(&t.kit)
                                        .key(format!("primitive-icon-button-{i}-{j}"))
                                }),
                            ),
                        )
                }),
        );
    canvas(
        "primitive-icon-buttons",
        "Icon buttons",
        "The same action across native control sizes; every icon control keeps its accessible name.",
        body,
        t,
    )
}

fn input(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let control = TextInput::new(&s.input)
        .label("Link to extract")
        .placeholder("https://…")
        .width(None)
        .invalid(s.invalid)
        .state(s.visual)
        .on_edit(|s: &mut Fixture| &mut s.input)
        .on_submit(|s: &mut Fixture, _| s.presses += 1)
        .build(&t.kit)
        .key("primitive-text-input");
    let search = TextInput::new(&s.search)
        .label("Search sources")
        .placeholder("Search sources")
        .width(None)
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .clear_button()
        .state(s.visual)
        .on_edit(|s: &mut Fixture| &mut s.search)
        .on_action(|s: &mut Fixture, tx| {
            s.search.replace_text("");
            tx.focus("primitive-search-input/value/input", true);
            tx.instant();
        })
        .build(&t.kit)
        .key("primitive-search-input");
    let mut body = col()
        .w_full()
        .min_w(0.0)
        .gap(24.0)
        .child(field("URL field", control, t))
        .child(field("Search field", search, t));
    if s.invalid {
        body = body.child(
            text("Enter a complete link, including https://.")
                .font(t.type_.error)
                .color(t.colors.danger)
                .wrap(),
        );
    }
    canvas(
        "primitive-input",
        "Text input",
        "Type, select, clear, copy, or submit. Each presentation owns its native editor state, including focus and selection.",
        body,
        t,
    )
}

fn textarea(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let control = TextArea::new(&s.note)
        .label("A thought to keep")
        .placeholder("A thought, in your own words")
        .width(None)
        .auto_grow(2, 8)
        .max_height(180.0)
        .animate_edit_layout()
        .invalid(s.invalid)
        .state(s.visual)
        .on_edit(|s: &mut Fixture| &mut s.note)
        .build(&t.kit)
        .key("primitive-textarea");
    canvas(
        "primitive-textarea",
        "Textarea",
        "Native multiline input with bounded automatic growth. The attached note story shows Savit's separate borderless lens treatment.",
        field("Note text", control, t),
        t,
    )
}

fn checkbox(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let body = Checkbox::new(s.checked)
        .label("Include notes")
        .description("Use personal notes as additional summary context.")
        .indeterminate(s.mixed)
        .state(s.visual)
        .on_toggle_tx(|s: &mut Fixture, tx| {
            s.checked = !s.checked;
            s.mixed = false;
            s.presses += 1;
            tx.animated();
        })
        .build(&t.kit)
        .key("primitive-checkbox");
    canvas(
        "primitive-checkbox-story",
        "Checkbox",
        "The same accessible checkbox used by summary settings.",
        body,
        t,
    )
}

fn segmented(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let mut control = SegmentedControl::new(&["Source", "Summary"], Some(s.segment))
        .label("Document view")
        .width(Some(232.0))
        .on_pick(|s: &mut Fixture, index, tx| {
            s.segment = index;
            s.presses += 1;
            if tx.by_keys() {
                tx.instant();
            } else {
                tx.animated();
            }
        });
    if s.visual == ControlState::Disabled {
        control = control.segment_state(1, ControlState::Disabled);
    }
    let body = col()
        .w_full()
        .gap(18.0)
        .child(control.build(&t.kit).key("primitive-segmented"))
        .child(
            text(if s.segment == 0 {
                "The original source stays intact."
            } else {
                "A generated summary is a separate view."
            })
            .font(t.type_.body)
            .color(t.colors.text)
            .wrap(),
        );
    canvas(
        "primitive-segmented-story",
        "Segmented control",
        "Switch with a pointer or the keyboard. The selected indicator uses Kit's control motion.",
        body,
        t,
    )
}

fn select(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let names = ["Personal", "Research", "Reading"];
    let mut overlays = Vec::new();
    let control = Select::new("primitive-select", &names)
        .label("Save to workspace")
        .appearance(SelectAppearance::Field)
        .width(220.0)
        .current(Some(names[s.choice]))
        .open(s.open)
        .invalid(s.invalid)
        .state(s.visual)
        .placement(Placement::BottomStart)
        .on_toggle(|s: &mut Fixture| s.open = !s.open)
        .on_close(|s: &mut Fixture| s.open = false)
        .on_choose(|s: &mut Fixture, label, tx| {
            s.choice = ["Personal", "Research", "Reading"]
                .iter()
                .position(|n| *n == label)
                .unwrap_or(0);
            s.open = false;
            s.presses += 1;
            tx.instant();
        })
        .build(&t.kit, &mut overlays);
    rune_kit::root(
        canvas(
            "primitive-select-story",
            "Select",
            "Open the menu and choose a workspace. Native anchoring, focus, dismissal, and selection are unchanged.",
            field("Workspace", control, t),
            t,
        ),
        overlays,
    )
}

fn popover(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = s.theme(cx);
    let mut overlays = Vec::new();
    let trigger = Button::new("Reading appearance")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut Fixture| {
            s.open = !s.open;
            s.presses += 1;
        })
        .build(&t.kit)
        .key("primitive-popover-button");
    let content = SegmentedControl::new(&["Small", "Default", "Large"], Some(s.choice))
        .label("Text size")
        .width(None)
        .on_pick(|s: &mut Fixture, i, _| {
            s.choice = i;
            s.presses += 1;
        })
        .build(&t.kit)
        .key("primitive-popover-size");
    let trigger = Popover::new("primitive-popover")
        .label("Reading appearance")
        .trigger(trigger)
        .open(s.open)
        .placement(Placement::BottomStart)
        .on_close(|s: &mut Fixture| s.open = false)
        .child(field("Text size", content, t).w(250.0))
        .build(&t.kit, &mut overlays);
    rune_kit::root(
        canvas(
            "primitive-popover-story",
            "Popover",
            "The shared anchored overlay primitive. Use the product's reading appearance story to inspect the fully styled production surface.",
            row().child(trigger),
            t,
        ),
        overlays,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn fixture() -> Fixture {
        Fixture::from_app(&crate::State::default())
    }
    fn click(rt: &mut Runtime<Fixture>, key: &str) {
        let (x, y) = rt.find(key).expect("fixture control is visible");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn disabled_buttons_do_not_dispatch_and_the_live_control_does() {
        let mut rt = Runtime::new(fixture(), buttons, (620.0, 760.0), Env::new(false, 1.0));
        rt.frame(0.0);
        click(&mut rt, "primitive-button-0");
        assert_eq!(rt.state.presses, 1);
        rt.update(|s, _| s.visual = ControlState::Disabled);
        rt.frame(0.0);
        click(&mut rt, "primitive-button-0");
        assert_eq!(rt.state.presses, 1);
    }

    #[test]
    fn select_uses_native_popup_selection_and_closes_without_app_state() {
        let mut rt = Runtime::new(fixture(), select, (620.0, 520.0), Env::new(false, 1.0));
        rt.frame(0.0);
        click(&mut rt, "primitive-select-trigger");
        assert!(rt.state.open);
        let option = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "option" && e.label.as_deref() == Some("Research"))
            .unwrap();
        let [x, y, w, h] = option.rect;
        rt.pointer_down(x + w * 0.5, y + h * 0.5);
        rt.pointer_up(x + w * 0.5, y + h * 0.5);
        rt.frame(0.0);
        assert_eq!(rt.state.choice, 1);
        assert!(!rt.state.open);
    }
}
