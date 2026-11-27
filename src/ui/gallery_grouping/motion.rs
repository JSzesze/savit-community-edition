//! Group in the drop slot, then let the gallery close the vacated slots.
use super::{CARD_HEIGHT, Carry, PREVIEW_SPREAD, Sample, Tile, card_face};
use crate::{
    theme::ResolvedTheme,
    ui::gallery_collections::{PAPER_POSES, PAPER_SCALE, folder_pocket},
};
use rune::{AnimExt, Curve, Easing, El, Live, Spring, Transition, Tx, el};
use std::time::Duration;

const CARD_TRAVEL: f32 = 0.68;
const POCKET_DELAY: f32 = 0.36;
const POCKET_TRAVEL: f32 = 0.28;
const COMPACT_AFTER: f64 = 0.72;

const PICKUP_GATHER: f64 = 0.62;
const PICKUP_SPRING: Spring = Spring::new(PICKUP_GATHER as f32, 0.0);
const FOLLOW_SPRING: Spring = Spring::new(0.14, 0.0);

pub(super) struct DragPickup {
    phase: PickupPhase,
    pub(super) followers: Vec<PickupFollower>,
}

#[derive(Clone, Copy)]
enum PickupPhase {
    WaitingForPaint,
    Gathering { until: f64 },
    Following,
}

pub(super) struct PickupFollower {
    pub(super) document: usize,
    pub(super) position: Live<[f32; 2]>,
}

impl DragPickup {
    pub(super) fn new(sample: &Sample, carry: Carry) -> Self {
        let [stage_x, stage_y, _, _] = sample.stage_bounds.get();
        let followers: Vec<_> = carry
            .documents()
            .skip(1)
            .map(|document| {
                let [x, y, _, _] = sample.card_bounds[document].get();
                PickupFollower {
                    document,
                    position: Live::new([x - stage_x, y - stage_y]),
                }
            })
            .collect();
        let phase = if followers.is_empty() || sample.reduced_motion.get() {
            PickupPhase::Following
        } else {
            PickupPhase::WaitingForPaint
        };
        Self { phase, followers }
    }

    pub(super) fn retarget(&self, pointer: [f32; 2], grab: [f32; 2]) {
        if matches!(self.phase, PickupPhase::WaitingForPaint) {
            return;
        }
        for (index, follower) in self.followers.iter().enumerate() {
            let spread = (index + 1) as f32 * PREVIEW_SPREAD;
            follower
                .position
                .set([pointer[0] - grab[0] + spread, pointer[1] - grab[1] + spread]);
        }
    }

