//! Distances are evaluated in one repeat, at pixel centers. No random
//! state, image processing or offscreen margins. Neighboring tiles meet
//! because every phase has an integer period, including the staggered rows.

use std::f32::consts::{FRAC_1_SQRT_2, TAU};

use super::{Motif, Pattern};

/// Area of one pixel across a straight line centered on zero. Thin
/// hairlines have the right opacity even when narrower than a pixel.
fn line(distance: f32, radius: f32) -> f32 {
    (radius + 0.5 - distance.abs())
        .clamp(0., 1.)
        .min(2. * radius)
}

fn over(front: f32, back: f32) -> f32 {
    front + back * (1. - front)
}

/// The signed distance to a line of constant phase. The local frequency
/// gives the normal in screen pixels. Fade into the average coverage if
/// the drawing is finer than this repeat can resolve.
fn stripes(phase: f32, frequency: f32, radius: f32) -> f32 {
    let distance = (phase - phase.round()) / frequency.max(0.00001);
    let local = line(distance, radius);
    let average = (2. * radius * frequency).min(1.);
    local + (average - local) * ((frequency - 0.32) / 0.32).clamp(0., 1.)
}

struct Field {
    motif: Motif,
    side: f32,
    count: f32,
    weight: f32,
    change: f32,
    phase: [f32; 3],
}

impl Field {
    fn new(settings: Pattern) -> Self {
        // Three independent phases. A zero seed keeps the center of
        // geometric tiles exactly aligned with the repeat.
        let phase = [0.618_034, 0.414_214, 0.732_051]
            .map(|step: f32| (step * settings.seed as f32).fract());
        Self {
            motif: settings.motif,
            side: settings.size as f32,
            count: settings.detail as f32,
            weight: settings.weight as f32 * 0.01,
            change: settings.variation as f32 * 0.01,
            phase,
        }
    }

    fn coverage(&self, u: f32, v: f32) -> f32 {
        let u = (u + self.phase[0]).rem_euclid(1.);
        let v = (v + self.phase[1]).rem_euclid(1.);
        match self.motif {
            Motif::Ribbon => self.ribbon(u, v),
            Motif::Contours => self.contours(u, v),
            Motif::Twill => self.twill(u, v),
            Motif::Fans => self.fans(u, v),
            Motif::Inlay => self.inlay(u, v),
        }
        .clamp(0., 1.)
    }

    /// Two counter-winding banks of engraved lines, each with a finer
    /// companion. The derivative keeps the bends from thinning out.
    fn ribbon(&self, u: f32, v: f32) -> f32 {
        let (s, c) = (TAU * u).sin_cos();
        let (s2, c2) = (TAU * (2. * u + self.phase[2])).sin_cos();
        let (s3, c3) = (TAU * (3. * u + self.phase[1])).sin_cos();
        let amplitude = 0.2 + self.change * 1.5;
        let y = self.count * v + 0.24 * s2;
        let swing = amplitude * (s + 0.17 * s3);
        let radius = self.side / self.count * (0.012 + self.weight * 0.072);
        let bank = |side: f32| {
            let phase = y + side * swing;
            let slope = TAU * (0.48 * c2 + side * amplitude * (c + 0.51 * c3));
            let freq = slope.hypot(self.count) / self.side;
            over(
                stripes(phase, freq, radius),
                stripes(phase + side * 0.14, freq, radius * 0.44),
            )
        };
        over(bank(1.), bank(-1.))
    }

    /// Topographic strokes around a periodic height field. Every fourth
    /// level is an index contour. The partial derivatives are analytic.
    fn contours(&self, u: f32, v: f32) -> f32 {
        let (a, ax) = (TAU * (u + 0.07)).sin_cos();
        let (b, by) = (TAU * (v - 0.12)).sin_cos();
        let (c, cxy) = (TAU * (2. * u - v + self.phase[2])).sin_cos();
        let (d, dxy) = (TAU * (u + 3. * v - self.phase[0])).sin_cos();
        let (e, exy) = (TAU * (3. * u + 2. * v + self.phase[1])).sin_cos();
        let k = 0.12 + self.change * 0.70;
        let h = 0.62 * a + 0.46 * b + k * (0.41 * c + 0.19 * d + 0.12 * e);
        let dx = 0.62 * ax + k * (0.82 * cxy + 0.19 * dxy + 0.36 * exy);
        let dy = 0.46 * by + k * (-0.41 * cxy + 0.57 * dxy + 0.24 * exy);
        let freq = TAU * dx.hypot(dy) * self.count / self.side;
        let phase = h * self.count;
        let heavy = if (phase.round() as i32).rem_euclid(4) == 0 {
            1.65
        } else {
            1.
        };
        let radius = self.side / self.count * (0.004 + self.weight * 0.035);
        stripes(phase, freq, radius * heavy)
    }

