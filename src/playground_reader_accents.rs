//! Isolated reader texture study. No account, storage or document mutations.
use crate::theme::{Appearance, ResolvedTheme, ThemeSettings};
use rune::{Cx, El, Playground, Stage, Story, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Markdown, SegmentedControl};
use std::rc::Rc;

pub(crate) const INVENTORY: &[(&str, &[&str])] = &[(
    "Reader/Dither accents",
    &["Accented", "Plain", "Second note", "Collapsed", "Long note"],
)];

const PASSAGES: [&str; 2] = [
    "A good reading space makes room for a thought to develop. The page should feel composed, with a clear hierarchy and enough space to pause. Small details can make the experience feel familiar without asking for attention.",
    "Personal notes belong alongside the ideas that prompted them. Keeping that relationship visible makes it easier to return to a passage, understand why it mattered, and carry the thought forward.",
];
const QUOTES: [&str; 2] = [
    "enough space to pause",
    "alongside the ideas that prompted them",
];
const NOTES: [&str; 2] = [
    "Give the reader room to breathe. The quiet details should reward attention without demanding it.",
    "This connection matters more than a separate list of notes. Keep the passage and the thought close together.",
];

struct Fixture {
    theme: ThemeSettings,
    accents: bool,
    selected: usize,
    expanded: bool,
    long_note: bool,
    note_lifts: [Rc<rune::Live<[f32; 2]>>; 2],
}
impl Fixture {
    fn from_app(app: &crate::State) -> Self {
        Self {
            theme: ThemeSettings {
                appearance: Appearance::System,
                ..app.appearance.settings
            },
            accents: true,
            selected: 0,
            expanded: true,
            long_note: false,
            note_lifts: std::array::from_fn(|_| Rc::new(rune::Live::new([0.0; 2]))),
        }
    }
}

pub(crate) fn register(playground: Playground<crate::State>) -> Playground<crate::State> {
    playground.story(
        Story::from_real(INVENTORY[0].0, Fixture::from_app, view)
            .variant("Accented", |s| s.accents = true)
            .variant("Plain", |s| s.accents = false)
            .variant("Second note", |s| s.selected = 1)
            .variant("Collapsed", |s| s.expanded = false)
            .variant("Long note", |s| s.long_note = true)
            .stage(Stage::Scroll)
            .side(side),
    )
}

fn view(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = ResolvedTheme::get(s.theme, cx.system_dark());
    let wide = cx
        .layout_with("reader-accent-page", |r| r[2] >= 850.0)
        .unwrap_or(false);
    let header = col()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(
            text("A calmer place to read")
                .font(t.type_.reader_title)
                .color(t.colors.heading)
                .wrap(),
        )
        .child(
            text("Article · 6 min read · Design notes")
                .font(t.type_.reader_meta)
                .color(t.colors.muted)
                .wrap(),
        );
    let mut article = col()
        .w_full()
        .min_w(0.0)
        .gap(24.0)
        .child(header)
        .child(overview(s, t));
    for (index, passage) in PASSAGES.iter().enumerate() {
        let start = passage.find(QUOTES[index]).unwrap();
        let active = s.selected == index;
        let highlight = rune_kit::markdown::Highlight::new()
            .bg(t.colors.accent.alpha(if active { 0.22 } else { 0.10 }))
            .key(format!("reader-accent-highlight-{index}"));
        let prose = Markdown::new(*passage)
            .highlights(vec![(start..start + QUOTES[index].len(), highlight)])
            .style(t.markdown_style(crate::reader_settings::ReaderSettings::default()))
            .selectable(true)
            .build(&t.kit)
            .w_full()
            .min_w(0.0);
        let note = margin_note(s, index, t);
        let section = if wide {
            row()
                .w_full()
                .min_w(0.0)
                .gap(44.0)
                .child(prose.w(0.0).grow(1.0))
                .child(note.w(232.0))
        } else {
            col()
                .w_full()
                .min_w(0.0)
                .gap(20.0)
                .child(prose)
                .child(note.ml(18.0))
        };
        article = article.child(section.key(format!("reader-accent-passage-{index}")));
    }
    article = article.child(
        text("The page stays quiet as you read. Its character lives in the details you return to.")
            .font(t.type_.body_large)
            .color(t.colors.text)
            .wrap(),
    );
    col()
        .key("reader-accent-page")
        .w_full()
        .min_w(0.0)
        .padding(if wide { 36.0 } else { 24.0 })
        .fill(t.colors.reader_bg)
        .child(article.max_w(920.0))
        .items_center()
}

