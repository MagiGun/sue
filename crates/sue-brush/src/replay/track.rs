//! A stroke painted from its points alone, at any size.
//!
//! A line that can be zoomed into and out of without an end (an endless
//! canvas's) keeps the points the input pipeline made of the pen's
//! samples, not the samples: one line may go through many zooms, and a
//! part of it has to be painted without the ones before it. A [`Track`]
//! is such a line on its way through the paint behaviours, drawn live and
//! painted again in the same manner, `by` times as large as it was drawn.

use sue_model::BrushPreset;

use super::paint::lies_close;
use crate::buffer::{TILE, TileKey, TileSet};
use crate::input::StrokePoint;
pub use crate::paint::chance::calm;
use crate::paint::finish::Field;
use crate::paint::lay::Lay;
use crate::paint::{Behaviours, Colors, PaintStroke, Resources, key};
use crate::raster::PixelRect;

/// What a point's [`StrokePoint::extra`] has to hold, in this order.
pub const EXTRA: [&str; 3] = [
    key::PARTICLE_SIZE,
    key::PARTICLE_DENSITY,
    key::SPRAY_DEVIATION,
];

/// What a track is painted with.
#[derive(Clone, Copy, Debug)]
pub struct Making<'a> {
    /// The brush. One that mixes with the picture is painted as if it did
    /// not: there is no picture here. The points were made with it as it
    /// is without its chance ([`calm`]), which every dab has here.
    pub preset: &'a BrushPreset,
    /// Its pictures and paper.
    pub resources: &'a Resources,
    /// Its colors.
    pub colors: Colors,
    /// Where its chance comes from.
    pub seed: u64,
    /// How many dabs came before it and how far it is to the next one, when
    /// it goes on from another track ([`Track::so_far`]).
    pub start: (u64, f32),
    /// Whether it goes on from another track where it begins, and another
    /// one from it where it ends: there is no edge there.
    pub joined: [bool; 2],
    /// How many times as large as its points say it is painted.
    pub by: f32,
    /// Where on its sheet of paper the place `[0, 0]` of its points is,
    /// in the same units.
    pub paper: [f32; 2],
    /// How it was turned after it was drawn: where a step to the right and
    /// one down go, in columns. What chance scatters goes along.
    pub turned: [[f32; 2]; 2],
}

/// A stroke painted from its points. It is asked for in pixels of the
/// size it is painted at.
#[derive(Clone, Debug)]
pub struct Track {
    paint: PaintStroke,
    /// What there is to a track with an edge that is one with another.
    joint: Option<Box<Joint>>,
}

/// Where a track meets another one its edge has to see the paint beyond:
/// it is painted some way further, and what is laid is cut to what the
/// track has itself.
#[derive(Clone, Debug)]
struct Joint {
    /// The track alone.
    own: PaintStroke,
    joined: [bool; 2],
    /// Its first points, until they say which way it goes.
    first: Option<Vec<StrokePoint>>,
    /// The last two places it came by.
    last: [Option<StrokePoint>; 2],
    /// How many pixels as drawn it is painted further, beside its size.
    further: f32,
}

/// `point` as far as its size and `further` from itself, away from `from`.
fn beyond(point: &StrokePoint, from: &StrokePoint, further: f32) -> Option<StrokePoint> {
    let [x, y] = [0, 1].map(|axis| point.pos[axis] - from.pos[axis]);
    let (long, far) = ((x * x + y * y).sqrt(), point.size + further);
    (long > 1e-3).then(|| StrokePoint {
        pos: [point.pos[0] + x / long * far, point.pos[1] + y / long * far],
        arc: point.arc + far * (point.arc - from.arc).signum(),
        ..point.clone()
    })
}

