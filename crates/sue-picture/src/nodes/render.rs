//! Draws a [`Plan`], in float from the layers to the Output.
//!
//! Pictures are straight RGBA of 0 to 1 in display values, as the layers
//! are composited in, so the canvas through a graph is the canvas to the
//! last bit. An export goes tile by tile, each node working on the part of
//! its input that the tile needs, so a large picture never lies in memory
//! as floats. A preview averages every source over square blocks first and
//! does the rest at that size.

use std::sync::Arc;

use sue_core::{Arena, Depth, EntityId, PixelFormat, RasterTile2D};
use sue_model::{BlendMode, picture};

use super::{Op, Pass, Plan, Source};
use crate::composite::{Floats, FrameView, RenderOptions, checker, signature};
use crate::depth::Samples;
use crate::doc;
use crate::filters::{blur_pixels, by_rows, reach_of_blur};
use crate::three::world::{
    self,
    render::passes::{self, Stage},
};
use crate::transform::Interpolation;

/// Pixels a side that are worked at once.
const TILE: u32 = 1024;
/// From here on a distance is that of no surface.
pub(super) const NOWHERE: f32 = passes::FAR * 0.5;
/// Where a distance is half as bright when it is looked at: what a new
/// World Space camera has in front of it.
const HALFWAY: f32 = 4.0;
/// Samples a side for a pixel of something made much smaller.
const FINEST: u32 = 8;

/// Left, top, right, bottom.
type Rect = [u32; 4];

fn sides([x0, y0, x1, y1]: Rect) -> [usize; 2] {
    [
        x1.saturating_sub(x0) as usize,
        y1.saturating_sub(y0) as usize,
    ]
}

fn grown([x0, y0, x1, y1]: Rect, by: u32, size: [u32; 2]) -> Rect {
    [
        x0.saturating_sub(by),
        y0.saturating_sub(by),
        x1.saturating_add(by).min(size[0]),
        y1.saturating_add(by).min(size[1]),
    ]
}

fn around(a: Rect, b: Rect) -> Rect {
    match (sides(a).contains(&0), sides(b).contains(&0)) {
        (true, _) => b,
        (_, true) => a,
        _ => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    }
}

/// A part of a picture, or of the distances behind it.
struct Image {
    rect: Rect,
    /// Four values a pixel, or its distance alone.
    values: Vec<f32>,
    depth: bool,
}

impl Image {
    fn clear(rect: Rect) -> Self {
        let [w, h] = sides(rect);
        Self::color(rect, vec![0.0; w * h * 4])
    }

    fn color(rect: Rect, values: Vec<f32>) -> Self {
        Self {
            rect,
            values,
            depth: false,
        }
    }

    /// The values of `rect`, clear outside.
    fn cut(&self, rect: Rect, channels: usize, outside: f32) -> Vec<f32> {
        let [w, h] = sides(rect);
        let mut out = vec![outside; w * h * channels];
        let left = rect[0].max(self.rect[0]);
        let right = rect[2].min(self.rect[2]);
        if left >= right || w == 0 {
            return out;
        }
        let stride = sides(self.rect)[0] * channels;
        by_rows(&mut out, w * channels, |row, line| {
            let y = rect[1] + row as u32;
            if y < self.rect[1] || y >= self.rect[3] {
                return;
            }
            let from = (y - self.rect[1]) as usize * stride;
            let from = from + (left - self.rect[0]) as usize * channels;
            let to = (left - rect[0]) as usize * channels;
            let count = (right - left) as usize * channels;
            line[to..to + count].copy_from_slice(&self.values[from..from + count]);
        });
        out
    }

    /// The pixels of `rect`. A distance is gray, the nearer the brighter.
    fn pixels(&self, rect: Rect) -> Vec<f32> {
        if !self.depth {
            return self.cut(rect, 4, 0.0);
        }
        let depth = self.cut(rect, 1, passes::FAR);
        let gray = |depth: f32| HALFWAY / (HALFWAY + depth.max(0.0));
        depth
            .into_iter()
            .flat_map(|depth| {
                let light = gray(depth);
                [light, light, light, 1.0]
            })
            .collect()
    }
}

/// The picture the steps run at.
#[derive(Clone, Copy)]
struct Frame {
    /// Its own pixels.
    canvas: [u32; 2],
    /// How many of them one worked pixel stands for, across and down.
    step: u32,
}

