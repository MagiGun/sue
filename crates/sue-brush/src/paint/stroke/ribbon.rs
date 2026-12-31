//! Continuous picture strips. Geometry, tip color and paper all use
//! the same nearest segment in both the committed and provisional stroke.

use std::ops::Range;
use std::sync::Arc;

use sue_core::JobPool;

use super::{
    Backdrop, PaintStroke, PixelRect, Planner, StrokePoint, StrokeTexture, Target, Texture,
    TipImage,
};
use crate::paint::stamp::WORTH_SHARING;
use crate::paint::wet::Ground;
use crate::raster::{Disc, Ribbon, RibbonPoint, Shape};

#[derive(Clone, Copy, Debug)]
struct Ink {
    color: [f32; 3],
    texture: f32,
    wet: [f32; 3],
}

#[derive(Clone, Debug)]
pub(super) struct RibbonPath {
    points: Vec<RibbonPoint>,
    ink: Vec<Ink>,
    laid: usize,
    skipped: u64,
    widest: f32,
    size: f32,
}

/// How far from its ends a band `size` wide looks for a hook. A pen's
/// hook is some pixels long whatever the band, and the correction of the
/// line spreads it. Three times this stays within the piece of path that
/// waits for more points ([`RibbonPath::context`]).
fn hook(size: f32) -> f32 {
    (size * 0.1).max(10.0).min(size * 0.6)
}

/// The cosine of how far a path may turn there and still be no hook: 25
/// degrees.
const TURN: f32 = 0.906;

/// Straightens the end of `points` (from the end inward) that a pen
/// bends as it lands or lifts: a hook of a pixel or two would turn the
/// whole width of a band. The path then runs on as it came, as far as
/// the hook went that way. Gives how many points to leave out, and the
/// place and arc of the end. `reach` is how much of the path may hook.
fn straight_end(points: &[RibbonPoint], reach: f32) -> Option<(usize, [f32; 2], f32)> {
    let away = |k: usize, from: usize| (points[k].arc - points[from].arc).abs();
    let step = |from: usize, to: usize| {
        let (a, b) = (points[from].disc.at, points[to].disc.at);
        [b[0] - a[0], b[1] - a[1]]
    };
    let dot = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
    let long = |a: [f32; 2]| dot(a, a).sqrt();
    let still = |a: [f32; 2]| long(a) < 1.0e-3;

    // The way the path goes before the hook.
    let bend = (1..points.len()).find(|&k| away(k, 0) >= reach);
    let run = bend.and_then(|bend| {
        let from = (bend + 1..points.len()).find(|&k| away(k, bend) >= 2.0 * reach)?;
        let way = step(from, bend);
        (!still(way)).then(|| (bend, [way[0] / long(way), way[1] / long(way)]))
    });
    if let Some((bend, way)) = run
        && let Some(k) = (1..=bend).rev().find(|&k| {
            let next = step(k, k - 1);
            !still(next) && dot(next, way) < TURN * long(next)
        })
    {
        let on = (0..k).map(|j| dot(step(k, j), way)).fold(0.0, f32::max);
        // A hook that goes no further leaves the end where the path was,
        // and the pen may have rested there.
        let k = if on < 1.0e-3 {
            (k..bend).find(|&k| !still(step(k + 1, k))).unwrap_or(bend)
        } else {
            k
        };
        let [x, y] = points[k].disc.at;
        // The arc grows to one end and falls to the other.
        let arc = points[k].arc + on * (points[0].arc - points[k].arc).signum();
        return Some((k, [x + way[0] * on, y + way[1] * on], arc));
    }
    // No hook, though the pen may have rested on its last place.
    let k = (1..points.len()).find(|&k| !still(step(k, k - 1)))? - 1;
    (k > 0).then(|| (k, points[k].disc.at, points[k].arc))
}

impl RibbonPath {
    /// Ends the path square whatever the pen did as it lifted.
    fn straighten_end(&mut self) {
        let inward: Vec<_> = self.points.iter().rev().copied().collect();
        if let Some((drop, at, arc)) = straight_end(&inward, hook(self.size)) {
            let kept = self.points.len() - drop;
            self.points.truncate(kept);
            self.ink.truncate(kept);
            self.finish(kept - 1, at, arc);
        }
    }

    /// Starts the path square whatever the pen did as it landed.
    fn straighten_start(&mut self) {
        if let Some((drop, at, arc)) = straight_end(&self.points, hook(self.size)) {
            self.points.drain(..drop);
            self.ink.drain(..drop);
            self.skipped += drop as u64;
            self.finish(0, at, arc);
        }
    }

    /// Moves the end that is point `end`.
    fn finish(&mut self, end: usize, at: [f32; 2], arc: f32) {
        self.points[end].disc.at = at;
        self.points[end].arc = arc;
    }

