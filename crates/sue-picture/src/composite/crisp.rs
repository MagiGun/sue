//! Parts of the picture in more detail than its pixels, for a view closer
//! than 100 %: the lines of vector layers are painted larger
//! ([`Sharp`](crate::vector::Sharp)) and everything else keeps its pixels,
//! and the same compositing that makes the ordinary picture lays them over
//! each other, once for every finer pixel. So blend modes, opacity,
//! clipping, masks, folders and corrections come out as they do in the
//! picture itself.
//!
//! The work is split in two. The thread that draws the interface copies
//! what a part of the picture needs ([`CrispLayers::hold`], a few small
//! cuts of the layers); another thread composites it
//! ([`CrispPart::render`]). A part keeps the ordinary pixels it stands in
//! for beside the finer ones, so whoever shows it can leave out what has
//! changed since.

use std::borrow::Cow;

use sue_core::{Arena, PixelFormat, RasterTile2D};
use sue_model::picture::LayerStyle;

use super::gather::{Correction, Layer, Source, prepare};
use super::rows::{fold_picked, fold_plain_picked, pick_rows, picks_plain, shown, visible_picks};
use super::tiles::{key_of, mix};
use super::{Compositor, one_worker};
use crate::vector::{Sharp, is_vector};

/// The most pixels of one layer a part copies: a layer seen from so far
/// that it takes more is not worth holding.
const MOST: u64 = 1 << 22;

/// A picture's layers as the screen shows them now, to hold parts of.
pub struct CrispLayers<'a> {
    arena: &'a Arena,
    layers: Vec<Layer<'a>>,
    /// A number for each shown layer without what its pixels are, a
    /// folder's before its members'.
    keys: Vec<u64>,
    size: [u32; 2],
}

impl std::fmt::Debug for CrispLayers<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrispLayers")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Some layer cannot be held for another thread: the part shows as it is.
struct Unheld;

/// Whether the lines of `layer` may show in more detail: a vector layer
/// seen as it is, with no effect that draws in whole pixels or looks at
/// neighbors.
fn may_be_crisp(arena: &Arena, layer: &Layer<'_>) -> bool {
    layer.style.visible
        && matches!(
            &layer.source,
            Source::Raster {
                raster: Cow::Borrowed(_),
                ..
            }
        )
        && layer.warp.is_none()
        && layer.bend.is_none()
        && layer.live.is_none()
        && !layer.effects.needs_area()
        && layer.effects.tone.is_none()
        && layer.effects.expression == 0
        && layer.id.is_some_and(|id| is_vector(arena, id))
}

fn any_crisp(arena: &Arena, layers: &[Layer<'_>]) -> bool {
    layers.iter().any(|layer| match &layer.source {
        Source::Group(members) => layer.style.visible && any_crisp(arena, members),
        _ => may_be_crisp(arena, layer),
    })
}

impl Compositor {
    /// The layers as the screen shows them now, to have parts of the
    /// picture painted in more detail; `None` where that has nothing to
    /// give (no vector layer shows) or no use (a stroke is being painted).
    pub fn crisp<'a>(&mut self, arena: &'a Arena) -> Option<CrispLayers<'a>> {
        if self.live.is_some() {
            return None;
        }
        // From the picture: this compositor may never have made its image,
        // while the graphics card shows it.
        let size = sue_model::picture::size(arena.get_by_id(self.picture).ok()?)?;
        let mut layers = self.screen_layers(arena);
        if !any_crisp(arena, &layers) {
            return None;
        }
        self.attach(arena, &mut layers, false);
        let mut keys = Vec::new();
        number(arena, &layers, &mut keys);
        Some(CrispLayers {
            arena,
            layers,
            keys,
            size,
        })
    }
}