impl Frame {
    fn size(self) -> [u32; 2] {
        self.canvas.map(|side| side.div_ceil(self.step))
    }

    fn length(self, pixels: f32) -> f32 {
        pixels / self.step as f32
    }

    /// Where a Transform finds the pixel at `(x, y)`: the map
    /// `(a x + b y + tx, -b x + a y + ty)`.
    fn back(self, by: [f32; 2], scale: f32, turn: f32) -> [f32; 4] {
        let (sin, cos) = turn.to_radians().sin_cos();
        let (a, b) = (cos / scale, sin / scale);
        let middle = self.canvas.map(|side| self.length(side as f32) / 2.0);
        let to = [0, 1].map(|axis| middle[axis] + self.length(by[axis]));
        [
            a,
            b,
            middle[0] - a * to[0] - b * to[1],
            middle[1] + b * to[0] - a * to[1],
        ]
    }

    /// The part of its inputs `op` needs for `rect`.
    fn reach(self, op: &Op, rect: Rect) -> Rect {
        let size = self.size();
        match *op {
            Op::Blur { radius } | Op::Glow { radius, .. } => {
                grown(rect, reach_of_blur(self.length(radius)), size)
            }
            Op::Transform { by, scale, turn } => {
                let map = self.back(by, scale, turn);
                let [x0, y0, x1, y1] = rect.map(|edge| edge as f32);
                let ends = [[x0, y0], [x1, y0], [x0, y1], [x1, y1]].map(|p| seen(map, p));
                let low = |axis: usize| ends.iter().map(|p| p[axis]).fold(f32::MAX, f32::min);
                let high = |axis: usize| ends.iter().map(|p| p[axis]).fold(f32::MIN, f32::max);
                // A sample lies between its four neighbours.
                let edge = |value: f32, side: u32| value.clamp(0.0, side as f32) as u32;
                [
                    edge(low(0) - 1.0, size[0]),
                    edge(low(1) - 1.0, size[1]),
                    edge((high(0) + 1.0).ceil(), size[0]),
                    edge((high(1) + 1.0).ceil(), size[1]),
                ]
            }
            _ => rect,
        }
    }
}

fn seen([a, b, tx, ty]: [f32; 4], [x, y]: [f32; 2]) -> [f32; 2] {
    [a * x + b * y + tx, a * y - b * x + ty]
}

/// Runs `plan` over `rect`. `None` once `cancelled` says so.
fn run(
    plan: &Plan,
    frame: Frame,
    rect: Rect,
    mut source: impl FnMut(Source, Rect) -> Option<Arc<Image>>,
    cancelled: &dyn Fn() -> bool,
) -> Option<Arc<Image>> {
    let count = plan.steps.len();
    let mut needed = vec![[0; 4]; count];
    let mut uses = vec![0_usize; count];
    if let (Some(last), Some(uses)) = (needed.last_mut(), uses.last_mut()) {
        *last = rect;
        *uses = 1;
    }
    for (index, step) in plan.steps.iter().enumerate().rev() {
        let part = frame.reach(&step.op, needed[index]);
        for input in step.inputs.into_iter().flatten() {
            needed[input] = around(needed[input], part);
            uses[input] += 1;
        }
    }
    let mut done: Vec<Option<Arc<Image>>> = vec![None; count];
    for (index, step) in plan.steps.iter().enumerate() {
        if cancelled() {
            return None;
        }
        let rect = needed[index];
        let image = match step.op {
            Op::Source(from) => source(from, rect)?,
            _ => {
                let inputs = step.inputs.map(|input| done[input?].clone());
                Arc::new(apply(&step.op, frame, rect, &inputs))
            }
        };
        done[index] = Some(image);
        for input in step.inputs.into_iter().flatten() {
            uses[input] -= 1;
            if uses[input] == 0 {
                done[input] = None;
            }
        }
    }
    done.pop()?
}