    pub(super) fn new(size: f32) -> Self {
        Self {
            points: Vec::new(),
            ink: Vec::new(),
            laid: 0,
            skipped: 0,
            widest: size,
            size,
        }
    }

    fn append(&mut self, points: &[StrokePoint], planner: &Planner) {
        for p in points {
            let (color, wet) = planner.ribbon_ink(self.skipped + self.points.len() as u64, p);
            self.ink.push(Ink {
                color,
                wet,
                texture: p.texture_strength,
            });
            self.widest = self.widest.max(p.size);
            self.points.push(RibbonPoint {
                disc: Disc {
                    at: p.pos,
                    radius: (p.size * 0.5).max(0.0),
                    strength: planner.mark_strength(p),
                },
                arc: p.arc,
            });
        }
    }

    fn context(&self) -> f32 {
        2.0 * self.widest + 2.0
    }

    /// Leave a neighbor across either boundary so the brush does not
    /// create an end cap between packets.
    fn from(&self, start: usize) -> usize {
        self.points[..start]
            .iter()
            .rposition(|p| p.arc + self.context() < self.points[start].arc)
            .unwrap_or(0)
    }

    fn prune(&mut self) {
        let from = self.from(self.laid);
        self.points.drain(..from);
        self.ink.drain(..from);
        self.laid -= from;
        self.skipped += from as u64;
    }

    fn ready(&self, at_end: bool) -> usize {
        let last = self.points.len().saturating_sub(1);
        if at_end {
            return last;
        }
        (self.laid..last)
            .take_while(|&i| self.points[i + 1].arc + self.context() <= self.points[last].arc)
            .count()
            + self.laid
    }

    /// Mix wet paint over short pieces of the path, at fixed arc intervals
    /// so event batching cannot change how often the reservoir picks up.
    fn wet_end(&self, start: usize, ready: usize, at_end: bool) -> Option<usize> {
        let span = (self.size * 0.45).clamp(8.0, 64.0);
        (start + 1..=ready)
            .find(|&i| self.points[i].arc >= self.points[start].arc + span)
            .or_else(|| (start < ready && at_end).then_some(ready))
    }

    /// The path as it lies on a canvas `by` times as large.
    fn larger(&self, by: f32) -> Vec<RibbonPoint> {
        self.points
            .iter()
            .map(|point| RibbonPoint {
                disc: Disc {
                    at: point.disc.at.map(|v| v * by),
                    radius: point.disc.radius * by,
                    strength: point.disc.strength,
                },
                arc: point.arc * by,
            })
            .collect()
    }

    /// The strip from point `start` to `end`, along `larger` when it is
    /// painted `by` times as large ([`Self::larger`]).
    fn section<'a>(
        &'a self,
        start: usize,
        end: usize,
        image: &'a TipImage,
        texture: Option<Texture<'a>>,
        larger: Option<(&'a [RibbonPoint], f32)>,
    ) -> Section<'a> {
        let (all, by) = larger.unwrap_or((&self.points, 1.0));
        let tile = self.size * by * image.width() as f32 / image.height().max(1) as f32;
        let from = self.from(start);
        let through = (end + 1..self.points.len())
            .find(|&i| self.points[i].arc > self.points[end].arc + self.context())
            .unwrap_or(self.points.len() - 1);
        let points = &all[from..=through];
        Section {
            points,
            painted: start - from..end - from,
            tile,
            ribbon: Ribbon::new(points, image, tile).painting(start - from..end - from),
            ink: &self.ink[from..=through],
            texture,
        }
    }
}

struct Section<'a> {
    points: &'a [RibbonPoint],
    painted: Range<usize>,
    tile: f32,
    ribbon: Ribbon<'a>,
    ink: &'a [Ink],
    texture: Option<Texture<'a>>,
}

