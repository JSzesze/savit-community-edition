//! Let the lifted cards return to the grid without changing selection or membership.
use super::{CARD_HEIGHT, Carry, Sample, card_face};
use crate::theme::ResolvedTheme;
use rune::{El, Live, Spring, Transition, Tx, el};
use std::time::Duration;

const RETURN_TIME: f64 = 0.34;
const RETURN_SPRING: Spring = Spring::new(0.27, 0.0);

pub(super) struct DragReturn {
    cards: Vec<ReturningCard>,
    end: Option<f64>,
    handoff_until: f64,
}

struct ReturningCard {
    document: usize,
    width: f32,
    position: Live<[f32; 2]>,
    scale: Live<f32>,
    target: [f32; 2],
    drawn: Live<[f32; 4]>,
}

impl DragReturn {
    pub(super) fn new(sample: &Sample, carry: Carry, now: f64) -> Option<Self> {
        let [stage_x, stage_y, _, _] = sample.stage_bounds.get();
        let cards: Vec<_> = carry
            .documents()
            .filter_map(|document| {
                let [x, y, preview_width, _] = sample.preview_bounds[document].get();
                let [home_x, home_y, width, _] = sample.card_bounds[document].get();
                (preview_width > 0.0 && width > 0.0).then(|| ReturningCard {
                    document,
                    width,
                    position: Live::new([x - stage_x, y - stage_y]),
                    scale: Live::new(preview_width / width),
                    target: [home_x - stage_x, home_y - stage_y],
                    drawn: Live::new([0.0; 4]),
                })
            })
            .collect();
        (!cards.is_empty()).then_some(Self {
            cards,
            end: None,
            handoff_until: now + 0.10,
        })
    }

    pub(super) fn contains(&self, document: usize) -> bool {
        self.cards.iter().any(|card| card.document == document)
    }

    /// Wait for the handoff frame before retargeting the copies from their painted positions.
    pub(super) fn finished(
        &mut self,
        now: f64,
        stage: [f32; 4],
        homes: &[Live<[f32; 4]>],
        tx: &mut Tx,
    ) -> bool {
        if let Some(end) = self.end {
            if now >= end {
                return true;
            }
            for card in &mut self.cards {
                let [x, y, width, _] = homes[card.document].get();
                if (width - card.width).abs() > 1.0 {
                    return true;
                }
                let target = [x - stage[0], y - stage[1]];
                if target != card.target {
                    card.target = target;
                    card.position.set(target);
                }
            }
            tx.wake_at(end);
        } else if self.cards.iter().any(|card| card.drawn.get()[2] > 0.0) {
            for card in &self.cards {
                card.position.set(card.target);
                card.scale.set(1.0);
            }
            let end = now + RETURN_TIME;
            self.end = Some(end);
            tx.wake_at(end);
        } else if now >= self.handoff_until {
            return true;
        } else {
            tx.wake_after(Duration::ZERO);
        }
        false
    }

    pub(super) fn view(&self, sample: &Sample, theme: &ResolvedTheme) -> El {
        el().key("grouping-drag-return")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .inert()
            .a11y_hidden()
            .transition(Transition::none())
            .children(self.cards.iter().rev().map(|card| {
                el().key(format!("grouping-return-card-{}", card.document))
                    .pin(Some(0.0), Some(0.0), None, None)
                    .size(card.width, CARD_HEIGHT)
                    .origin(0.0, 0.0)
                    .live_offset(card.position.smooth(RETURN_SPRING))
                    .live_scale(card.scale.smooth(RETURN_SPRING))
                    .drawn_rect_into(&card.drawn)
                    .child(card_face(sample, card.document, card.width, theme))
            }))
    }
}