fn number(arena: &Arena, layers: &[Layer<'_>], keys: &mut Vec<u64>) {
    for layer in layers.iter().filter(|layer| layer.style.visible) {
        keys.push(key_of(arena, layer, false));
        if let Source::Group(members) = &layer.source {
            number(arena, members, keys);
        }
    }
}

impl CrispLayers<'_> {
    /// How many picture pixels a side a part has that is painted `scale`
    /// times as large: about 512 finer ones, whatever the scale.
    #[must_use]
    pub const fn side(scale: u32) -> u32 {
        512 / scale.next_power_of_two()
    }

    /// The size of the picture.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        self.size
    }

    /// `core` (`[x0, y0, x1, y1]` of the picture) and the pixels around
    /// it, which the screen needs to go over its edges without a seam.
    fn around(&self, core: [u32; 4]) -> [u32; 4] {
        [
            core[0].saturating_sub(1),
            core[1].saturating_sub(1),
            (core[2] + 1).min(self.size[0]),
            (core[3] + 1).min(self.size[1]),
        ]
    }

    /// A number for what the picture shows in `core`, `[x0, y0, x1, y1]`.
    /// It changes whenever that may have, so a part made at the same
    /// number is still right.
    #[must_use]
    pub fn stamp(&self, core: [u32; 4]) -> u64 {
        let mut keys = self.keys.iter();
        let mut stamp = 1;
        stamp_of(&self.layers, self.around(core), &mut keys, &mut stamp);
        stamp
    }

    /// Copies what painting `core` (`[x0, y0, x1, y1]` of the picture)
    /// `scale` times as large takes, 2 to 16. `None` when it has nothing
    /// to give: no line of a vector layer lies there, or a layer there
    /// cannot be taken to another thread.
    #[must_use]
    pub fn hold(&self, core: [u32; 4], scale: u32) -> Option<CrispPart> {
        let rect = self.around(core);
        if core[0] >= core[2] || core[1] >= core[3] || rect[0] >= rect[2] || rect[1] >= rect[3] {
            return None;
        }
        // The lines first: most parts have none, and need no copies.
        let mut lines = Vec::new();
        self.lines(&self.layers, rect, scale, &mut lines);
        if lines.iter().all(Option::is_none) {
            return None;
        }
        let mut lines = lines.into_iter();
        let layers = hold(self.arena, &self.layers, rect, &mut lines).ok()?;
        Some(CrispPart {
            layers,
            core,
            rect,
            scale,
        })
    }

    /// The lines of each layer that may be crisp in `rect`, in the order
    /// of the layers.
    fn lines(
        &self,
        layers: &[Layer<'_>],
        rect: [u32; 4],
        scale: u32,
        out: &mut Vec<Option<Sharp>>,
    ) {
        for layer in layers.iter().filter(|layer| layer.style.visible) {
            match &layer.source {
                Source::Group(members) => self.lines(members, rect, scale, out),
                Source::Raster { raster, offset } if may_be_crisp(self.arena, layer) => {
                    let sharp = layer.id.zip(part_of(raster, *offset, rect.map(i64::from)));
                    let sharp = sharp.and_then(|(id, [x, y, w, h])| {
                        let rect = [x, y, x + w, y + h].map(i64::from);
                        Sharp::of(self.arena, id, rect, scale)
                    });
                    // Lines near by that lay no paint here give nothing.
                    let shows = |sharp: &Sharp| !sharp.is_empty() && !is_clear(sharp.pixels());
                    out.push(sharp.filter(shows));
                }
                _ => {}
            }
        }
    }
}

