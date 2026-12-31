//! Planned dabs stamped as coverage: the tip (round or a picture),
//! flipped as planned, and broken up by the paper when the texture is
//! laid dab by dab.

use std::sync::Arc;

use sue_core::JobPool;

use super::bristles::Fan;
use super::plan::Planned;
use crate::buffer::Painter;
use crate::raster::{Dab, DabShape, Disc, PixelRect, Places, RoundTip, Run, Shape, TipImage, Turn};
use crate::texture::{StrokeTexture, Texture};

/// What dabs are stamped with, owned, so a dab's coverage can be worked
/// out on several threads: the tip's pictures, the width of a hard
/// rim's antialiasing, and the paper laid dab by dab.
#[derive(Clone, Debug)]
pub struct SharedTips {
    /// The tip's pictures.
    pub pictures: Arc<[TipImage]>,
    /// The width of a hard round rim's antialiasing.
    pub edge: f32,
    /// The paper laid dab by dab, if any.
    pub texture: Option<StrokeTexture>,
}

/// A dab with fewer pixels than this is worked out on one thread:
/// handing it out would cost more than it saves.
pub(crate) const WORTH_SHARING: usize = 96 * 96;

/// What `shape` answers for the center of every pixel of rows `rows`
/// of `rect`, row by row.
pub(super) fn cover_rows(
    shape: &impl Shape,
    rect: PixelRect,
    rows: std::ops::Range<i32>,
    out: &mut [f32],
) {
    let w = (rect.x1 - rect.x0) as usize;
    for (row, py) in out.chunks_mut(w.max(1)).zip(rows) {
        let y = py as f32 + 0.5;
        // The columns the shape can reach in this row.
        let (mut from, mut to) = (0, 0);
        if let Some((lo, hi)) = shape.span(y) {
            let column = |x: f32| (x as i64 - i64::from(rect.x0)).clamp(0, w as i64) as usize;
            from = column((lo - 0.5).ceil());
            to = column((hi - 0.5).floor() + 1.0).max(from);
        }
        row[..from].fill(0.0);
        row[to..].fill(0.0);
        if from < to {
            let x = rect.x0 + from as i32;
            let part = &mut row[from..to];
            match shape.even(y, x as f32 + 0.5, (x + part.len() as i32) as f32 - 0.5) {
                Some(even) => part.fill(even),
                None => shape.cover(y, x, part),
            }
        }
    }
}

/// The coverage of the dab `planned`, stamped with `tips`, at the
/// center of every pixel of its bounds `rect` (row by row into `out`),
/// its rows worked out in `runs` runs: the first here, the others on
/// `pool`. Each value is what [`Stamp`]'s `coverage` answers there, so
/// it does not matter which thread asked.
///
/// # Errors
/// When a job of the pool failed.
pub(crate) fn cover_shared(
    planned: &Planned,
    tips: &SharedTips,
    rect: PixelRect,
    runs: usize,
    pool: &JobPool,
    out: &mut [f32],
) -> Result<(), String> {
    let w = (rect.x1 - rect.x0) as usize;
    let rows = (rect.y1 - rect.y0) as usize;
    let per = rows.div_ceil(runs.max(1));
    let stamped = |tips: &SharedTips, rows: std::ops::Range<i32>, out: &mut [f32]| {
        let texture = tips.texture.as_ref().map(StrokeTexture::texture);
        let borrowed = Tips {
            pictures: &tips.pictures,
            edge: tips.edge,
        };
        cover_rows(
            &Stamp::new(planned, &borrowed, texture.as_ref()),
            rect,
            rows,
            out,
        );
    };
    let jobs: Vec<_> = (1..runs)
        .filter(|run| run * per < rows)
        .map(|run| {
            let (from, to) = (run * per, ((run + 1) * per).min(rows));
            let (planned, tips) = (*planned, tips.clone());
            let job = pool.spawn("brush dab", move |_| {
                let texture = tips.texture.as_ref().map(StrokeTexture::texture);
                let borrowed = Tips {
                    pictures: &tips.pictures,
                    edge: tips.edge,
                };
                let stamp = Stamp::new(&planned, &borrowed, texture.as_ref());
                let mut part = vec![0.0_f32; (to - from) * w];
                cover_rows(
                    &stamp,
                    rect,
                    rect.y0 + from as i32..rect.y0 + to as i32,
                    &mut part,
                );
                Ok(part)
            });
            (from * w, job)
        })
        .collect();
    let first = per.min(rows);
    stamped(tips, rect.y0..rect.y0 + first as i32, &mut out[..first * w]);
    let mut failed = None;
    for (at, job) in jobs {
        match job.wait() {
            Ok(part) => out[at..at + part.len()].copy_from_slice(&part),
            Err(error) => failed = Some(error.to_string()),
        }
    }
    failed.map_or(Ok(()), Err)
}