impl Section<'_> {
    /// The coverage of every pixel of `rect`, row by row, its rows worked
    /// out in `runs` runs: the first here, the others on `pool`. Each
    /// value is the one [`Shape::coverage`] gives here. `pictures` and
    /// `paper` are what the section was made with.
    ///
    /// # Errors
    /// When a job of the pool failed.
    fn cover_shared(
        &self,
        rect: PixelRect,
        runs: usize,
        pool: &JobPool,
        pictures: &Arc<[TipImage]>,
        paper: Option<&StrokeTexture>,
        cover: &mut Vec<f32>,
    ) -> Result<(), String> {
        let wide = (rect.x1 - rect.x0) as usize;
        let rows = (rect.y1 - rect.y0) as usize;
        let per = rows.div_ceil(runs.max(1));
        let points: Arc<[RibbonPoint]> = self.points.into();
        let ink: Arc<[Ink]> = self.ink.into();
        let jobs: Vec<_> = (per..rows)
            .step_by(per)
            .map(|from| {
                let to = (from + per).min(rows);
                let (points, ink) = (Arc::clone(&points), Arc::clone(&ink));
                let (pictures, paper) = (Arc::clone(pictures), paper.cloned());
                let (painted, tile) = (self.painted.clone(), self.tile);
                pool.spawn("brush strip", move |_| {
                    let image = pictures.first().ok_or("no picture")?;
                    let section = Section {
                        points: &points,
                        painted: painted.clone(),
                        tile,
                        ribbon: Ribbon::new(&points, image, tile).painting(painted),
                        ink: &ink,
                        texture: paper.as_ref().map(StrokeTexture::texture),
                    };
                    let mut part = vec![0.0; (to - from) * wide];
                    let rows = rect.y0 + from as i32..rect.y0 + to as i32;
                    section.cover_rows(rect, rows, &mut part);
                    Ok(part)
                })
            })
            .collect();
        cover.clear();
        cover.resize(per.min(rows) * wide, 0.0);
        let first = rect.y0..rect.y0 + per.min(rows) as i32;
        self.cover_rows(rect, first, cover);
        let mut failed = None;
        for job in jobs {
            match job.wait() {
                Ok(part) => cover.extend(part),
                Err(error) => failed = Some(error.to_string()),
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// The coverage of the pixels of rows `rows` of `rect` in `out`,
    /// which is empty, looked at where [`Shape::span`] says.
    fn cover_rows(&self, rect: PixelRect, rows: Range<i32>, out: &mut [f32]) {
        let wide = (rect.x1 - rect.x0) as usize;
        for (row, y) in out.chunks_mut(wide.max(1)).zip(rows) {
            let y = y as f32 + 0.5;
            let Some((from, to)) = self.span(y) else {
                continue;
            };
            let from = rect.x0.max((from - 0.5).ceil() as i32);
            let to = rect.x1.min(((to - 0.5).floor() as i32).saturating_add(1));
            for x in from..to {
                row[(x - rect.x0) as usize] = self.coverage([x as f32 + 0.5, y]);
            }
        }
    }

    fn sample(&self, p: [f32; 2], color: bool) -> (f32, Option<[f32; 3]>) {
        let Some(sample) = self.ribbon.sample_at(p, color) else {
            return (0.0, None);
        };
        let a = self.ink[sample.segment];
        let b = self.ink[sample.segment + 1];
        let mix = |from: f32, to: f32| from + (to - from) * sample.t;
        let alpha = self.texture.as_ref().map_or(sample.alpha, |texture| {
            texture.apply_with(sample.alpha, p, mix(a.texture, b.texture))
        });
        let rgb = sample
            .rgb
            .or_else(|| color.then(|| std::array::from_fn(|i| mix(a.color[i], b.color[i]))));
        (alpha, rgb)
    }
}

impl Shape for Section<'_> {
    fn bounds(&self) -> PixelRect {
        self.ribbon.bounds()
    }

    fn span(&self, y: f32) -> Option<(f32, f32)> {
        self.ribbon.span(y)
    }

    fn coverage(&self, p: [f32; 2]) -> f32 {
        if self.texture.is_none() {
            self.ribbon.coverage(p)
        } else {
            self.sample(p, false).0
        }
    }
}

impl PaintStroke {
    pub(super) fn ribbon_pass(
        &mut self,
        points: &[StrokePoint],
        at_end: bool,
        tail: bool,
        backdrop: Option<&dyn Backdrop>,
    ) {
        let (Some(path), Some(image)) = (&mut self.ribbon, self.pictures.first()) else {
            return;
        };
        // A band, longer than it is high, is wide enough to show what
        // the pen does as it lands and lifts. A square picture's strip
        // ends as it always did.
        let band = image.width() > image.height();
        let kept = (band && tail).then(|| path.clone());
        let (length, widest) = (path.points.len(), path.widest);
        path.append(points, &self.planner);
        if band {
            if path.laid == 0 && path.skipped == 0 && (at_end || path.ready(false) > 0) {
                path.straighten_start();
            }
            if at_end {
                path.straighten_end();
            }
        }
        let ready = path.ready(at_end);
        let paper = self.texture.as_ref().filter(|t| t.per_dab());
        let texture = paper.map(StrokeTexture::texture);
        let mut start = path.laid;
        let by = f32::from(self.by);
        let larger = (self.by != 1).then(|| path.larger(by));
        let larger = larger.as_deref().map(|points| (points, by));
        match &mut self.target {
            Target::Coverage(buffer) => {
                let mut painter = if tail {
                    buffer.tail()
                } else {
                    buffer.committed()
                };
                if start < ready {
                    let section = path.section(start, ready, image, texture, larger);
                    let rect = section.bounds();
                    let area = (rect.x1 - rect.x0) as usize * (rect.y1 - rect.y0) as usize;
                    let runs = self.runs.min(area / WORTH_SHARING);
                    let pool = self.pool.as_ref().filter(|pool| pool.threads() > 1);
                    match pool.filter(|_| runs > 1) {
                        Some(pool) => {
                            let cover = &mut self.cover;
                            match section.cover_shared(
                                rect,
                                runs,
                                pool,
                                &self.pictures,
                                paper,
                                cover,
                            ) {
                                Ok(()) => painter.fill_cover(rect, cover),
                                Err(error) => self.failed = Some(error),
                            }
                        }
                        None => painter.fill(&section),
                    }
                }
                start = ready;
            }
            Target::Color(buffer) => {
                if tail {
                    buffer.clear_tail();
                }
                if start < ready {
                    let section = path.section(start, ready, image, texture, larger);
                    buffer.fill_sampled(tail, &section, path.ink[start].color, |p| {
                        section.sample(p, true)
                    });
                }
                start = ready;
            }
            Target::Wet(canvas) => {
                if let Some(backdrop) = backdrop {
                    let mut paint = |canvas: &mut crate::paint::wet::WetCanvas,
                                     ground: Ground<'_>| {
                        let mut budget = if tail {
                            crate::worker::SLICE_PIXELS
                        } else {
                            u64::MAX
                        };
                        while let Some(end) = path.wet_end(start, ready, at_end) {
                            let section = path.section(start, end, image, texture, larger);
                            canvas.ribbon_section(
                                ground,
                                section.bounds(),
                                path.points[end].disc,
                                path.ink[end].wet,
                                &mut budget,
                                |p| section.sample(p, true),
                            );
                            start = end;
                            if budget == 0 {
                                break;
                            }
                        }
                    };
                    if tail {
                        canvas.with_preview(backdrop, paint);
                    } else {
                        canvas.clear_preview();
                        paint(canvas, Ground::layer(backdrop));
                    }
                }
            }
        }
        if let Some(kept) = kept {
            *path = kept;
        } else if tail {
            path.points.truncate(length);
            path.ink.truncate(length);
            path.widest = widest;
        } else {
            path.laid = start;
            path.prune();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Disc, RibbonPoint, straight_end};

    /// A path through `places`, from its end inward.
    fn inward(places: &[[f32; 2]]) -> Vec<RibbonPoint> {
        let mut arc = 0.0;
        let mut points: Vec<_> = places
            .iter()
            .enumerate()
            .map(|(k, &at)| {
                if k > 0 {
                    let from = places[k - 1];
                    arc += (at[0] - from[0]).hypot(at[1] - from[1]);
                }
                let disc = Disc {
                    at,
                    radius: 20.0,
                    strength: 1.0,
                };
                RibbonPoint { disc, arc }
            })
            .collect();
        points.reverse();
        points
    }

    fn straight() -> Vec<[f32; 2]> {
        (0..=30).map(|k| [k as f32 * 2.0, 0.0]).collect()
    }

    #[test]
    fn a_hook_at_the_end_of_a_band_is_left_out() {
        let mut places = straight();
        assert_eq!(straight_end(&inward(&places), 6.0), None);

        // A rest on the last place.
        places.extend([[60.0, 0.0]; 2]);
        assert_eq!(
            straight_end(&inward(&places), 6.0),
            Some((2, [60.0, 0.0], 60.0))
        );

        // A hook to the side that still goes a pixel on.
        places.extend([[60.5, 1.0], [61.0, 2.5]]);
        let (drop, at, arc) = straight_end(&inward(&places), 6.0).unwrap();
        assert_eq!((drop, at, arc), (2, [61.0, 0.0], 61.0));

        // A hook back along the line, after a rest.
        let mut back = straight();
        back.extend([[60.0, 0.0], [59.0, 0.2], [58.0, 0.2]]);
        assert_eq!(
            straight_end(&inward(&back), 6.0),
            Some((3, [60.0, 0.0], 60.0))
        );
    }

    #[test]
    fn a_band_that_bends_on_purpose_or_is_short_stays_as_drawn() {
        // A turn further from the end than a hook.
        let mut corner = straight();
        corner.extend((1..=20).map(|k| [60.0, k as f32 * 2.0]));
        assert_eq!(straight_end(&inward(&corner), 6.0), None);
        // A curve.
        let curve: Vec<_> = (0..=60)
            .map(|k| {
                let turn = k as f32 / 60.0 * std::f32::consts::PI;
                [60.0 * turn.cos(), 60.0 * turn.sin()]
            })
            .collect();
        assert_eq!(straight_end(&inward(&curve), 6.0), None);
        // Too short to know which way it goes, and nothing at all.
        assert_eq!(
            straight_end(&inward(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]), 6.0),
            None
        );
        assert_eq!(straight_end(&inward(&[[0.0, 0.0]; 3]), 6.0), None);
        assert_eq!(straight_end(&[], 6.0), None);
    }
}