    /// A two-over, one-under twill. Each thread has a pale rib and a
    /// narrow white gap where it crosses the thread underneath.
    fn twill(&self, u: f32, v: f32) -> f32 {
        let count = 3. * self.count;
        let unit = self.side / count;
        let (x, y) = (u * count, v * count);
        let vertical = ((x.floor() - y.floor()) as i32).rem_euclid(3) != 0;
        let half = (0.15 + self.weight * 0.29) * unit;
        let thread = |s: f32| {
            let d = (s.fract() - 0.5) * unit;
            let fill = line(d, half);
            let gleam = line(d + 0.38 * half, half * (0.07 + 0.24 * self.change));
            let rib = line(d - 0.49 * half, half * 0.11);
            let ink = fill * (1. - self.change * (0.87 * gleam + 0.48 * rib));
            let gap = line(d, (half + unit * 0.09).min(unit * 0.49));
            (ink, gap)
        };
        let ((over, gap), (under, _)) = if vertical {
            (thread(x), thread(y))
        } else {
            (thread(y), thread(x))
        };
        over + (1. - gap) * under
    }

    /// Staggered folding fans. A double hem, radiating ribs and a pin.
    fn fans(&self, u: f32, v: f32) -> f32 {
        let row = v * self.count * 2.;
        let shift = if (row.floor() as u32).is_multiple_of(2) {
            0.
        } else {
            0.5
        };
        let unit = self.side / self.count;
        let x = (u * self.count + shift).fract() - 0.5;
        let y = 0.448 - 0.5 * row.fract();
        let distance = x.hypot(y) * unit;
        let angle = x.atan2(y);
        let sweep = (48. + 33. * self.change).to_radians();
        let radius = (0.003 + self.weight * 0.022) * unit;
        let fan = if y > 0. && angle.abs() <= sweep * 1.3 {
            let pitch = sweep / 5.;
            let rib = (angle / pitch).round().clamp(-5., 5.);
            let stroke = line((angle - rib * pitch) * distance, radius * 0.67);
            let limit = line(distance - 0.236 * unit, 0.178 * unit);
            let hem = over(
                line(distance - 0.414 * unit, radius * 1.36),
                line(distance - 0.356 * unit, radius * 0.76),
            );
            let edge = (0.5 + (sweep - angle.abs()) * distance).clamp(0., 1.);
            over(hem * edge, stroke * limit)
        } else {
            0.
        };
        let pin = line(distance, (0.015 + self.weight * 0.025) * unit);
        over(fan, pin)
    }

    /// Inlaid eight-point stars inside octagons. Corner diamonds bridge
    /// the joints of four adjacent tiles.
    fn inlay(&self, u: f32, v: f32) -> f32 {
        let unit = self.side / self.count;
        let x = ((u * self.count).fract() - 0.5).abs();
        let y = ((v * self.count).fract() - 0.5).abs();
        let card = x.max(y);
        let diag = (x + y) * FRAC_1_SQRT_2;
        let oct = card.max(diag);
        let star = card.min(diag);
        let radius = (0.005 + self.weight * 0.029) * unit;
        let reach = 0.17 + 0.12 * self.change;
        let frame = line((oct - 0.427) * unit, radius);
        let star = over(
            line((star - reach) * unit, radius),
            line((star - 0.58 * reach) * unit, radius * 0.67),
        );
        let joint = line(((1. - x - y) * FRAC_1_SQRT_2 - 0.128) * unit, radius * 0.9);
        let center = line(oct * unit, (0.027 + 0.057 * self.weight) * unit);
        over(over(frame, star), over(joint, center))
    }
}