/// Mixes what `layers` show in `rect` into `stamp`.
fn stamp_of<'k>(
    layers: &[Layer<'_>],
    rect: [u32; 4],
    keys: &mut impl Iterator<Item = &'k u64>,
    stamp: &mut u64,
) {
    for layer in layers.iter().filter(|layer| layer.style.visible) {
        *stamp = mix(*stamp, keys.next().copied().unwrap_or_default());
        match &layer.source {
            Source::Group(members) => stamp_of(members, rect, keys, stamp),
            Source::Raster { raster, offset } => {
                let revisions = raster.tile_revisions();
                if layer.warp.is_some() || layer.bend.is_some() {
                    for revision in revisions {
                        *stamp = mix(*stamp, *revision);
                    }
                    continue;
                }
                let Some([x, y, w, h]) = part_of(raster, *offset, reach(layer, rect)) else {
                    continue;
                };
                let side = sue_core::pixels::TILE_SIZE;
                let across = raster.width().div_ceil(side) as usize;
                for ty in y / side..=(y + h - 1) / side {
                    for tx in x / side..=(x + w - 1) / side {
                        *stamp = mix(*stamp, revisions[ty as usize * across + tx as usize]);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The picture pixels `layer` reads to show `rect`: more all round for an
/// effect that looks at neighbors.
fn reach(layer: &Layer<'_>, rect: [u32; 4]) -> [i64; 4] {
    let effects = &layer.effects;
    let wide = [effects.border, None]
        .into_iter()
        .flatten()
        .map(|(width, _)| width)
        .chain(effects.watercolor.map(|(width, _)| width))
        .chain(effects.extract.map(|(_, width)| width))
        .fold(0.0_f32, f32::max);
    let more = if effects.needs_area() {
        wide.max(0.0).ceil() as i64 + 4
    } else {
        0
    };
    let [x0, y0, x1, y1] = rect.map(i64::from);
    [x0 - more, y0 - more, x1 + more, y1 + more]
}

/// The part `[x, y, width, height]` of `raster`, placed at `offset`, that
/// lies in `rect` of the picture.
fn part_of(raster: &RasterTile2D, offset: [i64; 2], rect: [i64; 4]) -> Option<[u32; 4]> {
    let clamp = |value: i64, offset: i64, most: u32| {
        value.saturating_sub(offset).clamp(0, i64::from(most)) as u32
    };
    let [x0, y0] = [
        clamp(rect[0], offset[0], raster.width()),
        clamp(rect[1], offset[1], raster.height()),
    ];
    let [x1, y1] = [
        clamp(rect[2], offset[0], raster.width()),
        clamp(rect[3], offset[1], raster.height()),
    ];
    (x0 < x1 && y0 < y1).then(|| [x0, y0, x1 - x0, y1 - y0])
}

/// A raster of its own of `[x, y, width, height]` of `raster`.
fn cut(raster: &RasterTile2D, rect: [u32; 4]) -> Option<RasterTile2D> {
    let Some(samples) = raster.f32_samples() else {
        return raster.cut(rect);
    };
    let [x, y, w, h] = rect.map(|v| v as usize);
    let stride = raster.width() as usize * 4;
    let mut out = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        let at = row * stride + x * 4;
        out.extend_from_slice(samples.get(at..at + w * 4)?);
    }
    RasterTile2D::from_f32(rect[2], rect[3], out).ok()
}

/// Whether `raster` has no paint at all.
fn is_clear(raster: &RasterTile2D) -> bool {
    raster.format() == PixelFormat::Rgba8
        && raster
            .bytes()
            .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0))
        && raster
            .fine()
            .is_none_or(|fine| fine.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0))
}

/// What a layer shows, on its own.
enum Shows {
    Paper([f32; 3]),
    Correction(Correction),
    Raster(RasterTile2D, [i64; 2]),
    /// The lines of a vector layer, and where their part sits.
    Lines(Box<Sharp>, [i64; 2]),
    Group(Vec<Held>),
    Solid([f32; 4]),
    Gradient(Box<crate::doc::Gradient>),
    Material(RasterTile2D, crate::doc::Placement),
}

/// A [`Layer`] with all it needs for one part of the picture.
struct Held {
    shows: Shows,
    style: LayerStyle,
    shade: bool,
    tint: Option<([f32; 3], f32)>,
    mask: Option<(RasterTile2D, [i64; 2])>,
    outer: Vec<(RasterTile2D, [i64; 2])>,
    warp: Option<[f32; 6]>,
    effects: crate::effects::Effects,
}

/// Copies what `layers` show in `rect`, without the ones that show nothing
/// there (as [`visible_picks`] tells them, and by their pixels).
fn hold(
    arena: &Arena,
    layers: &[Layer<'_>],
    rect: [u32; 4],
    lines: &mut impl Iterator<Item = Option<Sharp>>,
) -> Result<Vec<Held>, Unheld> {
    let mut out = Vec::new();
    // Whether the layer the next clipped ones clip to shows anything.
    let mut base = true;
    for layer in layers.iter().filter(|layer| {
        // One that is hidden is a base that shows nothing.
        layer.style.visible || !layer.style.clip
    }) {
        if matches!(layer.source, Source::Correction(_)) {
            if layer.style.visible {
                out.extend(Held::of(arena, layer, rect, lines)?);
            }
            continue;
        }
        let held = if layer.style.visible {
            Held::of(arena, layer, rect, lines)?
        } else {
            None
        };
        if !layer.style.clip {
            base = held.is_some();
        }
        if base {
            out.extend(held);
        }
    }
    Ok(out)
}

impl Held {
    /// `layer` in `rect`; `None` when it shows nothing there.
    fn of(
        arena: &Arena,
        layer: &Layer<'_>,
        rect: [u32; 4],
        lines: &mut impl Iterator<Item = Option<Sharp>>,
    ) -> Result<Option<Self>, Unheld> {
        if layer.bend.is_some() || layer.live.is_some() {
            return Err(Unheld);
        }
        // Where on the layer it looks.
        let mut seen = reach(layer, rect);
        if let Some(m) = layer.warp {
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for (x, y) in [(0, 1), (2, 1), (2, 3), (0, 3)] {
                let at = super::bend::map(
                    m,
                    None,
                    layer.style.offset,
                    [seen[x] as f32, seen[y] as f32],
                );
                for axis in 0..2 {
                    low[axis] = low[axis].min(at[axis]);
                    high[axis] = high[axis].max(at[axis]);
                }
            }
            seen = [
                low[0].floor() as i64 - 2,
                low[1].floor() as i64 - 2,
                high[0].ceil() as i64 + 2,
                high[1].ceil() as i64 + 2,
            ];
        }
        let small = |[_, _, w, h]: [u32; 4]| u64::from(w) * u64::from(h) <= MOST;
        let copy = |raster: &RasterTile2D, offset: [i64; 2], seen: [i64; 4]| {
            let Some(part) = part_of(raster, offset, seen) else {
                return Ok(None);
            };
            if !small(part) {
                return Err(Unheld);
            }
            let [x, y, w, h] = part;
            if raster.format() != PixelFormat::Gray8 && raster.is_blank_over([x, y, x + w, y + h]) {
                return Ok(None);
            }
            let at = [offset[0] + i64::from(x), offset[1] + i64::from(y)];
            Ok(Some((cut(raster, part).ok_or(Unheld)?, at)))
        };
        let shows = match &layer.source {
            Source::Paper(color) => Shows::Paper(*color),
            Source::Correction(correction) => Shows::Correction(correction.clone()),
            Source::Solid(color) => Shows::Solid(*color),
            Source::Gradient(gradient) => Shows::Gradient(gradient.clone()),
            // Nobody paints on such an image, so sharing it costs nothing.
            Source::Material { image, place } => Shows::Material(image.as_ref().clone(), *place),
            Source::Group(members) => {
                let members = hold(arena, members, rect, lines)?;
                if members.is_empty() {
                    return Ok(None);
                }
                Shows::Group(members)
            }
            Source::Raster { raster, offset } => {
                let crisp = may_be_crisp(arena, layer)
                    .then(|| lines.next().flatten())
                    .flatten();
                if let Some(sharp) = crisp {
                    let [x, y, ..] = part_of(raster, *offset, rect.map(i64::from)).ok_or(Unheld)?;
                    let at = [offset[0] + i64::from(x), offset[1] + i64::from(y)];
                    Shows::Lines(Box::new(sharp), at)
                } else {
                    let empty = layer.effects.is_plain() && nothing_in(layer, rect);
                    let held = if empty {
                        None
                    } else {
                        copy(raster, *offset, seen)?
                    };
                    match held.filter(|(raster, _)| !is_clear(raster)) {
                        Some((raster, at)) => Shows::Raster(raster, at),
                        None => return Ok(None),
                    }
                }
            }
        };
        // A mask that does not reach here hides all of it.
        let mask = |mask: &RasterTile2D, offset: [i64; 2], seen: [i64; 4]| {
            let none = || RasterTile2D::new(1, 1, PixelFormat::Gray8).map_err(|_| Unheld);
            Ok::<_, Unheld>(match copy(mask, offset, seen)? {
                Some(held) => held,
                None => (none()?, [0, 0]),
            })
        };
        let whole = rect.map(i64::from);
        let mut outer = Vec::new();
        for (raster, offset) in &layer.outer {
            outer.push(mask(raster, *offset, whole)?);
        }
        Ok(Some(Self {
            shows,
            style: layer.style,
            shade: layer.shade,
            tint: layer.tint,
            mask: match layer.mask {
                Some(raster) => Some(mask(raster, layer.mask_offset, seen)?),
                None => None,
            },
            outer,
            warp: layer.warp,
            effects: layer.effects,
        }))
    }

    /// The layer to composite, with the pixels it has in the picture.
    fn layer(&self) -> Layer<'_> {
        let raster = |raster, offset: &[i64; 2]| Source::Raster {
            raster: Cow::Borrowed(raster),
            offset: *offset,
        };
        let source = match &self.shows {
            Shows::Paper(color) => Source::Paper(*color),
            Shows::Correction(correction) => Source::Correction(correction.clone()),
            Shows::Raster(pixels, offset) => raster(pixels, offset),
            Shows::Lines(sharp, offset) => raster(sharp.pixels(), offset),
            Shows::Group(members) => Source::Group(members.iter().map(Self::layer).collect()),
            Shows::Solid(color) => Source::Solid(*color),
            Shows::Gradient(gradient) => Source::Gradient(gradient.clone()),
            Shows::Material(image, place) => Source::Material {
                image: Cow::Borrowed(image),
                place: *place,
            },
        };
        let mut layer = Layer::new(source, self.style);
        layer.shade = self.shade;
        layer.tint = self.tint;
        if let Some((mask, offset)) = &self.mask {
            layer.mask = Some(mask);
            layer.mask_offset = *offset;
        }
        layer.outer = self.outer.iter().map(|(mask, at)| (mask, *at)).collect();
        layer.warp = self.warp;
        layer.effects = self.effects;
        layer
    }
}

/// Whether `layer` is known to have no pixel in `rect` without a look at
/// them.
fn nothing_in(layer: &Layer<'_>, [x0, y0, x1, y1]: [u32; 4]) -> bool {
    let steps = |from: u32, to: u32| (from / 64..=(to - 1) / 64).map(|tile| tile * 64);
    steps(y0, y1).all(|y| steps(x0, x1).all(|x| layer.empty_at(x, y)))
}

/// A part of the picture ready to be painted in more detail. It holds all
/// it needs, so it can be taken to another thread and painted there.
pub struct CrispPart {
    layers: Vec<Held>,
    core: [u32; 4],
    rect: [u32; 4],
    scale: u32,
}

impl std::fmt::Debug for CrispPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrispPart")
            .field("core", &self.core)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

/// The lines of a layer painted larger, and where in the picture their
/// part sits.
struct Fine {
    pixels: RasterTile2D,
    /// The layer's own pixels there.
    own: RasterTile2D,
    at: [i64; 2],
}

impl Fine {
    /// The finer pixels of picture pixel `(x, y)`, row by row, `scale` a
    /// side; `None` outside.
    fn rows(&self, x: u32, y: u32, scale: usize) -> Option<impl Iterator<Item = &[[u8; 4]]>> {
        let [x, y] = self.place(x, y)?;
        let pixels = self.pixels.bytes()?.as_chunks::<4>().0;
        let stride = self.pixels.width() as usize;
        Some((0..scale).map(move |row| {
            let at = (y * scale + row) * stride + x * scale;
            &pixels[at..at + scale]
        }))
    }

    /// Where picture pixel `(x, y)` is in the part.
    fn place(&self, x: u32, y: u32) -> Option<[usize; 2]> {
        let at = [i64::from(x) - self.at[0], i64::from(y) - self.at[1]];
        let inside = (0..i64::from(self.own.width())).contains(&at[0])
            && (0..i64::from(self.own.height())).contains(&at[1]);
        inside.then(|| at.map(|v| v as usize))
    }

    /// Whether the lines show anything finer than the picture pixel has.
    fn is_finer(&self, x: u32, y: u32, scale: usize) -> bool {
        let own = self.place(x, y).and_then(|[x, y]| {
            let pixels = self.own.bytes()?.as_chunks::<4>().0;
            pixels.get(y * self.own.width() as usize + x)
        });
        let (Some(own), Some(mut rows)) = (own, self.rows(x, y, scale)) else {
            return false;
        };
        // Clear is clear, whatever its color.
        let same = |pixel: &[u8; 4]| pixel == own || (pixel[3] == 0 && own[3] == 0);
        !rows.all(|row| row.iter().all(same))
    }
}

/// Runs `visit` on each layer that shows lines, in order.
fn each_lines<'l, 's>(
    layers: &'l mut [Layer<'s>],
    held: &[Held],
    visit: &mut impl FnMut(&'l mut Layer<'s>, &Sharp, [i64; 2]),
) {
    for (layer, held) in layers.iter_mut().zip(held) {
        match &held.shows {
            Shows::Lines(sharp, at) => visit(layer, sharp, *at),
            Shows::Group(members) => {
                if let Source::Group(layers) = &mut layer.source {
                    each_lines(layers, members, visit);
                }
            }
            _ => {}
        }
    }
}

impl CrispPart {
    /// Paints it. `None` once `stop` says to give up, which is asked now
    /// and then.
    ///
    /// For a worker thread, and it keeps to that one: it takes as long as
    /// painting the lines that touch the part twice, and compositing the
    /// pixels they lie on once for every finer pixel.
    #[must_use]
    pub fn render(&self, stop: &dyn Fn() -> bool) -> Option<Crisp> {
        let mut out = None;
        one_worker(|| out = self.painted(stop));
        out
    }

    fn painted(&self, stop: &dyn Fn() -> bool) -> Option<Crisp> {
        let [x0, y0, x1, y1] = self.rect;
        let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let scale = self.scale as usize;
        let mut out = Crisp {
            core: self.core,
            rect: self.rect,
            scale: self.scale,
            cells: Vec::new(),
            detail: Vec::new(),
            detail_size: [0, 0],
        };
        let mut layers: Vec<Layer<'_>> = self.layers.iter().map(Held::layer).collect();
        // The lines, larger; none of a layer that shows more than them.
        let mut fine: Vec<Option<Fine>> = Vec::new();
        each_lines(&mut layers, &self.layers, &mut |_, sharp, at| {
            fine.push(sharp.render_until(stop).map(|pixels| Fine {
                pixels,
                own: sharp.pixels().clone(),
                at,
            }));
        });
        if stop() {
            return None;
        }
        // The pixels of the picture they show something finer in.
        let mut finer: Vec<[u32; 2]> = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let any = fine.iter().flatten();
                if any.into_iter().any(|fine| fine.is_finer(x, y, scale)) {
                    finer.push([x, y]);
                }
            }
        }
        if finer.is_empty() {
            return Some(out);
        }
        prepare(&mut layers, self.rect);
        let picks = visible_picks(&layers);
        let plain = picks_plain(&layers, &picks);
        // What the picture shows as it is.
        let mut plainly = Vec::with_capacity(width * height);
        for y in y0..y1 {
            let rows = plain.then(|| pick_rows(&layers, &picks, y));
            plainly.extend((x0..x1).map(|x| {
                let color = match &rows {
                    Some(rows) => fold_plain_picked(&layers, &picks, rows, x),
                    None => fold_picked(&layers, &picks, x, y),
                };
                shown(color, x, y)
            }));
        }
        // Each finer pixel is composited as the picture's own are, with
        // the lines' layers holding only that one of every pixel.
        let own = |fine: &Fine| {
            RasterTile2D::new(fine.own.width(), fine.own.height(), PixelFormat::Rgba8).ok()
        };
        let mut index = 0;
        each_lines(&mut layers, &self.layers, &mut |layer, _, at| {
            if let Some(raster) = fine[index].as_ref().and_then(own) {
                layer.source = Source::Raster {
                    raster: Cow::Owned(raster),
                    offset: at,
                };
            }
            index += 1;
        });
        let plain = picks_plain(&layers, &picks);
        let each = scale * scale;
        let mut pixels = vec![[0_u8; 4]; finer.len() * each];
        for phase in 0..each {
            if stop() {
                return None;
            }
            let (row, column) = (phase / scale, phase % scale);
            let mut index = 0;
            each_lines(&mut layers, &self.layers, &mut |layer, _, _| {
                let fine = fine[index].as_ref();
                index += 1;
                let (Some(fine), Source::Raster { raster, .. }) = (fine, &mut layer.source) else {
                    return;
                };
                let Cow::Owned(raster) = raster else {
                    return;
                };
                let stride = raster.width() as usize;
                let Some(bytes) = raster.bytes_mut() else {
                    return;
                };
                let to = bytes.as_chunks_mut::<4>().0;
                for &[x, y] in &finer {
                    if let (Some([left, top]), Some(mut rows)) =
                        (fine.place(x, y), fine.rows(x, y, scale))
                        && let Some(from) = rows.nth(row)
                    {
                        to[top * stride + left] = from[column];
                    }
                }
            });
            let mut at = 0;
            for line in finer.chunk_by(|a, b| a[1] == b[1]) {
                let y = line[0][1];
                let rows = plain.then(|| pick_rows(&layers, &picks, y));
                for &[x, _] in line {
                    let color = match &rows {
                        Some(rows) => fold_plain_picked(&layers, &picks, rows, x),
                        None => fold_picked(&layers, &picks, x, y),
                    };
                    pixels[at * each + phase] = shown(color, x, y);
                    at += 1;
                }
            }
        }
        out.pack(&finer, &pixels, &plainly);
        Some(out)
    }
}

