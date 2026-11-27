//! Local-only drop feedback study in the desktop Playground.
use super::{gallery, icons, processing, surfaces};
use crate::{
    State,
    client::Document,
    gallery::CARD_HEIGHT,
    theme::{Appearance, ResolvedTheme},
};
use rune::{
    Cursor, Cx, Drag, El, Key, Live, Phase, ScrollSpec, Stage, Story, Tx, col, el, icon, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize};

pub(crate) const INVENTORY: (&str, &[&str]) = (
    "Feedback/Drop feedback",
    &[
        "Ready",
        "Uploading",
        "Extracting",
        "Offline",
        "Failed",
        "Offscreen",
        "Batch",
        "Rejected",
    ],
);

const STAGE: &str = "drop-feedback-stage";
const VIEWPORT: &str = "drop-feedback-library";
const DESTINATION: &str = "Research";
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
const SAVE_SECONDS: f64 = 1.15;
const EXTRACTION_SECONDS: f64 = 2.4;
const READY_TOAST_SECONDS: f64 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sample {
    Pdf,
    Link,
    Notes,
    Slides,
}

impl Sample {
    fn content(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Pdf => (
                "pdf",
                "Interview notes.pdf",
                "Interview notes",
                "### First impressions\n\nParticipants skim the title and source before deciding what to keep. Two asked for a way to get back to their latest import.",
            ),
            Self::Link => (
                "link",
                "example.com",
                "A field guide to slower reading",
                "### Make a little room\n\nRead the first paragraph twice. The second pass is often where a detail starts to feel worth saving.",
            ),
            Self::Notes => (
                "notes",
                "Workshop notes.md",
                "Workshop notes",
                "### Next session\n\n- Bring three recent examples.\n- Leave time for a short walkthrough.\n- Save the decisions with their context.",
            ),
            Self::Slides => (
                "slides",
                "Field research.pptx",
                "Field research",
                "### What we heard\n\nThe first thing participants looked for was a recognizable title. Showing the source helped them find it again.",
            ),
        }
    }

    fn glyph(self) -> &'static rune::Icon {
        if self == Self::Link {
            &icons::LINK
        } else {
            &icons::ARTICLE
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drop {
    Pdf,
    Link,
    Batch,
}

impl Drop {
    fn samples(self) -> &'static [Sample] {
        match self {
            Self::Pdf => &[Sample::Pdf],
            Self::Link => &[Sample::Link],
            Self::Batch => &[Sample::Pdf, Sample::Notes, Sample::Slides],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Link => "Link",
            Self::Batch => "3 files",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Pdf => "drop-sample-pdf",
            Self::Link => "drop-sample-link",
            Self::Batch => "drop-sample-batch",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Sending,
    Extracting,
    Offline,
    Failed,
    Ready,
}

impl Status {
    fn label(self, sample: Sample) -> &'static str {
        match self {
            Self::Sending if sample == Sample::Link => "Saving link…",
            Self::Sending => "Uploading…",
            Self::Extracting if sample == Sample::Link => "Getting article…",
            Self::Extracting => "Extracting text…",
            Self::Offline => "Waiting for connection",
            Self::Failed => "Upload failed",
            Self::Ready => "Ready in Research",
        }
    }

    fn phase(self) -> processing::Phase {
        match self {
            Self::Sending | Self::Extracting => processing::Phase::Working,
            Self::Offline => processing::Phase::Offline,
            Self::Failed => processing::Phase::Failed,
            Self::Ready => processing::Phase::Ready,
        }
    }
}

struct Import {
    id: usize,
    payload: Drop,
    status: Status,
    due: Option<f64>,
}

#[derive(PartialEq, Eq)]
enum Notice {
    Import(usize),
    Rejected,
}

pub(crate) struct Fixture {
    render: State,
    imports: Vec<Import>,
    next_id: usize,
    research_visible: bool,
    online: bool,
    list: bool,
    drag: Option<(Drop, bool)>,
    stage_rect: Live<[f32; 4]>,
    library_rect: Live<[f32; 4]>,
    drag_offset: Live<[f32; 2]>,
    notice: Option<Notice>,
    notice_due: Option<f64>,
}

impl Fixture {
    fn new(real: &State) -> Self {
        let mut render = State {
            demo: true,
            ..State::default()
        };
        render.appearance.settings = crate::theme::ThemeSettings {
            appearance: Appearance::System,
            ..real.appearance.settings
        };
        for sample in [Sample::Pdf, Sample::Link, Sample::Notes, Sample::Slides] {
            let (id, _, _, excerpt) = sample.content();
            render
                .reader
                .sources
                .insert(id.into(), ("sample".into(), excerpt.into()));
        }
        Self {
            render,
            imports: Vec::new(),
            next_id: 1,
            research_visible: true,
            online: true,
            list: false,
            drag: None,
            stage_rect: Live::new([0.0; 4]),
            library_rect: Live::new([0.0; 4]),
            drag_offset: Live::new([0.0; 2]),
            notice: None,
            notice_due: None,
        }
    }

    fn add(&mut self, payload: Drop, status: Status, due: Option<f64>) {
        self.imports.insert(
            0,
            Import {
                id: self.next_id,
                payload,
                status,
                due,
            },
        );
        self.track_import(self.next_id);
        self.next_id += 1;
    }

    fn receive(&mut self, payload: Drop, tx: &mut Tx) {
        let status = if self.online {
            Status::Sending
        } else {
            Status::Offline
        };
        let due = self.online.then(|| tx.clock() + SAVE_SECONDS);
        self.add(payload, status, due);
        if let Some(due) = due {
            tx.wake_at(due);
        }
        tx.animated();
    }

    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        for import in &mut self.imports {
            let duration = match import.status {
                Status::Sending => SAVE_SECONDS,
                Status::Extracting => EXTRACTION_SECONDS,
                _ => continue,
            };
            let due = *import.due.get_or_insert(now + duration);
            if now < due {
                tx.wake_at(due);
                continue;
            }
            if import.status == Status::Sending {
                import.status = Status::Extracting;
                let due = now + EXTRACTION_SECONDS;
                import.due = Some(due);
                tx.wake_at(due);
            } else {
                import.status = Status::Ready;
                import.due = None;
                if self.notice == Some(Notice::Import(import.id)) {
                    self.notice_due = Some(now + READY_TOAST_SECONDS);
                }
            }
            changed = true;
        }
        if let Some(due) = self.notice_due {
            if now >= due {
                self.dismiss_notice();
                changed = true;
            } else {
                tx.wake_at(due);
            }
        }
        if changed {
            tx.animated();
        }
        changed
    }

    fn track_import(&mut self, id: usize) {
        self.notice = Some(Notice::Import(id));
        self.notice_due = None;
    }

    fn dismiss_notice(&mut self) {
        self.notice = None;
        self.notice_due = None;
    }

    fn show_workspace(&mut self, research_visible: bool, tx: &mut Tx) {
        self.research_visible = research_visible;
        tx.scroll_to_instant(VIEWPORT, 0.0, 0.0);
        tx.instant();
    }

    fn reveal_import(&mut self, id: usize, sample: Sample, tx: &mut Tx) {
        self.show_workspace(true, tx);
        tx.scroll_into_view_in(VIEWPORT, format!("drop-item-{id}-{}", sample.content().0));
        self.dismiss_notice();
    }

    fn retry(&mut self, id: usize, tx: &mut Tx) {
        if let Some(import) = self.imports.iter_mut().find(|import| import.id == id) {
            import.status = if self.online {
                Status::Sending
            } else {
                Status::Offline
            };
            import.due = self.online.then(|| tx.clock() + SAVE_SECONDS);
            if let Some(due) = import.due {
                tx.wake_at(due);
            }
            self.track_import(id);
            tx.animated();
        }
    }

    fn toggle_connection(&mut self, tx: &mut Tx) {
        self.online = !self.online;
        for import in &mut self.imports {
            if self.online && import.status == Status::Offline {
                let due = tx.clock() + SAVE_SECONDS;
                import.due = Some(due);
                import.status = Status::Sending;
                tx.wake_at(due);
            } else if !self.online && import.status == Status::Sending {
                import.status = Status::Offline;
                import.due = None;
            }
        }
        tx.animated();
    }

    fn drag(&mut self, payload: Drop, event: &Drag, tx: &mut Tx) {
        let [x, y] = event.window_point();
        let [left, top, width, height] = self.library_rect.get();
        let over = x >= left && x < left + width && y >= top && y < top + height;
        match event.phase {
            Phase::Move if self.drag.is_some() || event.dx.hypot(event.dy) >= 6.0 => {
                let [stage_x, stage_y, _, _] = self.stage_rect.get();
                self.drag_offset
                    .set([x - stage_x + 10.0, y - stage_y + 10.0]);
                if self.drag == Some((payload, over)) {
                    tx.live_only();
                } else {
                    self.drag = Some((payload, over));
                    tx.instant();
                }
            }
            Phase::Up => {
                let dragged = self.drag.take().is_some();
                if !event.cancelled()
                    && (if dragged {
                        over
                    } else {
                        event.dx.hypot(event.dy) < 6.0
                    })
                {
                    self.receive(payload, tx);
                } else if dragged {
                    tx.instant();
                }
            }
            _ => tx.live_only(),
        }
    }
}