impl Joint {
    /// What is to be painted of a track that goes on over `points`: all
    /// of them, once it is known which way it comes from.
    fn go_on(&mut self, points: &[StrokePoint]) -> Vec<StrokePoint> {
        for point in points {
            if self.last[1]
                .as_ref()
                .is_none_or(|last| last.pos != point.pos)
            {
                self.last.rotate_left(1);
                self.last[1] = Some(point.clone());
            }
        }
        let Some(first) = &mut self.first else {
            return points.to_vec();
        };
        first.extend_from_slice(points);
        let begins = first.first().and_then(|begin| {
            first[1..]
                .iter()
                .find_map(|next| beyond(begin, next, self.further))
        });
        let Some(begins) = begins else {
            return Vec::new();
        };
        let mut out = vec![begins];
        out.extend(self.first.take().into_iter().flatten());
        out
    }

    /// What is to be painted when it ends.
    fn end(&mut self) -> Vec<StrokePoint> {
        let mut out = self.first.take().unwrap_or_default();
        if let ([Some(from), Some(last)], true) = (&self.last, self.joined[1]) {
            out.extend(beyond(last, from, self.further));
        }
        out
    }
}

impl Track {
    /// A track with no points yet. With `only`, what it lays is worked
    /// out in those tiles alone.
    #[must_use]
    pub fn new(making: &Making<'_>, only: Option<&TileSet>) -> Self {
        let dry;
        let preset = if making.preset.mix.is_some() {
            dry = BrushPreset {
                mix: None,
                ..making.preset.clone()
            };
            &dry
        } else {
            making.preset
        };
        let mut paint = PaintStroke::new(
            preset,
            &Behaviours::from_preset(preset),
            making.resources.clone(),
            making.colors,
            making.seed,
            &EXTRA.map(str::to_owned),
        );
        paint.start_at(making.start.0, making.start.1);
        paint.turn(making.turned);
        paint.roll(preset);
        if making.by != 1.0 {
            paint.enlarge(making.by, lies_close(preset));
        }
        paint.lay_paper_at(making.paper);
        if let Some(only) = only {
            paint.keep_to(only);
        }
        let joint = (making.joined != [false; 2] && paint.reads_around()).then(|| {
            Box::new(Joint {
                own: paint.clone(),
                joined: making.joined,
                first: making.joined[0].then(Vec::new),
                last: [None, None],
                further: paint.edge_reach()[0] as f32 / making.by,
            })
        });
        Self { paint, joint }
    }

    /// Goes on over `points`, which stay. While the time passes without
    /// the line going on, a brush that sprays on does so.
    pub fn go_on(&mut self, points: &[StrokePoint]) {
        if let Some(joint) = &mut self.joint {
            joint.own.commit(points, None);
            let points = joint.go_on(points);
            self.paint.commit(&points, None);
            return;
        }
        if !self.paint.sprays_on() {
            self.paint.commit(points, None);
            return;
        }
        for point in points {
            self.paint.hold(point.time, None, None);
            self.paint.commit(std::slice::from_ref(point), None);
        }
    }

    /// Goes on over `points` for now, in place of those of the last call.
    pub fn tail(&mut self, points: &[StrokePoint]) {
        if let Some(joint) = &mut self.joint {
            joint.own.tail(points);
        }
        self.paint.tail(points);
    }

    /// There are no more points.
    pub fn finish(&mut self) {
        if let Some(joint) = &mut self.joint {
            joint.own.finish(None);
            self.paint.commit(&joint.end(), None);
        }
        self.paint.finish(None);
    }

    /// How many dabs there are so far, those before it too, and how far it
    /// is to the next one: for another track to go on from here.
    #[must_use]
    pub fn so_far(&self) -> (u64, f32) {
        let own = self.joint.as_ref().map_or(&self.paint, |joint| &joint.own);
        (own.dabs(), own.left())
    }