/// [`stamp_coverage`] with every big dab's coverage worked out on
/// `pool`'s threads (`runs` runs of its rows) and laid here: the same
/// values combined the same way, dab after dab.
///
/// # Errors
/// When a job of the pool failed: the part cannot be trusted.
pub fn stamp_coverage_shared(
    painter: &mut Painter<'_>,
    dabs: &[Planned],
    tips: &SharedTips,
    runs: usize,
    pool: &JobPool,
    cover: &mut Vec<f32>,
) -> Result<(), String> {
    let texture = tips.texture.as_ref().map(StrokeTexture::texture);
    let borrowed = Tips {
        pictures: &tips.pictures,
        edge: tips.edge,
    };
    for planned in dabs {
        let stamp = Stamp::new(planned, &borrowed, texture.as_ref());
        let rect = stamp.bounds();
        if rect.is_empty() {
            continue;
        }
        let area = (rect.x1 - rect.x0) as usize * (rect.y1 - rect.y0) as usize;
        if area < WORTH_SHARING {
            painter.fill(&stamp);
            continue;
        }
        cover.clear();
        cover.resize(area, 0.0);
        cover_shared(planned, tips, rect, runs, pool, cover)?;
        painter.fill_cover(rect, cover);
    }
    Ok(())
}

/// The tip a stroke stamps: its pictures (none for a round tip) and the
/// antialiasing width of a hard round rim.
#[derive(Clone, Copy, Debug)]
pub struct Tips<'a> {
    /// The tip's pictures, as [`Planned::tip`] counts them.
    pub pictures: &'a [TipImage],
    /// The width of a hard round rim's antialiasing, in pixels.
    pub edge: f32,
}

impl<'a> Tips<'a> {
    /// A round tip with a hard rim antialiased over `edge` pixels.
    #[must_use]
    pub const fn round(edge: f32) -> Self {
        Self {
            pictures: &[],
            edge,
        }
    }

    /// The dab `planned` stamps with these tips.
    #[must_use]
    pub fn dab(&self, planned: &Planned) -> Dab<'a> {
        let shape = match planned.tip.and_then(|i| self.pictures.get(i)) {
            Some(picture) => DabShape::Image(picture),
            None => DabShape::Round(RoundTip::new(planned.hardness, self.edge)),
        };
        Dab::new(planned.disc, planned.aspect, planned.turn, shape)
    }
}

/// One planned dab as a shape: the tip's dab, mirrored in the tip's own
/// frame where flipped, and multiplied by the paper where a texture is
/// laid dab by dab.
#[derive(Clone, Copy, Debug)]
pub struct Stamp<'a> {
    dab: Dab<'a>,
    bristles: Option<Fan>,
    turn: Turn,
    flip: [bool; 2],
    texture: Option<(&'a Texture<'a>, f32)>,
}

/// A wet dab can be written on several threads. Share the immutable
/// picture and transform, with no second full-size canvas of colors.
#[derive(Clone, Debug)]
pub(super) struct Pigment {
    image: TipImage,
    disc: Disc,
    aspect: f32,
    turn: Turn,
    flip: [bool; 2],
}

impl Pigment {
    pub(super) fn stamp(&self) -> Stamp<'_> {
        Stamp {
            bristles: None,
            dab: Dab::new(
                self.disc,
                self.aspect,
                self.turn,
                DabShape::Image(&self.image),
            ),
            turn: self.turn,
            flip: self.flip,
            // The wet canvas already has the textured coverage.
            texture: None,
        }
    }
}