fn overview(s: &Fixture, t: &ResolvedTheme) -> El {
    let toggle = el()
        .key("reader-accent-overview-toggle")
        .role("button")
        .label(if s.expanded {
            "Collapse overview"
        } else {
            "Expand overview"
        })
        .expanded(s.expanded)
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(t.radius.sm)
        .hover(t.colors.hover)
        .focus_ring(2.0, 0.0, t.colors.focus)
        .on_press_tx(|s: &mut Fixture, tx| {
            s.expanded = !s.expanded;
            tx.animated();
        })
        .child(
            icon(t.kit.glyph.chevron_down, 16.0)
                .color(t.colors.muted)
                .rotate(if s.expanded {
                    std::f32::consts::PI
                } else {
                    0.0
                })
                .rotate_motion(t.kit.motion.disclosure),
        );
    let header = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text("Overview")
                .font(t.type_.section)
                .color(t.colors.heading)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(toggle);
    let mut card = crate::ui::surfaces::inset(col(), t)
        .key("reader-accent-overview")
        .w_full()
        .min_w(0.0)
        .clip_soft(t.surface.radius)
        .padding(t.surface.padding)
        .gap(16.0)
        .children(
            s.accents
                .then(|| crate::effects::reader_overview_corner(t.colors.accent, t.surface.inset)),
        )
        .child(header);
    if s.expanded {
        card=card.child(text("A focused reading experience gives the source room to lead and keeps personal thoughts close to their context.").font(t.type_.body_large).color(t.colors.text).wrap())
            .child(col().w_full().min_w(0.0).gap(8.0)
                .child(text("•  Use a clear hierarchy and generous breathing room.").font(t.type_.body).color(t.colors.text).wrap())
                .child(text("•  Keep notes beside the passages that prompted them.").font(t.type_.body).color(t.colors.text).wrap()));
    }
    card
}

fn margin_note(s: &Fixture, index: usize, t: &ResolvedTheme) -> El {
    let active = s.selected == index;
    let body = if s.long_note && index == 0 {
        format!(
            "{}\n\nWhen this thought grows into a longer note, the accent should stay at the edge. It should not become a panel, tint the words, or turn into a repeating pattern behind the paragraph. The reading surface can keep its calm even as the margin fills.",
            NOTES[index]
        )
    } else {
        NOTES[index].into()
    };
    let lift = s.note_lifts[index].clone();
    crate::ui::surfaces::interactive_reading_note(
        col()
            .w_full()
            .min_w(0.0)
            .pl(14.0)
            .py(3.0)
            .gap(8.0)
            .child(text(body).font(t.type_.body).color(t.colors.muted).wrap()),
        t.colors.accent,
        t,
        lift,
        s.accents,
    )
    .key(format!("reader-accent-note-{index}"))
    .role("button")
    .label(format!(
        "Focus margin note {}{}",
        index + 1,
        if active { ", active" } else { "" }
    ))
    .focusable(true)
    .cursor(rune::Cursor::Pointer)
    .focus_ring(2.0, 3.0, t.colors.focus)
    .w_full()
    .min_w(0.0)
    .on_press_tx(move |s: &mut Fixture, tx| {
        s.selected = index;
        if tx.by_keys() {
            tx.instant();
        } else {
            tx.animated();
        }
    })
}

fn side(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let t = ResolvedTheme::get(s.theme, cx.system_dark());
    col().w_full().min_w(0.0).gap(14.0)
        .child(text("Reader accents").font(t.type_.section).color(t.colors.heading))
        .child(SegmentedControl::new(&["Plain","Dither"],Some(usize::from(s.accents)))
            .width(None).label("Reader texture treatment")
            .on_pick(|s:&mut Fixture,index,tx|{s.accents=index==1;tx.instant();}).build(&t.kit).key("reader-accent-treatment"))
        .child(text("A corner accent for Overview and a fading edge for the selected margin note.").font(t.type_.body).color(t.colors.muted).wrap())
        .child(Button::new(if s.selected==0{"Focus second note"}else{"Focus first note"}).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
            .on_press_tx(|s:&mut Fixture,tx|{s.selected=1-s.selected;tx.animated();}).build(&t.kit).key("reader-accent-focus-note"))
        .child(text("Select either note to compare its edge. Use the theme and size controls to check the reading surface.").font(t.type_.small).color(t.colors.muted).wrap())
}