fn apply(op: &Op, frame: Frame, rect: Rect, inputs: &[Option<Arc<Image>>; 3]) -> Image {
    let [w, h] = sides(rect);
    if w == 0 || h == 0 {
        return Image::clear(rect);
    }
    let part = frame.reach(op, rect);
    let [across, down] = sides(part).map(|side| side as u32);
    let Some(first) = &inputs[0] else {
        return match (op, &inputs[1]) {
            (Op::Merge { .. }, Some(bottom)) => Image::color(rect, bottom.pixels(rect)),
            _ => Image::clear(rect),
        };
    };
    let values = match *op {
        Op::Source(_) => return Image::clear(rect),
        Op::Merge { blend, opacity } => {
            let mut out = match &inputs[1] {
                Some(bottom) => bottom.pixels(rect),
                None => vec![0.0; w * h * 4],
            };
            let mask = inputs[2].as_ref().map(|mask| mask.pixels(rect));
            merge(
                &mut out,
                &first.pixels(rect),
                mask.as_deref(),
                blend,
                opacity,
                w,
            );
            out
        }
        Op::Color(ref filter) => {
            let mut out = first.pixels(rect);
            by_rows(&mut out, w * 4, |_, row| {
                for pixel in row.as_chunks_mut::<4>().0 {
                    if pixel[3] > 0.0 {
                        let [r, g, b, _] = filter.at_point(*pixel, 0, 0);
                        *pixel = [
                            r.clamp(0.0, 1.0),
                            g.clamp(0.0, 1.0),
                            b.clamp(0.0, 1.0),
                            pixel[3],
                        ];
                    }
                }
            });
            out
        }
        Op::Blur { radius } => {
            let mut soft = Image::color(part, first.pixels(part));
            soften(&mut soft.values, across, down, frame.length(radius));
            soft.cut(rect, 4, 0.0)
        }
        Op::Glow {
            strength,
            radius,
            threshold,
        } => {
            let mut light = first.pixels(part);
            by_rows(&mut light, across as usize * 4, |_, row| {
                for [r, g, b, a] in row.as_chunks_mut::<4>().0 {
                    let peak = r.max(*g).max(*b);
                    *a *= ((peak - threshold) / (1.0 - threshold).max(1e-3)).clamp(0.0, 1.0);
                }
            });
            soften(&mut light, across, down, frame.length(radius));
            let light = Image::color(part, light).cut(rect, 4, 0.0);
            let mut out = first.pixels(rect);
            merge(&mut out, &light, None, BlendMode::AddGlow, strength, w);
            out
        }
        Op::Transform { by, scale, turn } => {
            let map = frame.back(by, scale, turn);
            // One sample would miss most of what a pixel covers.
            let fine = ((0.75 / scale).ceil() as u32).clamp(1, FINEST);
            let from = first.pixels(part);
            let mut out = vec![0.0; w * h * 4];
            by_rows(&mut out, w * 4, |row, line| {
                for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let mut sum = [0.0; 4];
                    for sample in 0..fine * fine {
                        let inner =
                            [sample % fine, sample / fine].map(|n| (n as f32 + 0.5) / fine as f32);
                        let at = [
                            rect[0] as f32 + x as f32 + inner[0],
                            rect[1] as f32 + row as f32 + inner[1],
                        ];
                        let [x, y] = seen(map, at);
                        let [r, g, b, a] = Interpolation::Smooth.sample(
                            &from,
                            across,
                            down,
                            x - part[0] as f32,
                            y - part[1] as f32,
                        );
                        for (sum, value) in sum.iter_mut().zip([r * a, g * a, b * a, a]) {
                            *sum += value;
                        }
                    }
                    *pixel = straight(sum, (fine * fine) as f32);
                }
            });
            out
        }
        Op::Mask { depth, invert } => {
            let cover: Vec<f32> = match depth {
                Some([near, far]) if first.depth => first
                    .cut(rect, 1, passes::FAR)
                    .into_iter()
                    .map(|depth| {
                        let wide = far - near;
                        let wide = if wide.abs() < 1e-4 { 1e-4 } else { wide };
                        ((depth - near) / wide).clamp(0.0, 1.0)
                    })
                    .collect(),
                // It goes by distance and there is none.
                Some(_) => return Image::clear(rect),
                None => {
                    let seen = first.pixels(rect);
                    seen.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
                }
            };
            let turned = |cover: f32| if invert { 1.0 - cover } else { cover };
            cover
                .into_iter()
                .flat_map(|cover| [1.0, 1.0, 1.0, turned(cover)])
                .collect()
        }
    };
    Image::color(rect, values)
}

fn straight(sum: [f32; 4], count: f32) -> [f32; 4] {
    if sum[3] <= 0.0 {
        return [0.0; 4];
    }
    let color = |value: f32| (value / sum[3]).clamp(0.0, 1.0);
    [
        color(sum[0]),
        color(sum[1]),
        color(sum[2]),
        (sum[3] / count).clamp(0.0, 1.0),
    ]
}