/// Composite ink over paper before converting to straight bytes. Completely
/// clear texels have zero RGB, and a partially transparent ink cannot punch
/// a hole in an opaque backing.
fn pigment(ink: [f32; 4], paper: [f32; 4], coverage: f32) -> [u8; 4] {
    let front = ink[3] * coverage;
    let back = paper[3] * (1. - front);
    let alpha = front + back;
    if alpha < 0.5 / 255. {
        return [0; 4];
    }
    let mut pixel = [0.; 4];
    for i in 0..3 {
        pixel[i] = (ink[i] * front + paper[i] * back) / alpha;
    }
    pixel[3] = alpha;
    crate::doc::bytes(pixel)
}

/// A very small fan or weave can have multiple lines within a pixel.
/// Average a denser grid until the cell is at least 18 samples across.
/// At most nine cells fit the repeat, so the grid is below 324 on
/// each side when oversampling. No second bitmap is allocated.
fn grid(pattern: Pattern) -> u32 {
    match pattern.motif {
        Motif::Ribbon | Motif::Contours => 1, // Analytic frequency filter.
        Motif::Twill | Motif::Fans | Motif::Inlay => (18 * pattern.detail).div_ceil(pattern.size),
    }
}

pub(super) fn pixels(pattern: Pattern) -> Vec<u8> {
    let samples = grid(pattern);
    let field = Field::new(Pattern {
        size: pattern.size * samples,
        ..pattern
    });
    let ink = crate::doc::unit(&pattern.ink);
    let paper = if pattern.transparent {
        [0.; 4]
    } else {
        crate::doc::unit(&pattern.paper)
    };
    let size = pattern.size as usize;
    let mut output = Vec::with_capacity(size * size * 4);
    let center = |n: u32| (n as f32 + 0.5) / field.side;
    for y in 0..pattern.size {
        let v = center(y);
        for x in 0..pattern.size {
            let coverage = if samples == 1 {
                field.coverage(center(x), v)
            } else {
                let mut sum = 0.;
                for dy in 0..samples {
                    let v = center(y * samples + dy);
                    for dx in 0..samples {
                        sum += field.coverage(center(x * samples + dx), v);
                    }
                }
                sum / (samples * samples) as f32
            };
            output.extend(pigment(ink, paper, coverage));
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_tiles_preserve_ink_from_a_larger_drawing() {
        for motif in [Motif::Twill, Motif::Fans, Motif::Inlay] {
            let base = Pattern {
                size: 24,
                detail: 8,
                ..Pattern::preset(motif)
            };
            let samples = grid(base) as usize;
            assert!(samples > 1);
            let small = base.pixels();
            let large = Pattern {
                size: base.size * samples as u32,
                ..base
            }
            .pixels();
            let side = base.size as usize;
            for y in 0..side {
                for x in 0..side {
                    let mut sum = 0;
                    for dy in 0..samples {
                        for dx in 0..samples {
                            let at = ((y * samples + dy) * side + x) * samples + dx;
                            sum += usize::from(large[at * 4 + 3]);
                        }
                    }
                    let ink = usize::from(small[(y * side + x) * 4 + 3]);
                    assert!(
                        ink.abs_diff(sum / (samples * samples)) <= 1,
                        "{motif:?} at {x}, {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn joins_and_phase_wraps_are_continuous_through_a_repeat() {
        for motif in Motif::ALL {
            for seed in [0, 83] {
                let field = Field::new(Pattern {
                    seed,
                    ..Pattern::preset(motif)
                });
                let [x, y, _] = field.phase;
                let step = 0.000_001;
                for n in 0..65 {
                    let t = (n as f32 + 0.25) / 65.;
                    // Check both sides of the underlying phase wrap,
                    // including when the seed moved it inside a tile.
                    for (a, b) in [
                        (
                            field.coverage(1. - x - step, t),
                            field.coverage(step - x, t),
                        ),
                        (
                            field.coverage(t, 1. - y - step),
                            field.coverage(t, step - y),
                        ),
                        (field.coverage(t, 1. - step), field.coverage(t, step)),
                        (field.coverage(1. - step, t), field.coverage(step, t)),
                    ] {
                        assert!(
                            (a - b).abs() < 0.008,
                            "{motif:?}, seed {seed}, at {t} joined {a} to {b}"
                        );
                    }
                }
            }
        }
    }
}