pub(crate) fn story() -> Story<Fixture> {
    let names = INVENTORY.1;
    Story::from_real(INVENTORY.0, Fixture::new, view)
        .stage(Stage::Center)
        .poll(Fixture::poll)
        .variant(names[0], |_| {})
        .variant(names[1], |s| s.add(Drop::Pdf, Status::Sending, None))
        .variant(names[2], |s| s.add(Drop::Link, Status::Extracting, None))
        .variant(names[3], |s| {
            s.online = false;
            s.add(Drop::Pdf, Status::Offline, None);
        })
        .variant(names[4], |s| s.add(Drop::Pdf, Status::Failed, None))
        .variant(names[5], |s| {
            s.research_visible = false;
            s.add(Drop::Link, Status::Sending, None);
        })
        .variant(names[6], |s| s.add(Drop::Batch, Status::Sending, None))
        .variant(names[7], |s| s.notice = Some(Notice::Rejected))
}

fn view(s: &Fixture, cx: &mut Cx<Fixture>) -> El {
    let theme = ResolvedTheme::get(s.render.appearance.settings, cx.system_dark());
    cx.foreground(theme.colors.text);
    let width = cx.layout_size(STAGE).map_or(780.0, |[width, _]| width);
    let available = (width - PAD * 2.0).max(1.0);
    let columns = if s.list {
        1
    } else {
        crate::gallery::columns(available)
    };
    let tile_width = ((available - (columns - 1) as f32 * GAP) / columns as f32)
        .floor()
        .max(1.0);
    let over = s.drag.is_some_and(|(_, over)| over);
    let mut tiles = row().w_full().flex_wrap().items_start().gap(GAP);
    if s.research_visible {
        for import in &s.imports {
            for &sample in import.payload.samples() {
                tiles = tiles.child(tile(s, sample, Some(import), tile_width, theme));
            }
        }
        tiles = tiles.child(tile(s, Sample::Notes, None, tile_width, theme));
    }
    tiles = tiles.child(tile(s, Sample::Slides, None, tile_width, theme));

    let workspace = if s.research_visible {
        DESTINATION
    } else {
        "Reading"
    };
    let viewport = col()
        .key(VIEWPORT)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .drawn_rect_into(&s.library_rect)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().padding(PAD).gap(GAP).child(tiles));
    let workspace_header = row()
        .w_full()
        .px(PAD)
        .pt(PAD)
        .center_y()
        .gap(8.0)
        .child(
            text(workspace)
                .role("heading")
                .font(theme.type_.section)
                .color(theme.colors.heading)
                .grow(1.0),
        )
        .child(
            Button::new(if s.research_visible {
                "Reading"
            } else {
                DESTINATION
            })
            .variant(ButtonVariant::Ghost)
            .on_press_tx(|s: &mut Fixture, tx| s.show_workspace(!s.research_visible, tx))
            .build(&theme.kit)
            .key("drop-switch-workspace"),
        )
        .child(
            Button::new(if s.list { "Gallery" } else { "List" })
                .variant(ButtonVariant::Ghost)
                .on_press_tx(|s: &mut Fixture, tx| {
                    s.list = !s.list;
                    tx.scroll_to_instant(VIEWPORT, 0.0, 0.0);
                    tx.instant();
                })
                .build(&theme.kit)
                .key("drop-switch-layout"),
        );

    col()
        .key(STAGE)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme.colors.page)
        .clip_rounded(0.0)
        .drawn_rect_into(&s.stage_rect)
        .child(
            col()
                .w_full()
                .padding(PAD)
                .gap(8.0)
                .fill(theme.surface.inset)
                .child(
                    text("Drag a sample into the Library or click to drop it.")
                        .font(theme.type_.caption)
                        .color(theme.colors.muted)
                        .wrap(),
                )
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(8.0)
                        .center_y()
                        .children(
                            [Drop::Pdf, Drop::Link, Drop::Batch]
                                .map(|payload| sample_button(payload, s, theme)),
                        )
                        .child(
                            Button::new(if s.online { "Go offline" } else { "Go online" })
                                .variant(ButtonVariant::Ghost)
                                .on_press_tx(Fixture::toggle_connection)
                                .build(&theme.kit)
                                .key("drop-connection"),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(workspace_header)
                .child(viewport)
                .children(over.then(|| {
                    el().key("drop-target")
                        .pin(Some(4.0), Some(4.0), Some(4.0), Some(4.0))
                        .border(1.0, theme.colors.accent.alpha(0.65))
                        .radius(theme.radius.md)
                        .inert()
                        .a11y_hidden()
                        .child(
                            text("Drop to save to Research")
                                .key("drop-destination-label")
                                .pin(None, Some(49.0), Some(PAD), None)
                                .px(10.0)
                                .py(5.0)
                                .radius(theme.radius.md)
                                .fill(theme.colors.accent_soft)
                                .font(theme.type_.caption_medium)
                                .color(theme.colors.text),
                        )
                })),
        )
        .children(s.drag.map(|(payload, _)| {
            surfaces::overlay(row().px(10.0).py(6.0).gap(7.0).center_y(), theme)
                .key("drop-carry")
                .pin(Some(0.0), Some(0.0), None, None)
                .live_offset(&s.drag_offset)
                .inert()
                .a11y_hidden()
                .child(icon(payload.samples()[0].glyph(), 15.0).color(theme.colors.muted))
                .child(
                    text(payload.label())
                        .font(theme.type_.caption_medium)
                        .color(theme.colors.text),
                )
        }))
        .children(toast(s, available, theme, cx.is_reduced_motion()))
}