fn soften(pixels: &mut [f32], width: u32, height: u32, radius: f32) {
    // The softest blur there is takes in the pixels next to it.
    if radius >= 0.25 {
        blur_pixels(pixels, width, height, radius);
    }
}

fn merge(
    bottom: &mut [f32],
    top: &[f32],
    mask: Option<&[f32]>,
    blend: BlendMode,
    opacity: f32,
    width: usize,
) {
    let stride = width * 4;
    by_rows(bottom, stride, |y, row| {
        let range = y * stride..(y + 1) * stride;
        let top = top[range.clone()].as_chunks::<4>().0;
        let mask = mask.map(|mask| mask[range].as_chunks::<4>().0);
        for (x, (pixel, &[r, g, b, a])) in
            row.as_chunks_mut::<4>().0.iter_mut().zip(top).enumerate()
        {
            let cover = mask.map_or(1.0, |mask| mask[x][3]);
            let alpha = (a * opacity * cover).min(1.0);
            *pixel = blend.composite(*pixel, [r, g, b, alpha]);
        }
    });
}

/// What a stage adds to the one before it: the thinnest layer that laid
/// over `before` gives the color of `after`. Where the picture is not
/// solid the two together can come out a little more solid than it.
fn added(before: &mut [f32], after: &[f32], width: usize) {
    let stride = width * 4;
    by_rows(before, stride, |y, row| {
        let after = after[y * stride..(y + 1) * stride].as_chunks::<4>().0;
        for (pixel, after) in row.as_chunks_mut::<4>().0.iter_mut().zip(after) {
            *pixel = layer_between(*pixel, *after);
        }
    });
}

fn layer_between(before: [f32; 4], after: [f32; 4]) -> [f32; 4] {
    let under = before[3];
    if under <= 0.0 {
        return after;
    }
    let step: [f32; 3] = std::array::from_fn(|channel| after[channel] - before[channel]);
    // How many times its step a color can go on in the same direction.
    let far = step
        .iter()
        .zip(after)
        .filter(|(step, _)| step.abs() > 1e-6)
        .map(|(&step, after)| {
            if step > 0.0 {
                (1.0 - after) / step
            } else {
                after / -step
            }
        })
        .fold(f32::INFINITY, f32::min);
    let mut cover = if far.is_finite() {
        under / (far + under)
    } else {
        0.0
    };
    if under < 1.0 {
        cover = cover.max((after[3] - under) / (1.0 - under));
    }
    if cover <= 0.0 {
        return [0.0; 4];
    }
    let cover = cover.min(1.0);
    let on = under * (1.0 - cover) / cover;
    let color = |channel: usize| (after[channel] + on * step[channel]).clamp(0.0, 1.0);
    [color(0), color(1), color(2), cover]
}

