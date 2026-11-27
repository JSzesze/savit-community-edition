//! Native layout acceptance for passage-linked notes, independent of snapshots.
use super::*;
use crate::reader_settings::{ReaderSettings, TextSize};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(0.3);
    rt.frame(0.0);
}

fn scene(dark: bool, size: (f32, f32), configure: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::annotations_scene(&mut state);
    state.annotations.open = false;
    state.annotations.selected = None;
    configure(&mut state);
    let mut rt = Runtime::new(state, view, size, Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    settle(&mut rt);
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

fn with_second_note(state: &mut State) {
    let mut note = state.annotations.items[0].notes[0].clone();
    note.id = "note-two".into();
    note.client_id = "preview-note-two".into();
    note.text = "Return to this connection when reviewing the source.".into();
    state.annotations.items[1].notes.push(note);
}

#[test]
fn wide_reader_places_attached_notes_at_their_passages_without_opening_an_editor() {
    for dark in [false, true] {
        let rt = scene(dark, (1600.0, 900.0), |_| {});
        let mark = rect(&rt, "annotation-mark-one");
        let card = rect(&rt, "margin-note-mark-one");
        let article = rect(&rt, "source-article");
        assert!(
            (card[1] - mark[1]).abs() <= 1.0,
            "note {card:?} must start beside its passage {mark:?}"
        );
        assert!(card[0] >= article[0] + article[2] + 15.0);
        assert!(rt.find("annotation-note-input").is_none());
        assert!(rt.find("annotations-sidebar").is_none());
        assert!(rt.find("notes-toggle").is_some());
    }
}

#[test]
fn closing_the_source_list_centers_the_article_and_uses_spare_space_for_notes() {
    for width in [1250.0, 1500.0] {
        let mut rt = scene(true, (width, 900.0), |_| {});
        let windowed = rect(&rt, "source-article");
        assert!(rt.find("margin-note-mark-one").is_some());

        rt.update(|state, tx| {
            state.shell.sources.set_open(false);
            tx.instant();
        });
        settle(&mut rt);
        let article = rect(&rt, "source-article");
        let flow = rect(&rt, "source-flow");
        let theme = crate::theme::ResolvedTheme::get(rt.state.appearance.settings, true);
        let left = flow[0] + super::reader::left_inset(theme);
        let right = flow[0] + flow[2] - theme.space.reader_x;
        assert_eq!(article[2], rt.state.appearance.reader.width.points());
        assert!(
            (article[0] + article[2] / 2.0 - (left + right) / 2.0).abs() <= 1.0,
            "at {width}pt: article {article:?}, windowed {windowed:?}, flow {flow:?}, padded span {left}..{right}"
        );
        if width == 1500.0 {
            let note = rect(&rt, "margin-note-mark-one");
            let passage = rect(&rt, "annotation-mark-one");
            assert!((note[1] - passage[1]).abs() <= 1.0);
            assert!(note[0] >= article[0] + article[2] + 24.0);
            assert!(note[0] + note[2] <= width);
        } else {
            assert!(rt.find("margin-note-mark-one").is_none());
            assert!(rt.find("notes-toggle").is_some());
        }

        rt.update(|state, _| state.annotations.items[0].notes.clear());
        settle(&mut rt);
        assert_eq!(rect(&rt, "source-article"), article);

        rt.update(|state, tx| {
            state.shell.sources.set_open(true);
            tx.instant();
        });
        settle(&mut rt);
        assert_eq!(rect(&rt, "source-article"), windowed);
    }
}

#[test]
fn notes_on_nearby_passages_stack_without_covering_each_other() {
    for dark in [false, true] {
        let rt = scene(dark, (1600.0, 900.0), |state| {
            with_second_note(state);
            // Two distinct passages on the same line deliberately crowd the margin.
            let quote = "a conversation";
            let start = state.reader.sources["one"].1.find(quote).unwrap();
            let second = &mut state.annotations.items[1];
            second.anchor.start = start;
            second.anchor.end = start + quote.len();
            second.anchor.order = start;
            second.anchor.exact = quote.into();
            second.anchor.quote = quote.into();
            // Cached receipts need not arrive in reading order.
            state.annotations.items.reverse();
        });
        let first_mark = rect(&rt, "annotation-mark-one");
        let second_mark = rect(&rt, "annotation-mark-two");
        let first = rect(&rt, "margin-note-mark-one");
        let second = rect(&rt, "margin-note-mark-two");
        assert!((first_mark[1] - second_mark[1]).abs() < first[3]);
        assert!(
            second[1] >= first[1] + first[3] + 15.0,
            "nearby notes must not overlap: {first:?}, {second:?}"
        );
        assert!((first[1] - first_mark[1]).abs() <= 1.0);
    }
}

#[test]
fn margin_notes_scroll_with_the_source_and_clip_at_the_reader_viewport() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1600.0, 760.0), |state| {
            state.reader.sources.get_mut("one").unwrap().1.push_str(
                &"\n\nA longer paragraph keeps the article scrollable for reading and review."
                    .repeat(160),
            );
            state.update_source();
        });
        let before_mark = rect(&rt, "annotation-mark-one");
        let before_card = rect(&rt, "margin-note-mark-one");
        rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, 100.0));
        settle(&mut rt);
        let mark = rect(&rt, "annotation-mark-one");
        let card = rect(&rt, "margin-note-mark-one");
        assert!(before_mark[1] - mark[1] > 90.0);
        assert!(
            ((before_card[1] - card[1]) - (before_mark[1] - mark[1])).abs() <= 1.0,
            "passage and attached note must move together"
        );
        assert!((card[1] - mark[1]).abs() <= 1.0);
        rt.update(|_, tx| tx.scroll_to_instant("source-scroll-one", 0.0, 1000.0));
        settle(&mut rt);
        let viewport = rect(&rt, "source-scroll-one");
        let card = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("margin-note-mark-one") && !e.exiting)
            .unwrap();
        assert!(card.rect[1] + card.rect[3] < viewport[1]);
        assert!(
            card.visible[2] <= 0.0 || card.visible[3] <= 0.0,
            "a scrolled-away note must clip instead of floating over the toolbar: {:?}",
            card.visible
        );
    }
}

