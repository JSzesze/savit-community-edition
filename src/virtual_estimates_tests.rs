//! The per-row estimate extension is verified against an eager Runtime layout.
use rune::{Cx, El, Env, GrowthSpec, Runtime, ScrollSpec, col, el};
use std::rc::Rc;

#[derive(Clone)]
struct Row {
    key: String,
    height: f32,
}

struct Probe {
    rows: Vec<Row>,
    estimates: Rc<[f32]>,
    virtualized: bool,
    restore: Option<f32>,
}

fn row(row: &Row) -> El {
    el().key(&row.key).w_full().h(row.height)
}

fn view(state: &Probe, _: &mut Cx<Probe>) -> El {
    let mut rows = col()
        .key("estimate-rows")
        .w_full()
        .padding(7.0)
        .gap(3.0)
        .growth(GrowthSpec::default());
    if state.virtualized {
        rows = rows
            .virtual_rows(
                state.rows.len(),
                40.0,
                |state: &Probe, index| state.rows[index].key.as_str().into(),
                |state: &Probe, index| row(&state.rows[index]),
            )
            .virtual_row_estimates(state.estimates.clone());
    } else {
        rows = rows.children(state.rows.iter().map(row));
        if state.rows.is_empty() {
            rows = rows.child(rune::text("No sources"));
        }
    }
    if state.restore.is_some() {
        rows = rows.on_layout_tx(|state: &mut Probe, _, tx| {
            if let Some(offset) = state.restore.take() {
                tx.scroll_to_instant("estimate-scroll", 0.0, offset);
            }
        });
    }
    col()
        .key("estimate-scroll")
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
}

fn probe(virtualized: bool, offset: f32) -> Runtime<Probe> {
    let rows: Vec<_> = (0..600)
        .map(|index| Row {
            key: format!("estimate-row-{index}"),
            height: if index % 17 == 0 {
                24.0
            } else if index % 3 == 0 {
                39.0
            } else {
                68.0
            },
        })
        .collect();
    let estimates = rows.iter().map(|row| row.height).collect::<Vec<_>>().into();
    let mut runtime = Runtime::new(
        Probe {
            rows,
            estimates,
            virtualized,
            restore: Some(offset),
        },
        view,
        (240.0, 240.0),
        Env::new(true, 2.0),
    );
    runtime.frame(0.0);
    runtime
}

fn visible(runtime: &Runtime<Probe>) -> Vec<(String, [f32; 4])> {
    runtime
        .elements()
        .into_iter()
        .filter_map(|element| {
            let key = element.key?;
            (key.starts_with("estimate-row-") && element.visible[3] > 0.0 && !element.exiting)
                .then_some((key, element.rect))
        })
        .collect()
}

fn assert_visible_matches(eager: &Runtime<Probe>, virtualized: &Runtime<Probe>) {
    let eager = visible(eager);
    let window = visible(virtualized);
    assert_eq!(
        eager.len(),
        window.len(),
        "visible rows: {eager:?} vs {window:?}"
    );
    for ((eager_key, eager_rect), (window_key, window_rect)) in eager.iter().zip(&window) {
        assert_eq!(eager_key, window_key);
        assert!(
            eager_rect
                .iter()
                .zip(window_rect)
                .all(|(a, b)| (a - b).abs() < 0.05),
            "{eager_key}: {eager_rect:?} vs {window_rect:?}"
        );
    }
}

#[test]
fn mixed_known_heights_restore_cold_offsets_and_reveal_distant_rows_exactly() {
    let mut eager = probe(false, 17_123.25);
    let mut window = probe(true, 17_123.25);
    assert_visible_matches(&eager, &window);
    assert!(
        window.elements().len() < 80,
        "the distant restore stays virtual"
    );
    for runtime in [&mut eager, &mut window] {
        runtime.frame(1.0 / 60.0);
        runtime.update(|_, tx| {
            tx.scroll_into_view("estimate-row-589");
            tx.instant();
        });
        runtime.frame(0.0);
    }
    assert_visible_matches(&eager, &window);
    assert!(
        window.find("estimate-row-589").is_some(),
        "visible rows: {:?}; mounted {:?}",
        visible(&window),
        window
            .elements()
            .iter()
            .filter_map(|e| e.key.clone())
            .collect::<Vec<_>>()
    );
    assert!(window.elements().len() < 80);
}