fn sample_button(payload: Drop, s: &Fixture, theme: &ResolvedTheme) -> El {
    Button::new(payload.label())
        .variant(ButtonVariant::Neutral)
        .build(&theme.kit)
        .key(payload.key())
        .cursor(Cursor::Grab)
        .opacity(if s.drag.is_some_and(|(dragged, _)| dragged == payload) {
            0.45
        } else {
            1.0
        })
        .on_drag(move |s: &mut Fixture, event, tx| s.drag(payload, event, tx))
        .on_key(move |s: &mut Fixture, event, tx| {
            if event.key == Key::Enter || matches!(&event.key, Key::Text(text) if text == " ") {
                if !tx.key_repeat() {
                    s.receive(payload, tx);
                }
                true
            } else {
                false
            }
        })
}

fn tile(
    s: &Fixture,
    sample: Sample,
    import: Option<&Import>,
    width: f32,
    theme: &ResolvedTheme,
) -> El {
    let (source_id, filename, title, _) = sample.content();
    let id = import.map_or(0, |import| import.id);
    let status = import.map_or(Status::Ready, |import| import.status);
    let display_title = if status == Status::Ready {
        title
    } else {
        filename
    };
    let metadata = if sample == Sample::Link {
        "example.com"
    } else {
        filename
    };
    let document = Document {
        id: source_id.into(),
        title: title.into(),
        kind: if sample == Sample::Link {
            "web_article"
        } else {
            "text_document"
        }
        .into(),
        source_key: "sample".into(),
        source_url: (sample == Sample::Link).then(|| "https://example.com/slow-reading".into()),
        ..Document::default()
    };
    let key = format!("drop-item-{id}-{source_id}");
    let base = col()
        .key(key.clone())
        .w(width)
        .h(if s.list { 72.0 } else { CARD_HEIGHT })
        .role("listitem")
        .label(display_title);

    if status == Status::Ready && !s.list {
        return base.child(gallery::source_card_face(
            &s.render, &document, width, false, theme, None,
        ));
    }

    let status_line = if status == Status::Ready {
        text(metadata)
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .truncate()
    } else {
        processing::status(
            &format!("{key}-status"),
            status.label(sample),
            status.phase(),
            theme,
        )
    };
    let retry = (status == Status::Failed).then(|| {
        Button::new("Retry")
            .variant(ButtonVariant::Ghost)
            .on_press_tx(move |s: &mut Fixture, tx| s.retry(id, tx))
            .build(&theme.kit)
            .key(format!("{key}-retry"))
    });
    let title = text(display_title)
        .key("drop-item-title")
        .w_full()
        .font(theme.type_.row_title)
        .color(theme.colors.text)
        .truncate();
    let glyph = icon(sample.glyph(), if s.list { 20.0 } else { 28.0 })
        .color(theme.colors.muted)
        .a11y_hidden();
    let face = if s.list {
        row()
            .w_full()
            .h_full()
            .px(12.0)
            .gap(12.0)
            .center_y()
            .child(glyph)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(title)
                    .child(status_line),
            )
            .children(retry)
    } else {
        col()
            .w_full()
            .h_full()
            .padding(12.0)
            .gap(12.0)
            .child(title)
            .child(
                el().w_full()
                    .grow(1.0)
                    .radius(theme.radius.md)
                    .fill(theme.surface.inset)
                    .center()
                    .child(glyph),
            )
            .child(
                row()
                    .w_full()
                    .h(30.0)
                    .gap(6.0)
                    .center_y()
                    .child(status_line)
                    .children(retry),
            )
    };
    base.child(surfaces::panel(face, theme))
}