impl<'a> Stamp<'a> {
    /// `planned` stamped with `tips`, broken up by `texture` at the dab's
    /// own texture strength when one is given.
    #[must_use]
    pub fn new(planned: &Planned, tips: &Tips<'a>, texture: Option<&'a Texture<'a>>) -> Self {
        Self {
            bristles: planned.bristles.and_then(|hairs| {
                let tip = tips.pictures.get(planned.tip?)?;
                let span = tip.height() as f32 / tip.width().max(tip.height()) as f32;
                hairs.fan(planned.disc.radius * planned.aspect * span)
            }),
            dab: tips.dab(planned),
            turn: planned.turn,
            flip: planned.flip,
            texture: texture.map(|t| (t, planned.texture_strength)),
        }
    }

    pub(super) fn pigment(&self) -> Option<Pigment> {
        let (image, aspect) = self.dab.colored_picture()?;
        Some(Pigment {
            image: image.clone(),
            disc: self.dab.disc(),
            aspect,
            turn: self.turn,
            flip: self.flip,
        })
    }

    fn mirrored(&self, p: [f32; 2]) -> [f32; 2] {
        let at = self.dab.disc().at;
        if self.flip[0] || self.flip[1] {
            let (c, s) = (self.turn.cos(), self.turn.sin());
            let (x, y) = (p[0] - at[0], p[1] - at[1]);
            let (mut u, mut v) = (c * x + s * y, -s * x + c * y);
            if self.flip[0] {
                u = -u;
            }
            if self.flip[1] {
                v = -v;
            }
            [at[0] + c * u - s * v, at[1] + s * u + c * v]
        } else {
            p
        }
    }

    fn textured(&self, coverage: f32, p: [f32; 2]) -> f32 {
        match self.texture {
            Some((texture, strength)) if coverage > 0.0 => {
                texture.apply_with(coverage, p, strength)
            }
            _ => coverage,
        }
    }

    #[inline]
    fn contact(&self, p: [f32; 2]) -> ([f32; 2], f32) {
        let q = self.mirrored(p);
        match &self.bristles {
            Some(fan) => fan.contact(q, self.dab.disc().at, self.turn),
            None => (q, 1.0),
        }
    }

    pub(super) fn sample_color(&self, p: [f32; 2]) -> (f32, Option<[f32; 3]>) {
        let (q, share) = self.contact(p);
        let (coverage, color) = self.dab.sample_color(q);
        (self.textured(coverage * share, p), color)
    }
}

impl Shape for Stamp<'_> {
    fn bounds(&self) -> PixelRect {
        // A mirror in the tip's frame keeps the tip's turned box.
        self.dab.bounds()
    }

    fn coverage(&self, p: [f32; 2]) -> f32 {
        let (q, share) = self.contact(p);
        self.textured(self.dab.coverage(q) * share, p)
    }

    fn span(&self, y: f32) -> Option<(f32, f32)> {
        // A mirror in the tip's frame keeps its outline; hairs reach
        // where they bend to.
        if self.bristles.is_some() {
            let bounds = self.bounds();
            return Some((bounds.x0 as f32, bounds.x1 as f32));
        }
        self.dab.span(y)
    }

    fn even(&self, y: f32, from: f32, to: f32) -> Option<f32> {
        let plain = self.texture.is_none() && self.bristles.is_none() && self.flip == [false; 2];
        plain.then(|| self.dab.even(y, from, to)).flatten()
    }

    fn cover(&self, y: f32, x0: i32, out: &mut [f32]) {
        match (&self.bristles, self.flip) {
            (None, [false, false]) => self.dab.cover(y, x0, out),
            (None, _) => {
                let place = |x: &Run| {
                    let mut places = Places::straight(x, y);
                    for (i, &x) in x.iter().enumerate() {
                        [places.x[i], places.y[i]] = self.mirrored([x, y]);
                    }
                    places
                };
                self.dab.cover_at(place, x0, out);
            }
            (Some(fan), [false, false]) => {
                let at = self.dab.disc().at;
                let place = |x: &Run| fan.contacts(x, y, at, self.turn);
                self.dab.cover_at(place, x0, out);
            }
            (Some(_), _) => {
                let place = |x: &Run| {
                    let mut places = Places::straight(x, y);
                    for (i, &x) in x.iter().enumerate() {
                        ([places.x[i], places.y[i]], places.share[i]) = self.contact([x, y]);
                    }
                    places
                };
                self.dab.cover_at(place, x0, out);
            }
        }
        if let Some((texture, strength)) = self.texture {
            texture.apply_row(y.floor() as i32, x0, out, |_| strength);
        }
    }
}