/// Where the pixels of a source come from while its frames are drawn.
enum Feed<'a> {
    Layers(Floats<'a>),
    /// A stage of a World Space camera and the one before it.
    Stages(Box<[Floats<'a>; 2]>),
    Depth {
        seen: Option<FrameView>,
        depth: Vec<f32>,
    },
    File(Samples),
    Nothing,
}

/// Draws the graph of one picture, frame after frame. What a frame shares
/// with the one before it is not drawn again.
pub struct Renderer<'a> {
    arena: &'a Arena,
    picture: EntityId,
    options: RenderOptions,
    canvas: [u32; 2],
    feeds: Vec<(Source, Feed<'a>)>,
}

impl std::fmt::Debug for Renderer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("picture", &self.picture)
            .field("sources", &self.feeds.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Renderer<'a> {
    /// A renderer of `picture`, which is held still for as long.
    #[must_use]
    pub fn new(arena: &'a Arena, picture: EntityId, options: RenderOptions) -> Self {
        let canvas = arena.get_by_id(picture).ok().and_then(picture::size);
        Self {
            arena,
            picture,
            options,
            canvas: canvas.unwrap_or_default(),
            feeds: Vec::new(),
        }
    }

    /// The frame `view` shows through its graph, at the picture's depth.
    pub fn flatten(&mut self, view: &FrameView) -> Option<RasterTile2D> {
        let [w, h] = self.canvas;
        let whole = [0, 0, w, h];
        if crate::depth::is_deep(self.arena, self.picture) {
            let pixels: Vec<u16> = self.draw(view, whole);
            RasterTile2D::from_samples16(w, h, PixelFormat::Rgba8, &pixels).ok()
        } else {
            RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, self.draw(view, whole)).ok()
        }
    }

    /// The same in float, not rounded at all.
    pub fn float(&mut self, view: &FrameView) -> Option<RasterTile2D> {
        let [w, h] = self.canvas;
        RasterTile2D::from_f32(w, h, self.draw(view, [0, 0, w, h])).ok()
    }

    /// A part of the frame as straight RGBA samples. Clear without a graph.
    pub fn draw<S: Depth>(&mut self, view: &FrameView, rect: Rect) -> Vec<S> {
        let [w, h] = sides(rect);
        let mut out = vec![S::ZERO; w * h * 4];
        let Some(plan) = view.graph.clone() else {
            return out;
        };
        self.go_to(&plan, view);
        let frame = Frame {
            canvas: self.canvas,
            step: 1,
        };
        for top in (rect[1]..rect[3]).step_by(TILE as usize) {
            for left in (rect[0]..rect[2]).step_by(TILE as usize) {
                let tile = [
                    left,
                    top,
                    (left + TILE).min(rect[2]),
                    (top + TILE).min(rect[3]),
                ];
                let source = |source, rect| Some(Arc::new(self.part(source, rect)));
                let Some(drawn) = run(&plan, frame, tile, source, &|| false) else {
                    return out;
                };
                let drawn = drawn.pixels(tile);
                let stride = sides(tile)[0] * 4;
                let at = (left - rect[0]) as usize * 4;
                let rows = out.chunks_exact_mut(w * 4).skip((top - rect[1]) as usize);
                for (row, line) in rows.zip(drawn.chunks_exact(stride)) {
                    for (sample, value) in row[at..at + stride].iter_mut().zip(line) {
                        *sample = S::of_unit(*value);
                    }
                }
            }
        }
        out
    }

    /// Gets every source of `plan` ready for the frame `view` shows.
    fn go_to(&mut self, plan: &Plan, view: &FrameView) {
        let mut view = view.clone();
        view.graph = None;
        let wanted = |source: &Source| plan.steps.iter().any(|step| step.op == Op::Source(*source));
        self.feeds.retain(|(source, _)| wanted(source));
        for step in &plan.steps {
            let Op::Source(source) = step.op else {
                continue;
            };
            let index = self.feeds.iter().position(|(known, _)| *known == source);
            let mut feed = match index {
                Some(index) => self.feeds.swap_remove(index).1,
                None => Feed::Nothing,
            };
            self.show(source, &mut feed, &view);
            self.feeds.push((source, feed));
        }
    }

    fn show(&self, source: Source, feed: &mut Feed<'a>, view: &FrameView) {
        let floats = || Floats::new(self.arena, self.picture, self.options);
        match source {
            Source::Canvas => {
                if !matches!(feed, Feed::Layers(_)) {
                    *feed = Feed::Layers(floats());
                }
                if let Feed::Layers(floats) = feed {
                    floats.show(view.clone());
                }
            }
            Source::Layer(layer) => {
                let gone = std::iter::once(layer)
                    .chain(doc::folders_around(self.arena, layer))
                    .any(|id| view.hidden.contains(&id));
                if gone {
                    *feed = Feed::Nothing;
                    return;
                }
                if !matches!(feed, Feed::Layers(_)) {
                    *feed = Feed::Layers(floats());
                }
                if let Feed::Layers(floats) = feed {
                    floats.show(self.only(layer, view));
                }
            }
            Source::World(camera, Pass::Stage(stage)) => {
                if !matches!(feed, Feed::Stages(_)) {
                    *feed = Feed::Stages(Box::new([floats(), floats()]));
                }
                if let Feed::Stages(both) = feed {
                    let before = Stage::ALL
                        .into_iter()
                        .take_while(|other| *other != stage)
                        .last();
                    for (floats, stage) in both.iter_mut().zip([before, Some(stage)]) {
                        if let Some(stage) = stage {
                            let mut view = self.only(camera, view);
                            view.world_stage = stage;
                            floats.show(view);
                        }
                    }
                }
            }
            Source::World(camera, Pass::Depth) => {
                if let Feed::Depth { seen, .. } = feed
                    && seen.as_ref() == Some(view)
                {
                    return;
                }
                let surfaces = passes::surfaces(
                    self.arena,
                    self.picture,
                    camera,
                    self.canvas,
                    Some(view),
                    None,
                );
                *feed = Feed::Depth {
                    seen: Some(view.clone()),
                    depth: surfaces.map(|surfaces| surfaces.depth).unwrap_or_default(),
                };
            }
            Source::File(file) => {
                if !matches!(feed, Feed::File(_)) {
                    let placed = doc::raster(self.arena, file)
                        .and_then(|raster| doc::fitted(raster, self.canvas))
                        .and_then(|raster| Samples::of(&raster));
                    *feed = placed.map_or(Feed::Nothing, Feed::File);
                }
            }
            Source::Nothing => {}
        }
    }

    /// `view` with everything but `layer` left out.
    fn only(&self, layer: EntityId, view: &FrameView) -> FrameView {
        let others = picture::layers(self.arena, self.picture)
            .into_iter()
            .filter(|&id| {
                id != layer
                    && !doc::is_folder(self.arena, id)
                    && !doc::folders_around(self.arena, id).contains(&layer)
                    // A World Space camera still has to see them.
                    && world::owner(self.arena, id).is_none()
            });
        let mut view = view.clone().hiding(others);
        view.alone = Some(layer);
        view
    }

    fn part(&mut self, source: Source, rect: Rect) -> Image {
        let [w, h] = sides(rect);
        let feed = self.feeds.iter_mut().find(|(known, _)| *known == source);
        let Some((_, feed)) = feed.filter(|_| w > 0 && h > 0) else {
            return Image::clear(rect);
        };
        match feed {
            Feed::Layers(floats) => Image::color(rect, floats.part(rect)),
            Feed::Stages(both) => {
                let [before, after] = &mut **both;
                let after = after.part(rect);
                if matches!(source, Source::World(_, Pass::Stage(Stage::Color))) {
                    return Image::color(rect, after);
                }
                let mut out = before.part(rect);
                added(&mut out, &after, w);
                Image::color(rect, out)
            }
            Feed::Depth { depth, .. } => {
                let across = self.canvas[0] as usize;
                let row = |y: u32| {
                    let from = y as usize * across;
                    depth.get(from + rect[0] as usize..from + rect[2] as usize)
                };
                let mut values = Vec::with_capacity(w * h);
                for y in rect[1]..rect[3] {
                    match row(y) {
                        Some(row) => values.extend_from_slice(row),
                        None => values.resize(values.len() + w, passes::FAR),
                    }
                }
                Image {
                    rect,
                    values,
                    depth: true,
                }
            }
            Feed::File(Samples::Bytes(samples)) => file(samples, self.canvas, rect),
            Feed::File(Samples::Deep(samples)) => file(samples, self.canvas, rect),
            Feed::Nothing => Image::clear(rect),
        }
    }

    /// A source averaged over blocks of `step` pixels a side. A distance is
    /// the one in the middle.
    fn small(
        &mut self,
        source: Source,
        frame: Frame,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Image> {
        let [w, h] = frame.size();
        let step = frame.step;
        let mut out: Option<Image> = None;
        // A band of the canvas of about a tile's pixels at a time.
        let rows = (TILE * TILE / (self.canvas[0].max(1) * step).max(1)).max(1);
        for top in (0..h).step_by(rows as usize) {
            if cancelled() {
                return None;
            }
            let bottom = (top + rows).min(h);
            let rect = [
                0,
                top * step,
                self.canvas[0],
                (bottom * step).min(self.canvas[1]),
            ];
            let band = self.part(source, rect);
            let channels = if band.depth { 1 } else { 4 };
            let whole = out.get_or_insert_with(|| Image {
                rect: [0, 0, w, h],
                values: Vec::with_capacity(w as usize * h as usize * channels),
                depth: band.depth,
            });
            let mut rows = vec![0.0; w as usize * (bottom - top) as usize * channels];
            by_rows(&mut rows, w as usize * channels, |row, line| {
                averaged(&band, row as u32, step, line);
            });
            whole.values.extend(rows);
        }
        out
    }
}

fn file<S: Depth>(samples: &[S], canvas: [u32; 2], rect: Rect) -> Image {
    let across = canvas[0] as usize * 4;
    let columns = rect[0] as usize * 4..rect[2] as usize * 4;
    let rows = samples.chunks_exact(across.max(1));
    let values = rows
        .skip(rect[1] as usize)
        .take(sides(rect)[1])
        .flat_map(|row| row[columns.clone()].iter().map(|sample| sample.unit()))
        .collect();
    Image::color(rect, values)
}

fn averaged(band: &Image, row: u32, step: u32, line: &mut [f32]) {
    let [w, h] = sides(band.rect);
    let step = step as usize;
    let rows = row as usize * step..((row as usize + 1) * step).min(h);
    if band.depth {
        let y = (rows.start + step / 2).min(h - 1);
        for (x, out) in line.iter_mut().enumerate() {
            *out = band.values[y * w + (x * step + step / 2).min(w - 1)];
        }
        return;
    }
    let pixels = band.values.as_chunks::<4>().0;
    for (x, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let columns = x * step..((x + 1) * step).min(w);
        let mut sum = [0.0; 4];
        for y in rows.clone() {
            for [r, g, b, a] in &pixels[y * w + columns.start..y * w + columns.end] {
                for (sum, value) in sum.iter_mut().zip([r * a, g * a, b * a, *a]) {
                    *sum += value;
                }
            }
        }
        *out = match step {
            1 => pixels[rows.start * w + x],
            _ => straight(sum, (rows.len() * columns.len()) as f32),
        };
    }
}

/// The sources of the last previews at their small size, so moving a
/// slider only draws what comes after them.
#[derive(Default)]
pub struct Kept {
    seen: Option<Seen>,
    sources: Vec<(Source, Arc<Image>)>,
}

#[cfg(test)]
impl Kept {
    pub(super) fn sources(&self) -> usize {
        self.sources.len()
    }

    pub(super) fn first(&self) -> *const f32 {
        self.sources[0].1.values.as_ptr()
    }
}

#[derive(PartialEq)]
struct Seen {
    picture: EntityId,
    layers: Vec<(EntityId, u64)>,
    view: FrameView,
    options: RenderOptions,
    step: u32,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("sources", &self.sources.len())
            .finish_non_exhaustive()
    }
}

impl Renderer<'_> {
    /// The frame `view` shows through its graph with `step` pixels of the
    /// canvas in one, across and down, over a checkerboard whose squares
    /// are eight times `check` of these pixels: opaque RGBA8 pixels and
    /// their size. `None` once `cancelled` says so.
    pub fn preview(
        &mut self,
        view: &FrameView,
        step: u32,
        check: f32,
        kept: &mut Kept,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Vec<u8>, [u32; 2])> {
        let plan = view.graph.clone()?;
        let frame = Frame {
            canvas: self.canvas,
            step: step.max(1),
        };
        let size @ [w, h] = frame.size();
        if w == 0 || h == 0 {
            return None;
        }
        let mut plain = view.clone();
        plain.graph = None;
        let now = Seen {
            picture: self.picture,
            layers: signature(self.arena, self.picture),
            view: plain,
            options: self.options,
            step: frame.step,
        };
        if kept.seen.as_ref() != Some(&now) {
            kept.sources.clear();
            kept.seen = Some(now);
        }
        let sources = &mut kept.sources;
        let source = |source: Source, _: Rect| {
            if let Some((_, image)) = sources.iter().find(|(known, _)| *known == source) {
                return Some(image.clone());
            }
            let alone = Plan {
                steps: vec![super::Step {
                    op: Op::Source(source),
                    inputs: [None; 3],
                }],
            };
            self.go_to(&alone, view);
            let image = Arc::new(self.small(source, frame, cancelled)?);
            sources.push((source, image.clone()));
            Some(image)
        };
        let drawn = run(&plan, frame, [0, 0, w, h], source, cancelled)?;
        let wanted = |source: &Source| plan.steps.iter().any(|step| step.op == Op::Source(*source));
        sources.retain(|(source, _)| wanted(source));
        let drawn = drawn.pixels([0, 0, w, h]);
        let mut out = vec![0; drawn.len()];
        let square = |at: usize| (at as f32 / check.max(0.01)) as u32;
        by_rows(&mut out, w as usize * 4, |y, row| {
            let line = &drawn[y * w as usize * 4..][..w as usize * 4];
            let pixels = row.as_chunks_mut::<4>().0.iter_mut();
            for (x, (out, [r, g, b, a])) in pixels.zip(line.as_chunks::<4>().0).enumerate() {
                let under = checker(square(x), square(y)) * (1.0 - a);
                *out = [r * a + under, g * a + under, b * a + under, 1.0].map(u8::of_unit);
            }
        });
        Some((out, size))
    }
}
