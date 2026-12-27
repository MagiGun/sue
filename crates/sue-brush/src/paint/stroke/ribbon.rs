//! Continuous picture strips. Geometry, tip color and paper all use
//! the same nearest segment in both the committed and provisional stroke.

use super::{
    Backdrop, PaintStroke, PixelRect, Planner, StrokePoint, StrokeTexture, Target, Texture,
    TipImage,
};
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

impl RibbonPath {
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

    fn section<'a>(
        &'a self,
        start: usize,
        end: usize,
        image: &'a TipImage,
        texture: Option<Texture<'a>>,
    ) -> Section<'a> {
        let tile = self.size * image.width() as f32 / image.height().max(1) as f32;
        let from = self.from(start);
        let through = (end + 1..self.points.len())
            .find(|&i| self.points[i].arc > self.points[end].arc + self.context())
            .unwrap_or(self.points.len() - 1);
        Section {
            ribbon: Ribbon::new(&self.points[from..=through], image, tile)
                .painting(start - from..end - from),
            ink: &self.ink[from..=through],
            texture,
        }
    }
}

struct Section<'a> {
    ribbon: Ribbon<'a>,
    ink: &'a [Ink],
    texture: Option<Texture<'a>>,
}

impl Section<'_> {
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
        let (length, widest) = (path.points.len(), path.widest);
        path.append(points, &self.planner);
        let ready = path.ready(at_end);
        let texture = self
            .texture
            .as_ref()
            .filter(|t| t.per_dab())
            .map(StrokeTexture::texture);
        let mut start = path.laid;
        match &mut self.target {
            Target::Coverage(buffer) => {
                let mut painter = if tail {
                    buffer.tail()
                } else {
                    buffer.committed()
                };
                if start < ready {
                    painter.fill(&path.section(start, ready, image, texture));
                }
                start = ready;
            }
            Target::Color(buffer) => {
                if tail {
                    buffer.clear_tail();
                }
                if start < ready {
                    let section = path.section(start, ready, image, texture);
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
                            let section = path.section(start, end, image, texture);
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
        if tail {
            path.points.truncate(length);
            path.ink.truncate(length);
            path.widest = widest;
        } else {
            path.laid = start;
            path.prune();
        }
    }
}