/// A part of the picture in more detail, as the screen shows it: opaque,
/// over the checkerboard. Only the picture pixels that have finer ones
/// keep any.
#[derive(Clone, PartialEq, Eq)]
pub struct Crisp {
    core: [u32; 4],
    rect: [u32; 4],
    scale: u32,
    cells: Vec<[u32; 2]>,
    detail: Vec<u8>,
    detail_size: [u32; 2],
}

impl std::fmt::Debug for Crisp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crisp")
            .field("core", &self.core)
            .field("scale", &self.scale)
            .field("detail_size", &self.detail_size)
            .finish_non_exhaustive()
    }
}

impl Crisp {
    /// Keeps the `pixels` of the cells `finer`, `scale` times `scale` for
    /// each, that are not what the picture shows `plainly`.
    fn pack(&mut self, finer: &[[u32; 2]], pixels: &[[u8; 4]], plainly: &[[u8; 4]]) {
        let [x0, y0, x1, y1] = self.rect;
        let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let scale = self.scale as usize;
        let place = |[x, y]: [u32; 2]| (y - y0) as usize * width + (x - x0) as usize;
        let kept: Vec<(usize, &[[u8; 4]])> = finer
            .iter()
            .map(|cell| place(*cell))
            .zip(pixels.chunks_exact(scale * scale))
            .filter(|(cell, pixels)| pixels.iter().any(|pixel| *pixel != plainly[*cell]))
            .collect();
        if kept.is_empty() {
            return;
        }
        self.cells = plainly
            .iter()
            .map(|[r, g, b, _]| [u32::from_le_bytes([*r, *g, *b, 0]), 0])
            .collect();
        let across = kept.len().isqrt() + usize::from(!is_square(kept.len()));
        let down = kept.len().div_ceil(across);
        self.detail_size = [(across * scale) as u32, (down * scale) as u32];
        self.detail = vec![0; across * down * scale * scale * 4];
        let stride = across * scale * 4;
        for (index, (cell, pixels)) in kept.into_iter().enumerate() {
            self.cells[cell][1] = index as u32 + 1;
            // The pixels around it are drawn from here too: with the
            // picture's own beside it, a view that blends them would let
            // the ordinary picture of the line shine past its edge.
            let (x, y) = (cell % width, cell / width);
            for y in y.saturating_sub(1)..(y + 2).min(height) {
                for x in x.saturating_sub(1)..(x + 2).min(width) {
                    self.cells[y * width + x][0] |= 0xFF00_0000;
                }
            }
            let (left, top) = ((index % across) * scale * 4, (index / across) * scale);
            for (row, pixels) in pixels.chunks_exact(scale).enumerate() {
                let at = (top + row) * stride + left;
                self.detail[at..at + scale * 4].copy_from_slice(pixels.as_flattened());
            }
        }
    }