#[test]
fn changing_reading_text_size_reanchors_notes_after_markdown_reflows() {
    for dark in [false, true] {
        let mut rt = scene(dark, (1600.0, 900.0), with_second_note);
        let before = rect(&rt, "annotation-mark-two");
        let source = rt.state.reader.sources.clone();
        rt.update(|state, tx| {
            state.set_reader_settings(
                ReaderSettings {
                    text_size: TextSize::ExtraLarge,
                    ..state.appearance.reader
                },
                tx,
            );
        });
        settle(&mut rt);
        let mark = rect(&rt, "annotation-mark-two");
        let card = rect(&rt, "margin-note-mark-two");
        assert!(
            (before[1] - mark[1]).abs() >= 10.0,
            "fixture must exercise paragraph reflow"
        );
        assert!(
            (card[1] - mark[1]).abs() <= 1.0,
            "note {card:?} must follow reflowed passage {mark:?}"
        );
        assert_eq!(rt.state.reader.sources, source);
    }
}

#[test]
fn narrow_reader_keeps_notebook_available_without_squeezing_in_a_margin() {
    for dark in [false, true] {
        let mut rt = scene(dark, (780.0, 560.0), |_| {});
        assert!(rt.find("annotation-margin").is_none());
        assert!(rt.find("margin-note-mark-one").is_none());
        settle(&mut rt);
        let (x, y) = rt.find("notes-toggle").expect("Notebook remains reachable");
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert!(rt.find("annotations-sidebar").is_some());
        assert!(rt.find("annotation-quote-mark-one").is_some());
        assert!(rt.find("annotation-note-input").is_none());
        assert!(rt.find("annotation-margin").is_none());
    }
}

#[test]
fn opening_a_margin_note_keeps_the_margin_and_notebook_independent() {
    let mut rt = scene(false, (1600.0, 900.0), |_| {});
    let source = rt.state.reader.sources.clone();
    let article = rect(&rt, "source-article");
    let (x, y) = rt.find("margin-note-mark-one").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.annotations.selected.as_deref(), Some("mark-one"));
    assert!(rt.state.annotations.attached_open);
    assert!(!rt.state.annotations.open);
    assert!(rt.find("annotations-sidebar").is_none());
    assert!(rt.find("attached-note-card").is_some());
    assert!(rt.find("annotation-note-input").is_some());
    assert_eq!(
        rt.state.annotations.draft.text,
        rt.state.annotations.items[0].notes[0].text
    );
    assert!(
        rt.find("attached-note-quote").is_none(),
        "the note lens does not repeat a quote or card header"
    );
    assert!(rt.find("annotation-margin").is_some());
    assert_eq!(rect(&rt, "source-article")[0], article[0]);
    assert_eq!(rect(&rt, "source-article")[2], article[2]);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(!rt.state.annotations.attached_open);
    assert!(rt.find("annotations-sidebar").is_none());
    assert!(rt.find("margin-note-mark-one").is_some());
    assert_eq!(rt.state.reader.sources, source);
}
