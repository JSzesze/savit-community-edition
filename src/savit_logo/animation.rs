//! Concurrent rows fill through a dithered leading edge into the solid Savit mark.
use rune_fx::{DitherParams, FillInput, Fx, FxLayer, Shape, Stops, rgb};

#[cfg(test)]
use super::Palette;
use super::{LogoColors as Colors, LogoDither as Style, LogoMode as Mode, LogoTiming};

pub struct Bar {
    pub rect: [f32; 4],
    pub radius: f32,
    pub signal: bool,
}
include!("geometry.rs");

fn ramp(a: f32, b: f32, t: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}

// Every row starts and finishes together. Slightly different curves make each
// read as its own loading track instead of one vertical wipe over the logo.
const ROW_CURVES: [f32; 9] = [0.78, 1.18, 0.93, 1.36, 0.84, 1.05, 1.26, 0.9, 1.12];

fn row_progress(row: usize, phase: f32, reduced: bool, timing: LogoTiming) -> f32 {
    if reduced {
        return 1.0;
    }
    ramp(timing.pause, timing.pause + timing.fill, phase).powf(ROW_CURVES[row])
}

/// Fill all nine rows concurrently from left to right on the 18-column field.
/// A three-module dither band advances along each row, leaving solid capsules behind.
/// After the hold, the same dithered sweep erases each row from left to right.
pub fn layers(
    rect: [f32; 4],
    t: f32,
    colors: Colors,
    mode: Mode,
    reduced: bool,
    style: Style,
    timing: LogoTiming,
) -> Vec<FxLayer> {
    let timing = timing.normalized();
    let [x, y, w, h] = rect;
    let scale = w.min(h) / 1024.0;
    let origin = [
        x + (w - scale * 1024.0) * 0.5,
        y + (h - scale * 1024.0) * 0.5,
    ];
    let phase = if reduced {
        timing.pause + timing.fill + timing.hold * 0.5
    } else {
        t.max(0.0).rem_euclid(timing.duration())
    };
    let background = rgb(colors.background);
    let ink = rgb(colors.noise);
    let red = rgb(colors.signal);
    let mut result = Vec::new();
    for (index, bar) in BARS.iter().enumerate() {
        let [bx, by, bw, bh] = bar.rect;
        let row = ((by / GRID_UNIT - 3.5) / 2.0).round() as usize;
        let progress = if mode == Mode::KeepS && bar.signal {
            1.0
        } else {
            row_progress(row, phase, reduced, timing)
        };
        let band_units = style.band_units.clamp(0.5, 6.0);
        let band = band_units * GRID_UNIT;
        // The row front travels one extra transition band so the last pixel
        // reaches 100% coverage, rather than leaving a dithered right edge.
        let front = (3.0 + (18.0 + band_units) * progress) * GRID_UNIT;
        let erase_start = timing.pause + timing.fill + timing.hold;
        let erasing = phase >= erase_start && !reduced && !(mode == Mode::KeepS && bar.signal);
        let (angle, bias) = if erasing {
            let erase_progress =
                ramp(erase_start, erase_start + timing.unfill, phase).powf(ROW_CURVES[row]);
            let erase_front = (3.0 - band_units + (18.0 + band_units) * erase_progress) * GRID_UNIT;
            // Tone clamp((x - erase_front) / band, 0, 1): empty to the
            // left, solid to the right. The edge travels left to right.
            (0.0, 2.0 * ((bx + bw * 0.5) - erase_front) / band - 1.0)
        } else {
            (
                std::f32::consts::PI,
                2.0 * (front - (bx + bw * 0.5)) / band - 1.0,
            )
        };
        let contrast = bw / band;
        // Both passes shade the complete capsules in place, using the same
        // ordered screen and row curves; only the side left behind changes.
        // Bias intentionally exceeds the UI knob range to reach full/empty
        // states outside a capsule; the shader supports finite values directly.
        result.push(
            Fx::fill(DitherParams {
                pattern: style.pattern,
                input: FillInput::Linear,
                colors: Stops::new(&[background, if bar.signal { red } else { ink }]),
                pixel: (GRID_UNIT * scale / 8.0 * style.pixel_scale.clamp(0.25, 4.0)).max(0.5),
                angle,
                contrast,
                bias,
                speed: 0.0,
                ..DitherParams::bayer()
            })
            .on(Shape::rounded(
                origin[0] + bx * scale,
                origin[1] + by * scale,
                bw * scale,
                bh * scale,
                bar.radius * scale,
            ))
            .seed(index as u32)
            .reduced(reduced),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rows_fill_concurrently_and_land_together() {
        let mid: Vec<_> = (0..9)
            .map(|r| row_progress(r, 1.5, false, LogoTiming::default()))
            .collect();
        assert!(mid.iter().all(|n| *n > 0.0 && *n < 1.0));
        assert!(mid.windows(2).any(|n| n[0] != n[1]));
        for row in 0..9 {
            assert_eq!(row_progress(row, 0.0, false, LogoTiming::default()), 0.0);
            assert_eq!(row_progress(row, 2.8, false, LogoTiming::default()), 1.0);
        }
    }

    #[test]
    fn completed_hold_matches_every_capsule_in_the_aligned_master() {
        let result = layers(
            [0.0, 0.0, 1024.0, 1024.0],
            3.2,
            Colors::for_palette(Palette::Original),
            Mode::Sweep,
            false,
            Style::default(),
            LogoTiming::default(),
        );
        assert_eq!(result.len(), BARS.len());
        for (layer, bar) in result.iter().zip(BARS) {
            assert_eq!(
                layer.shape,
                Shape::rounded(
                    bar.rect[0],
                    bar.rect[1],
                    bar.rect[2],
                    bar.rect[3],
                    bar.radius
                )
            );
            assert_eq!(layer.opacity, 1.0);
        }
    }

    #[test]
    fn reduced_motion_stays_complete_through_the_loop_reset() {
        let a = layers(
            [0.0, 0.0, 256.0, 256.0],
            0.0,
            Colors::for_palette(Palette::Paper),
            Mode::Sweep,
            true,
            Style::default(),
            LogoTiming::default(),
        );
        let b = layers(
            [0.0, 0.0, 256.0, 256.0],
            5.9,
            Colors::for_palette(Palette::Paper),
            Mode::Sweep,
            true,
            Style::default(),
            LogoTiming::default(),
        );
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.shape, b.shape);
            assert_eq!(a.opacity, b.opacity);
            assert!(!a.is_animating());
        }
    }
}