#[test]
fn changed_authored_heights_replace_stale_offscreen_measurements() {
    let mut eager = probe(false, 0.0);
    let mut window = probe(true, 0.0);
    // Measure the first rows, then leave them unmounted before changing them.
    for runtime in [&mut eager, &mut window] {
        runtime.update(|_, tx| {
            tx.scroll_into_view("estimate-row-200");
            tx.instant();
        });
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            for row in state.rows.iter_mut().take(12) {
                row.height += 30.0;
            }
            state.estimates = state
                .rows
                .iter()
                .map(|row| row.height)
                .collect::<Vec<_>>()
                .into();
            tx.scroll_into_view("estimate-row-500");
            tx.instant();
        });
        runtime.frame(0.0);
    }
    assert_visible_matches(&eager, &window);
    let offset = |runtime: &Runtime<Probe>| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("estimate-row-500"))
            .unwrap()
            .scrolled[1]
    };
    assert!(
        (offset(&eager) - offset(&window)).abs() < 0.05,
        "changed offscreen row heights must contribute to the exact distant offset"
    );
}

#[test]
fn invalid_estimates_fall_back_without_changing_scalar_virtualization() {
    for hints in [
        Rc::<[f32]>::from(vec![0.0; 600]),
        Rc::from([f32::NAN, -1.0, f32::INFINITY]),
    ] {
        let make = |virtualized| {
            let rows: Vec<_> = (0..600)
                .map(|index| Row {
                    key: format!("estimate-row-{index}"),
                    height: 40.0,
                })
                .collect();
            let mut runtime = Runtime::new(
                Probe {
                    rows,
                    estimates: hints.clone(),
                    virtualized,
                    restore: Some(15_123.25),
                },
                view,
                (240.0, 240.0),
                Env::new(true, 2.0),
            );
            runtime.frame(0.0);
            runtime
        };
        let eager = make(false);
        let window = make(true);
        assert_visible_matches(&eager, &window);
        assert!(window.elements().len() < 80);
    }
}

#[test]
fn a_virtual_stack_can_show_a_plain_empty_state_and_become_virtual_again() {
    let mut runtime = probe(true, 0.0);
    let saved_rows = runtime.state.rows.clone();
    runtime.update(|state, tx| {
        state.rows.clear();
        state.virtualized = false;
        tx.instant();
    });
    runtime.frame(1.0 / 60.0);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("No sources"))
    );
    runtime.update(|state, tx| {
        state.rows = saved_rows;
        state.virtualized = true;
        tx.instant();
    });
    runtime.frame(1.0 / 60.0);
    assert!(runtime.find("estimate-row-0").is_some());
    assert!(runtime.elements().len() < 80);
}

#[test]
fn measured_heights_override_equivalent_reallocated_approximate_estimates() {
    let mut eager = probe(false, 0.0);
    let mut window = probe(true, 0.0);
    for runtime in [&mut eager, &mut window] {
        runtime.update(|state, tx| {
            let mut hints = state.estimates.to_vec();
            hints[0] = 10.0; // Authored estimate is deliberately smaller than actual 24pt.
            state.estimates = hints.into();
            tx.instant();
        });
        runtime.frame(1.0 / 60.0); // Actual first-row measurement wins.
        runtime.update(|_, tx| {
            tx.scroll_into_view("estimate-row-500");
            tx.instant();
        });
        runtime.frame(1.0 / 60.0);
        runtime.update(|state, tx| {
            state.estimates = state.estimates.to_vec().into();
            tx.scroll_into_view("estimate-row-550");
            tx.instant();
        });
        runtime.frame(1.0 / 60.0);
    }
    assert_visible_matches(&eager, &window);
    let offset = |runtime: &Runtime<Probe>| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("estimate-row-550"))
            .unwrap()
            .scrolled[1]
    };
    assert!(
        (offset(&eager) - offset(&window)).abs() < 0.05,
        "an offscreen measured row must retain its actual height when hint values do not change"
    );
}