    /// The opacity all of it is laid with: what the opacity of a point
    /// that is as strong as can be is.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.paint.opacity()
    }

    /// How it meets what is under it.
    #[must_use]
    pub const fn lay(&self) -> Lay {
        self.paint.lay()
    }

    /// The tiles that look different since the last call.
    pub fn take_dirty(&mut self) -> Vec<TileKey> {
        let mut keys = self.paint.take_dirty();
        if let Some(joint) = &mut self.joint {
            keys.extend(joint.own.take_dirty());
            keys.sort_unstable();
            keys.dedup();
        }
        keys
    }

    /// The tiles it lays anything in.
    #[must_use]
    pub fn keys(&self) -> Vec<TileKey> {
        let mut keys = Vec::new();
        self.paint.extend_all_keys(&mut keys);
        keys
    }

    /// Hands what it lays in the pixels `rect` to `each`, piece by piece,
    /// no pixel twice. `live` while the pen is down.
    pub fn fields(&self, rect: PixelRect, live: bool, mut each: impl FnMut(&Field)) {
        let cut = |a: PixelRect| PixelRect {
            x0: a.x0.max(rect.x0),
            y0: a.y0.max(rect.y0),
            x1: a.x1.min(rect.x1),
            y1: a.y1.min(rect.y1),
        };
        if self.paint.reads_around() {
            // An edge reads far around a tile: once for all of them.
            let all = self.paint.bounds().map(cut);
            let field = all
                .filter(|all| !all.is_empty())
                .and_then(|all| self.paint.field(all, live));
            if let Some(mut field) = field {
                if let Some(joint) = &self.joint {
                    let [_, by] = self.paint.edge_reach();
                    let [own, all] =
                        [&joint.own, &self.paint].map(|paint| paint.coverage(field.rect, by));
                    field.cut_to(own, all, by as usize);
                }
                each(&field);
            }
            return;
        }
        let (first, last) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        for key in self.keys() {
            if key.x < first.x || key.x > last.x || key.y < first.y || key.y > last.y {
                continue;
            }
            let [x0, y0] = key.origin();
            let tile = cut(PixelRect {
                x0,
                y0,
                x1: x0 + TILE,
                y1: y0 + TILE,
            });
            if let Some(field) = self.paint.field(tile, live) {
                each(&field);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Device, Kind, Pipeline, Sample, Settings};
    use crate::paint::registry;

    const COLORS: Colors = Colors {
        main: [0.1, 0.3, 0.7],
        sub: [0.9, 0.5, 0.1],
    };

    /// The brushes Sue ships, but for the blenders, which paint nothing of
    /// their own.
    fn brushes() -> impl Iterator<Item = BrushPreset> {
        let blends = |preset: &BrushPreset| crate::presets::tool_of(preset) == Some("blend");
        crate::presets::builtin()
            .into_iter()
            .filter(move |preset| !blends(preset))
            // A pixel tip's line is whole pixels, as many as it can be.
            .filter(|preset| crate::pixel::PixelTip::of(preset).is_none())
    }

    /// The points of a wave drawn with `preset`, with what a track needs
    /// of them.
    fn points(preset: &BrushPreset) -> Vec<StrokePoint> {
        let mut pipeline = Pipeline::new(&calm(preset), &registry(), Settings::new(Device::Pen));
        for at in 0..=60_u8 {
            let t = f32::from(at) / 60.0;
            let mut sample = Sample::new(
                match at {
                    0 => Kind::Down,
                    60 => Kind::Up,
                    _ => Kind::Move,
                },
                [40.0 + 320.0 * t, 120.0 + 60.0 * (t * 9.0).sin()],
                f64::from(at) * 0.008,
            );
            sample.pressure = Some(0.3 + 0.7 * (t * 3.1).sin());
            pipeline.push(sample);
        }
        let keys = pipeline.extra_keys().to_vec();
        let spray = Behaviours::from_preset(preset).spray.unwrap_or_default();
        let usual = [spray.size, spray.density, spray.deviation];
        let mut points = pipeline.take_committed();
        for point in &mut points {
            point.extra = EXTRA
                .iter()
                .zip(usual)
                .map(|(key, usual)| {
                    let at = keys.iter().position(|known| known == key);
                    at.and_then(|at| point.extra.get(at).copied())
                        .unwrap_or(usual)
                })
                .collect();
        }
        points
    }

    /// What a track of `points` covers in the pixels `rect`, row by row.
    fn cover(track: &Track, rect: PixelRect) -> Vec<f32> {
        let wide = (rect.x1 - rect.x0) as usize;
        let mut out = vec![0.0; wide * (rect.y1 - rect.y0) as usize];
        track.fields(rect, false, |field| {
            for (at, alpha) in field.alpha.iter().enumerate() {
                let x = (field.rect.x0 - rect.x0) as usize + at % field.width();
                let y = (field.rect.y0 - rect.y0) as usize + at / field.width();
                assert_eq!(out[y * wide + x], 0.0, "twice at {x}, {y}");
                out[y * wide + x] = *alpha;
            }
        });
        out
    }

    fn track(preset: &BrushPreset, by: f32, only: Option<&TileSet>, cut: usize) -> Track {
        let resources = Resources::default();
        let making = Making {
            preset,
            resources: &resources,
            colors: COLORS,
            seed: 77,
            start: (0, 0.0),
            joined: [false; 2],
            by,
            paper: [0.0; 2],
            turned: [[1.0, 0.0], [0.0, 1.0]],
        };
        let mut track = Track::new(&making, only);
        let points = points(preset);
        let (first, rest) = points.split_at(cut.min(points.len()));
        track.go_on(first);
        // What was only shown for a while leaves nothing.
        track.tail(rest);
        track.tail(&[]);
        track.go_on(rest);
        track.finish();
        track
    }

    /// Every brush Sue ships: drawn bit by bit, all at once, or only some
    /// tiles of it, a track is the same.
    #[test]
    fn a_track_is_the_same_however_it_comes_about() {
        for preset in brushes() {
            let all = PixelRect {
                x0: 0,
                y0: 0,
                x1: 400,
                y1: 260,
            };
            let whole = cover(&track(&preset, 1.0, None, 0), all);
            assert!(whole.iter().any(|a| *a > 0.2), "{}", preset.name);
            let bits = cover(&track(&preset, 1.0, None, 90), all);
            assert!(whole == bits, "{}: bit by bit", preset.name);
            let some = PixelRect {
                x0: 130,
                y0: 70,
                x1: 250,
                y1: 190,
            };
            let only = TileSet::of_rect(some);
            let part = cover(&track(&preset, 1.0, Some(&only), 0), some);
            for (at, part) in part.iter().enumerate() {
                let (x, y) = (130 + at % 120, 70 + at / 120);
                let whole = whole[y * 400 + x];
                assert!((part - whole).abs() < 2e-3, "{}: {x}, {y}", preset.name);
            }
        }
    }

    /// Painted half as large or twice as large, a track lays about as much
    /// as it does as drawn, in the same places.
    #[test]
    fn a_track_keeps_its_look_at_every_size() {
        let sum = |cover: &[f32]| cover.iter().map(|v| f64::from(*v)).sum::<f64>();
        for preset in brushes() {
            let one = PixelRect {
                x0: 0,
                y0: 0,
                x1: 448,
                y1: 320,
            };
            let usual = sum(&cover(&track(&preset, 1.0, None, 0), one));
            for by in [0.25_f32, 0.5, 2.0] {
                let rect = PixelRect {
                    x1: (448.0 * by) as i32,
                    y1: (320.0 * by) as i32,
                    ..one
                };
                let track = track(&preset, by, None, 0);
                let here = sum(&cover(&track, rect)) / f64::from(by * by);
                let off = here / usual - 1.0;
                assert!(off.abs() < 0.1, "{} {by}: {off}", preset.name);
            }
        }
    }
}