    pub(super) fn poll(
        &mut self,
        now: f64,
        drawn: bool,
        pointer: [f32; 2],
        grab: [f32; 2],
        tx: &mut Tx,
    ) -> bool {
        match self.phase {
            PickupPhase::WaitingForPaint if drawn => {
                let until = now + PICKUP_GATHER;
                self.phase = PickupPhase::Gathering { until };
                self.retarget(pointer, grab);
                tx.wake_at(until);
            }
            PickupPhase::WaitingForPaint => tx.wake_after(Duration::ZERO),
            PickupPhase::Gathering { until } if now >= until => {
                self.phase = PickupPhase::Following;
                // Keep the existing motion track. The faster spring takes effect on the next retarget.
                tx.animated();
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn spring(&self) -> Spring {
        match self.phase {
            PickupPhase::WaitingForPaint | PickupPhase::Gathering { .. } => PICKUP_SPRING,
            PickupPhase::Following => FOLLOW_SPRING,
        }
    }
}

const FORCE_HOLD: Duration = Duration::from_millis(55);
const FORCE_LIMIT: f32 = 28.0;
pub(super) const FORCE_SPRING: Spring = Spring::new(0.13, 0.0);
pub(super) const FORCE_RETURN: Spring = Spring::new(0.19, 0.0);

pub(super) struct DragForce {
    previous: ([f32; 2], f64),
    pub(super) scale: Live<f32>,
}

impl Default for DragForce {
    fn default() -> Self {
        Self {
            previous: ([0.0; 2], 0.0),
            scale: Live::new(1.0),
        }
    }
}

impl DragForce {
    pub(super) fn reset(&mut self, point: [f32; 2], now: f64) {
        self.previous = (point, now);
        self.scale.snap(1.0);
    }

    pub(super) fn sample(&mut self, point: [f32; 2], now: f64) {
        let (previous, previous_time) = std::mem::replace(&mut self.previous, (point, now));
        let delta = [point[0] - previous[0], point[1] - previous[1]];
        let distance = delta[0].hypot(delta[1]);
        if distance < 0.5 {
            return;
        }
        let elapsed = (now - previous_time).clamp(1.0 / 120.0, 1.0 / 30.0) as f32;
        let reaction = (0.024 / elapsed).min(FORCE_LIMIT / distance);
        let strength = distance * reaction / FORCE_LIMIT;
        self.scale.pulse(1.0 - 0.035 * strength, 1.0, FORCE_HOLD);
    }
}

pub(super) struct GroupingMotion {
    pub(super) folder: usize,
    pub(super) slots: Vec<Option<Tile>>,
    width: f32,
    previous_count: usize,
    drawn: Live<[f32; 4]>,
    started: Option<f64>,
    origins: Vec<Option<PaperPose>>,
}

#[derive(Clone, Copy)]
struct PaperPose {
    position: [f32; 2],
    scale: f32,
    angle: f32,
}

impl PaperPose {
    fn in_pocket(width: f32, depth: usize) -> Self {
        let (left, right, top, angle, _) = PAPER_POSES[depth];
        let available = (width - left - right).max(1.0);
        let scale = (available / width).min(PAPER_SCALE);
        let (sin, cos) = angle.sin_cos();
        let (cx, cy) = (width * scale * 0.5, CARD_HEIGHT * scale * 0.5);
        // Translate the centre-pivot pose for the flying card's top-left anchor.
        let position = [
            left + available * 0.5 - (cx * cos - cy * sin),
            top + cy - (cx * sin + cy * cos),
        ];
        Self {
            position,
            scale,
            angle,
        }
    }
}

impl GroupingMotion {
    pub(super) fn new(
        sample: &Sample,
        folder: usize,
        target: Tile,
        members: &[usize],
        previous_count: usize,
    ) -> Self {
        let [stage_x, stage_y, _, _] = sample.stage_bounds.get();
        let [x, y, width, _] = sample.bounds(target).get();
        let [pointer_x, pointer_y] = sample.drag_pointer.get();
        let [grab_x, grab_y] = sample.pickup_grab;
        // Keep the original layout until the pocket has closed. Removed cards get empty slots.
        let slots = sample
            .gallery_slots()
            .into_iter()
            .map(|slot| match slot {
                Some(tile) if tile == target => Some(Tile::Folder(folder)),
                Some(Tile::Card(document)) if members.contains(&document) => None,
                _ => slot,
            })
            .collect();
        let origins = members
            .iter()
            .copied()
            .enumerate()
            .map(|(depth, document)| {
                if depth < previous_count {
                    return None;
                }
                let [px, py, drawn_width, _] = sample.preview_bounds[document].get();
                let (position, scale) = if Tile::Card(document) == target {
                    ([0.0, 0.0], 1.0)
                } else if drawn_width > 0.0 {
                    ([px - x, py - y], drawn_width / width)
                } else {
                    let [px, py] = sample
                        .drag_pickup
                        .as_ref()
                        .and_then(|pickup| {
                            pickup
                                .followers
                                .iter()
                                .find(|card| card.document == document)
                        })
                        .map_or([pointer_x - grab_x, pointer_y - grab_y], |card| {
                            card.position.get()
                        });
                    ([px + stage_x - x, py + stage_y - y], 1.0)
                };
                Some(PaperPose {
                    position,
                    scale,
                    angle: 0.0,
                })
            })
            .collect();
        Self {
            folder,
            slots,
            width,
            previous_count,
            drawn: Live::new([0.0; 4]),
            started: None,
            origins,
        }
    }

    pub(super) fn width_changed(&self, width: f32) -> bool {
        width > 0.0 && (width - self.width).abs() > 1.0
    }

    pub(super) fn start_when_drawn(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.started.is_some() {
            return false;
        }
        if self.drawn.get()[2] == 0.0 {
            tx.wake_after(std::time::Duration::ZERO);
            return false;
        }
        self.started = Some(now);
        tx.animated();
        tx.wake_at(now + COMPACT_AFTER);
        true
    }

    pub(super) fn finished(&self, now: f64) -> bool {
        self.started
            .is_some_and(|start| now >= start + COMPACT_AFTER)
    }
}

pub(super) fn folder_artwork(
    sample: &Sample,
    index: usize,
    width: f32,
    theme: &ResolvedTheme,
) -> (El, String) {
    let folder = &sample.folders[index];
    let arrival = sample
        .grouping_motion
        .as_ref()
        .filter(|motion| motion.folder == index);
    let starting = arrival.filter(|motion| motion.started.is_none());
    let new_pocket = starting.is_some_and(|motion| motion.previous_count == 0);
    let count = folder.members.len();
    let count_label = format!("{count} {}", if count == 1 { "source" } else { "sources" });
    let pocket = folder_pocket(&folder.name, &count_label, None, 16.0, theme)
        .key(format!("grouping-pocket-{index}"))
        .offset(0.0, if new_pocket { 16.0 } else { 0.0 })
        .offset_motion(travel(POCKET_TRAVEL).delay(POCKET_DELAY))
        .opacity(if new_pocket { 0.0 } else { 1.0 })
        .opacity_motion(travel(POCKET_TRAVEL).delay(POCKET_DELAY));

    // The same card nodes keep flying until they reach their resting preview poses.
    // Compacting the gallery does not remount them or replay an entrance on the pocket.
    let art = el()
        .key("grouping-collection-artwork")
        .w_full()
        .h_full()
        .transition(Transition::none())
        .children(
            folder
                .members
                .iter()
                .copied()
                .take(if arrival.is_some() {
                    count
                } else {
                    PAPER_POSES.len()
                })
                .enumerate()
                .rev()
                .map(|(depth, document)| {
                    let origin = starting.and_then(|motion| motion.origins[depth]);
                    let fits = depth < PAPER_POSES.len();
                    let pose = origin.unwrap_or_else(|| {
                        let mut pose =
                            PaperPose::in_pocket(width, depth.min(PAPER_POSES.len() - 1));
                        if !fits {
                            pose.position[1] += 48.0;
                        }
                        pose
                    });
                    let [x, y] = pose.position;
                    el().key(format!("collection-paper-{}", sample.document(document).id))
                        .pin(Some(0.0), Some(0.0), None, None)
                        .size(width, CARD_HEIGHT)
                        .origin(0.0, 0.0)
                        .offset(x, y)
                        .offset_motion(travel(CARD_TRAVEL))
                        .scale(pose.scale)
                        .scale_motion(travel(CARD_TRAVEL))
                        .rotate(pose.angle)
                        .rotate_motion(travel(CARD_TRAVEL))
                        .opacity(if fits || origin.is_some() { 1.0 } else { 0.0 })
                        .opacity_motion(travel(0.17).delay(0.45))
                        .paint_order(i16::from(origin.is_some() && !new_pocket))
                        .transition(Transition::none())
                        .child(card_face(sample, document, width, theme))
                }),
        )
        .child(pocket);
    let art = if let Some(motion) = arrival {
        art.raise().drawn_rect_into(&motion.drawn)
    } else {
        art
    };
    (art, count_label)
}

fn travel(duration: f32) -> Curve {
    Curve::tween(duration, Easing::cubic(0.32, 0.16, 0.32, 1.0))
}