/// Stamps `dabs` into `painter`'s part of a stroke buffer.
pub fn stamp_coverage(
    painter: &mut Painter<'_>,
    dabs: &[Planned],
    tips: &Tips<'_>,
    texture: Option<&Texture<'_>>,
) {
    for planned in dabs {
        painter.fill(&Stamp::new(planned, tips, texture));
    }
}

/// One side of the small gap between the rims of two overlapping flat
/// nibs. Only visit the strip near their common tangent. The dabs have
/// already painted the interior and both round ends.
struct FlatEdge {
    bounds: PixelRect,
    start: [f32; 2],
    along: [f32; 2],
    normal: [f32; 2],
    depth: f32,
    tip: RoundTip,
    strength: f32,
}

impl Shape for FlatEdge {
    fn bounds(&self) -> PixelRect {
        self.bounds
    }

    fn coverage(&self, p: [f32; 2]) -> f32 {
        let dot = |v: [f32; 2]| (p[0] - self.start[0]) * v[0] + (p[1] - self.start[1]) * v[1];
        let distance = dot(self.normal);
        if distance < -self.depth || !(0.0..=1.0).contains(&dot(self.along)) {
            return 0.0;
        }
        self.tip.hard_at(distance, self.depth) * self.strength
    }
}

/// Fill the two scallops left by the close steps of a hard, flat pen.
/// In the nib's frame, stretch its short axis until both ellipses are
/// circles. Their common tangents then account for pressure as well as
/// direction. Map each tangent back before measuring the antialiasing.
pub(super) fn join_flat(painter: &mut Painter<'_>, a: &Planned, b: &Planned, edge: f32) {
    let aspect = a.aspect;
    let tip = RoundTip::hard(edge);
    let radius = a.disc.radius.min(b.disc.radius);
    if !(0.01..1.0).contains(&aspect)
        || aspect != b.aspect
        || a.turn != b.turn
        || a.hardness.min(b.hardness) < RoundTip::HARD
        || a.disc.strength != b.disc.strength
        || radius * aspect < Disc::THINNEST.max(tip.reach())
    {
        return;
    }
    let (c, s) = (a.turn.cos(), a.turn.sin());
    let (a, b) = (a.disc, b.disc);
    let (x, y) = (b.at[0] - a.at[0], b.at[1] - a.at[1]);
    let (u, v) = (c * x + s * y, (c * y - s * x) / aspect);
    let d2 = u * u + v * v;
    let growth = b.radius - a.radius;
    let length2 = d2 - growth * growth;
    // Leave separated stamps alone. Nested circles have no tangent.
    if d2 > radius * radius || length2 <= 1.0e-6 {
        return;
    }
    // At most half the tangent length from a contact, the smaller
    // circle's fully covered interior starts within this depth.
    let inner = radius - tip.reach() / aspect;
    let depth = radius - (inner * inner - length2 * 0.25).max(0.0).sqrt();
    let gradient = |u: f32, v: f32| [c * u - s * v / aspect, s * u + c * v / aspect];
    let length = length2.sqrt();
    for length in [length, -length] {
        // A unit outward normal satisfies u * nx + v * ny = -growth.
        let nx = (length * v - growth * u) / d2;
        let ny = (-length * u - growth * v) / d2;
        let ray = [c * nx - s * ny * aspect, s * nx + c * ny * aspect];
        let contact = |d: Disc| [d.at[0] + d.radius * ray[0], d.at[1] + d.radius * ray[1]];
        let start = contact(a);
        let end = contact(b);
        let [gx, gy] = gradient(nx, ny);
        let scale = (gx * gx + gy * gy).sqrt();
        // Compress the strip along with the nib, especially when the
        // pen moves along its long axis and the rim is almost flat.
        let extent = |i: usize| {
            let inside = -depth * ray[i];
            let outside = tip.reach() * scale * ray[i];
            (
                start[i].min(end[i]) + inside.min(outside),
                start[i].max(end[i]) + inside.max(outside),
            )
        };
        let ((x0, x1), (y0, y1)) = (extent(0), extent(1));
        painter.fill(&FlatEdge {
            bounds: PixelRect::around([x0, y0], [x1, y1]),
            start,
            along: gradient(-ny / length, nx / length),
            normal: [gx / scale, gy / scale],
            depth: depth / scale,
            tip,
            strength: a.strength,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Disc;

    fn planned(flip: [bool; 2]) -> Planned {
        Planned {
            disc: Disc::new([20.0, 20.0], 10.0, 1.0),
            aspect: 1.0,
            turn: Turn::NONE,
            tip: Some(0),
            flip,
            hardness: 1.0,
            color: [0.0; 3],
            texture_strength: 1.0,
            wet: [1.0; 3],
            bristles: None,
            index: 0,
        }
    }

    #[test]
    fn rows_of_a_stamp_are_its_pixels_one_by_one() {
        use super::super::plan::Bristles;
        use crate::texture::{Paper, TextureSettings};

        let bytes: Vec<u8> = (0..48 * 32).map(|i| (i * 7919 % 251) as u8).collect();
        let tips = Tips {
            pictures: &[TipImage::from_coverage(48, 32, &bytes).unwrap()],
            edge: 0.9,
        };
        let paper = Paper::builtin("grain").unwrap();
        let texture = Texture::new(&paper, TextureSettings::default());
        let hairs = Bristles {
            seed: 7,
            amount: 0.8,
            distance: 4.5,
            pressure: 0.6,
            lean: 0.2,
            by: 1.0,
        };
        let mut painted = 0;
        for tip in [None, Some(0)] {
            for flip in [[false; 2], [true, false], [true; 2]] {
                for bristles in [None, Some(hairs)] {
                    for texture in [None, Some(&texture)] {
                        for hardness in [0.2, 1.0] {
                            let planned = Planned {
                                disc: Disc::new([20.3, 19.6], 31.0, 0.7),
                                aspect: 0.7,
                                turn: Turn::along(2.0, 1.0),
                                tip,
                                bristles,
                                hardness,
                                texture_strength: 0.8,
                                ..planned(flip)
                            };
                            let stamp = Stamp::new(&planned, &tips, texture);
                            let rect = stamp.bounds();
                            let wide = (rect.x1 - rect.x0) as usize;
                            let mut rows = vec![9.0; wide * (rect.y1 - rect.y0) as usize];
                            cover_rows(&stamp, rect, rect.y0..rect.y1, &mut rows);
                            for (i, &c) in rows.iter().enumerate() {
                                let x = rect.x0 + (i % wide) as i32;
                                let y = rect.y0 + (i / wide) as i32;
                                let alone = stamp.coverage([x as f32 + 0.5, y as f32 + 0.5]);
                                assert_eq!(c, alone, "{planned:?} at {x}, {y}");
                                painted += u32::from(c > 0.0);
                            }
                        }
                    }
                }
            }
        }
        assert!(painted > 50_000, "{painted}");
    }

    #[test]
    fn bristles_turn_with_the_nib_and_obey_pressure_tilt_and_seed() {
        use super::super::plan::Bristles;
        let image = TipImage::from_coverage(128, 128, &[255; 128 * 128]).unwrap();
        let tips = Tips {
            pictures: &[image],
            edge: 0.,
        };
        let ink = Bristles {
            amount: 1.,
            seed: 518,
            distance: 4.5,
            pressure: 0.6,
            lean: 0.,
            by: 1.,
        };
        let strip = |hairs: Bristles, rotate: bool| {
            let mut p = planned([false; 2]);
            p.bristles = Some(hairs);
            p.disc = Disc::new([50., 50.], 40., 0.8);
            if rotate {
                p.turn = Turn::along(0., 1.);
            }
            let stamp = Stamp::new(&p, &tips, None);
            (-35..=35)
                .map(|i| {
                    let d = i as f32;
                    let at = if rotate {
                        [50. - d, 50.]
                    } else {
                        [50., 50. + d]
                    };
                    let v = stamp.coverage(at);
                    assert!((0.0..=0.8).contains(&v));
                    assert_eq!(v, stamp.sample_color(at).0);
                    (v * 255.).round() as u8
                })
                .collect::<Vec<_>>()
        };
        let a = strip(ink, false);
        assert_eq!(a, strip(ink, true));
        for other in [
            Bristles { seed: 519, ..ink },
            Bristles { lean: 1., ..ink },
            Bristles {
                distance: 7.,
                ..ink
            },
        ] {
            assert!(
                a.iter()
                    .zip(strip(other, false))
                    .filter(|(x, y)| x.abs_diff(*y) > 10)
                    .count()
                    > 10
            );
        }
        let load = |pressure| {
            strip(Bristles { pressure, ..ink }, false)
                .into_iter()
                .map(u32::from)
                .sum::<u32>()
        };
        assert!(load(1.) > load(0.));
        let off = strip(Bristles { amount: 0., ..ink }, false);
        assert!(off.iter().all(|v| *v == 204));
    }

    #[test]
    fn a_widening_nib_joins_both_tangents_without_rounding_the_caps() {
        use crate::buffer::{Combine, StrokeBuffer};

        let a = Planned {
            disc: Disc::new([20.0, 60.0], 50.0, 1.0),
            aspect: 0.2,
            turn: Turn::along(0.0, 1.0),
            tip: None,
            ..planned([false; 2])
        };
        let b = Planned {
            disc: Disc::new([26.0, 60.0], 55.0, 1.0),
            ..a
        };
        let mut buffer = StrokeBuffer::new(Combine::Max);
        let tips = Tips::round(0.0);
        stamp_coverage(&mut buffer.committed(), &[a, b], &tips, None);
        assert_eq!(buffer.coverage(21, 8), 0);
        assert_eq!(buffer.coverage(21, 111), 0);
        let work = buffer.counters().pixels;
        join_flat(&mut buffer.committed(), &a, &b, tips.edge);
        // The two tangents cross x = 21.5 at y = 8.02 and 111.98.
        for y in [8, 111] {
            assert_eq!(buffer.coverage(21, y), u16::MAX);
        }
        for y in [7, 112] {
            assert_eq!(buffer.coverage(21, y), 0);
        }
        assert_eq!(buffer.coverage(16, 10), 0);
        assert!(buffer.counters().pixels - work < work / 4);
    }

    #[test]
    fn a_flipped_picture_is_its_mirror_image() {
        // A picture solid on its left half only.
        let texels: Vec<f32> = (0..16 * 16)
            .map(|i| if i % 16 < 8 { 1.0 } else { 0.0 })
            .collect();
        let picture = TipImage::from_texels(16, 16, texels).expect("a picture");
        let pictures = [picture];
        let tips = Tips {
            pictures: &pictures,
            edge: 1.0,
        };
        let plain = Stamp::new(&planned([false, false]), &tips, None);
        let flipped = Stamp::new(&planned([true, false]), &tips, None);
        assert!(plain.coverage([14.5, 20.5]) > 0.9);
        assert!(plain.coverage([25.5, 20.5]) < 0.1);
        assert!(flipped.coverage([14.5, 20.5]) < 0.1);
        assert!(flipped.coverage([25.5, 20.5]) > 0.9);
        // Up and down leaves a left and right picture as it is.
        let upside = Stamp::new(&planned([false, true]), &tips, None);
        assert!(upside.coverage([14.5, 20.5]) > 0.9);
    }

    #[test]
    fn a_round_dab_uses_its_planned_hardness() {
        let tips = Tips::round(1.0);
        let mut soft = planned([false; 2]);
        soft.tip = None;
        soft.hardness = 0.0;
        let mut hard = soft;
        hard.hardness = 1.0;
        let at = [27.5, 20.5];
        assert!(
            Stamp::new(&soft, &tips, None).coverage(at)
                < Stamp::new(&hard, &tips, None).coverage(at)
        );
    }
}