    /// The picture pixels it stands in for, `[x0, y0, x1, y1]`.
    #[must_use]
    pub const fn core(&self) -> [u32; 4] {
        self.core
    }

    /// The picture pixels it knows, `[x0, y0, x1, y1]`: one more all
    /// round, inside the picture.
    #[must_use]
    pub const fn rect(&self) -> [u32; 4] {
        self.rect
    }

    /// How many finer pixels a side a picture pixel has.
    #[must_use]
    pub const fn scale(&self) -> u32 {
        self.scale
    }

    /// Whether nothing in it is finer than the picture.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// For each picture pixel of [`Self::rect`], row by row: what the
    /// picture shows there (the bytes of its color, red lowest, and 255
    /// highest where this part is to be drawn over it, else 0), and which
    /// block of [`Self::detail`] has its finer pixels, counted from 1 (0:
    /// it has none, and is of one color).
    #[must_use]
    pub fn cells(&self) -> &[[u32; 2]] {
        &self.cells
    }

    /// Opaque RGBA8, [`Self::scale`] pixels a side for each block, the
    /// blocks in rows from the top left; and its size.
    #[must_use]
    pub fn detail(&self) -> (&[u8], [u32; 2]) {
        (&self.detail, self.detail_size)
    }

    /// The memory it takes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.cells.len() * 8 + self.detail.len() + size_of::<Self>()
    }

    /// The finer pixel `(column, row)` of picture pixel `(x, y)`.
    #[must_use]
    pub fn pixel(&self, [x, y]: [u32; 2], [column, row]: [u32; 2]) -> Option<[u8; 4]> {
        let [x0, y0, x1, y1] = self.rect;
        if x < x0 || y < y0 || x >= x1 || y >= y1 || column >= self.scale || row >= self.scale {
            return None;
        }
        let [color, block] = *self.cells.get(((y - y0) * (x1 - x0) + x - x0) as usize)?;
        let Some(block) = block.checked_sub(1) else {
            let [r, g, b, _] = color.to_le_bytes();
            return Some([r, g, b, 255]);
        };
        let across = self.detail_size[0] / self.scale;
        let at = [
            block % across * self.scale + column,
            block / across * self.scale + row,
        ];
        let at = (at[1] * self.detail_size[0] + at[0]) as usize * 4;
        self.detail.get(at..at + 4)?.try_into().ok()
    }
}

fn is_square(count: usize) -> bool {
    count.isqrt().pow(2) == count
}

#[cfg(test)]
mod tests;