fn toast(s: &Fixture, available: f32, theme: &ResolvedTheme, reduced_motion: bool) -> Option<El> {
    let (title, detail, phase, action) = match s.notice.as_ref()? {
        Notice::Import(id) => {
            let import = s.imports.iter().find(|import| import.id == *id)?;
            let id = *id;
            let sample = import.payload.samples()[0];
            let title = match import.payload {
                Drop::Batch => "3 files",
                _ => sample.content().1,
            };
            let action = if import.status == Status::Failed {
                Button::new("Retry").on_press_tx(move |s: &mut Fixture, tx| s.retry(id, tx))
            } else {
                Button::new("Show")
                    .on_press_tx(move |s: &mut Fixture, tx| s.reveal_import(id, sample, tx))
            };
            let action = action
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .build(&theme.kit)
                .label(if import.status == Status::Failed {
                    "Retry upload"
                } else {
                    "Show in Library"
                })
                .key("drop-toast-action");
            (
                title,
                import.status.label(sample),
                import.status.phase(),
                Some(action),
            )
        }
        Notice::Rejected => (
            "Couldn’t add archive.zip",
            "This file type isn’t supported.",
            processing::Phase::Failed,
            None,
        ),
    };
    Some(super::import_feedback::toast::<Fixture>(
        "drop-progress-toast",
        title,
        detail,
        phase,
        action,
        available,
        PAD,
        theme,
        reduced_motion,
        Fixture::dismiss_notice,
    ))
}
