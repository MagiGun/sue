//! Color depth: the samples a tool works on in a picture of 8 or of 16
//! bits a channel, so one tool serves both.
//!
//! The tools are written once, for any [`Depth`].
//!
//! Whether a picture is one of 16 bits is one property of the picture
//! ([`sue_model::picture::DEPTH`], [`is_deep`]). Its layers keep a fine
//! part beside their bytes ([`sue_core::RasterTile2D::fine`]).

pub use sue_core::Depth;
use sue_core::pixels::{LARGE, in_bands};
use sue_core::txn::{Batch, RasterPatch, ReplaceComponent, SetProperty};
use sue_core::{
    Arena, CHILD, ComponentData, ComponentKind, Entity, EntityId, PixelFormat, RasterTile2D,
};
use sue_model::picture;

use crate::composite::{FrameView, RenderOptions};
use crate::doc::{self, Edit};

/// A layer's straight RGBA samples, row by row, of either depth.
#[derive(Debug)]
pub enum Pixels<'a> {
    /// 8 bits a channel.
    Bytes(&'a mut [u8]),
    /// 16 bits a channel.
    Deep(&'a mut [u16]),
}

/// Runs one expression on the samples of a [`Pixels`] or [`Samples`],
/// whichever depth they are of: `at_depth!(pixels, p => tool(p, 4))`.
#[macro_export]
macro_rules! at_depth {
    ($pixels:expr, $name:ident => $body:expr) => {
        match $pixels {
            $crate::depth::Pixels::Bytes($name) => $body,
            $crate::depth::Pixels::Deep($name) => $body,
        }
    };
}

/// A layer's samples of either depth, a copy to work on.
#[derive(Clone, Debug, PartialEq)]
pub enum Samples {
    /// 8 bits a channel.
    Bytes(Vec<u8>),
    /// 16 bits a channel.
    Deep(Vec<u16>),
}

impl Samples {
    /// The samples of `raster`, of 16 bits when it keeps them; `None` for
    /// float pixels.
    #[must_use]
    pub fn of(raster: &RasterTile2D) -> Option<Self> {
        if raster.is_deep() {
            raster.samples16().map(Self::Deep)
        } else {
            raster.bytes().map(|bytes| Self::Bytes(bytes.to_vec()))
        }
    }

    /// The samples, to write.
    pub fn pixels(&mut self) -> Pixels<'_> {
        match self {
            Self::Bytes(samples) => Pixels::Bytes(samples),
            Self::Deep(samples) => Pixels::Deep(samples),
        }
    }

    /// A raster of `size` and `format` of these samples.
    ///
    /// # Errors
    /// If there are not as many as that takes.
    pub fn into_raster(
        self,
        size: [u32; 2],
        format: PixelFormat,
    ) -> Result<RasterTile2D, sue_core::CoreError> {
        match self {
            Self::Bytes(samples) => RasterTile2D::from_bytes(size[0], size[1], format, samples),
            Self::Deep(samples) => RasterTile2D::from_samples16(size[0], size[1], format, &samples),
        }
    }
}

/// A depth whose samples a layer keeps, read and written a part at a time.
pub trait Region: Depth {
    /// The straight samples of `[x0, y0, x1, y1]`, row by row. `None` when
    /// they do not lie in `raster`, or it keeps them in no such way.
    fn read_in(raster: &RasterTile2D, rect: [u32; 4]) -> Option<Vec<Self>>;
    /// Writes samples over `[x0, y0, x1, y1]`: `false`, and nothing
    /// written, when they do not fit.
    fn write_in(raster: &mut RasterTile2D, rect: [u32; 4], samples: &[Self]) -> bool;
    /// `samples`, if they are of this depth.
    fn held(samples: &Samples) -> Option<&[Self]>;
    /// `values` as samples of either depth.
    fn samples(values: Vec<Self>) -> Samples;
}

/// `[x0, y0, x1, y1]` as `[x, y, width, height]`.
fn sides([x0, y0, x1, y1]: [u32; 4]) -> Option<[u32; 4]> {
    Some([x0, y0, x1.checked_sub(x0)?, y1.checked_sub(y0)?])
}

impl Region for u8 {
    fn read_in(raster: &RasterTile2D, rect: [u32; 4]) -> Option<Vec<Self>> {
        let [x, y, w, h] = sides(rect)?;
        let across = w as usize * raster.format().bytes_per_pixel();
        if across * (h as usize) < LARGE || raster.is_blank_over(rect) {
            return RasterPatch::read(raster, x, y, w, h);
        }
        // So much that filling the memory takes longer than reading it.
        let fits = rect[2] <= raster.width() && rect[3] <= raster.height();
        let bytes = raster.bytes().filter(|_| fits)?;
        let stride = raster.width() as usize * raster.format().bytes_per_pixel();
        let first = y as usize * stride + x as usize * raster.format().bytes_per_pixel();
        let mut out = vec![0; across * h as usize];
        in_bands(&mut out, across * 64, |band, out| {
            for (row, line) in out.chunks_mut(across).enumerate() {
                let at = first + (band * 64 + row) * stride;
                line.copy_from_slice(&bytes[at..at + across]);
            }
        });
        Some(out)
    }

    fn write_in(raster: &mut RasterTile2D, rect: [u32; 4], samples: &[Self]) -> bool {
        let Some([x, y, w, h]) = sides(rect) else {
            return false;
        };
        let pixel = raster.format().bytes_per_pixel();
        let (stride, across) = (raster.width() as usize * pixel, w as usize * pixel);
        let fits = rect[2] <= raster.width() && rect[3] <= raster.height();
        if !fits || across == 0 || samples.len() != across * h as usize {
            return false;
        }
        let Some(bytes) = raster.bytes_mut_in([x, y, w, h]) else {
            return false;
        };
        let first = y as usize * stride + x as usize * pixel;
        for (row, line) in samples.chunks(across).enumerate() {
            let at = first + row * stride;
            bytes[at..at + across].copy_from_slice(line);
        }
        true
    }

    fn held(samples: &Samples) -> Option<&[Self]> {
        match samples {
            Samples::Bytes(samples) => Some(samples),
            Samples::Deep(_) => None,
        }
    }

    fn samples(values: Vec<Self>) -> Samples {
        Samples::Bytes(values)
    }
}

impl Region for u16 {
    fn read_in(raster: &RasterTile2D, rect: [u32; 4]) -> Option<Vec<Self>> {
        let mut out = Vec::new();
        raster.read16(sides(rect)?, &mut out).then_some(out)
    }

    fn write_in(raster: &mut RasterTile2D, rect: [u32; 4], samples: &[Self]) -> bool {
        sides(rect).is_some_and(|rect| raster.write16(rect, samples))
    }

    fn held(samples: &Samples) -> Option<&[Self]> {
        match samples {
            Samples::Deep(samples) => Some(samples),
            Samples::Bytes(_) => None,
        }
    }

    fn samples(values: Vec<Self>) -> Samples {
        Samples::Deep(values)
    }
}

/// `true` when `id` is a picture of 16 bits a channel, or a layer (or a
/// layer's mask) in one.
#[must_use]
pub fn is_deep(arena: &Arena, id: EntityId) -> bool {
    let mut at = id;
    // Pictures do not nest deeper than this; a damaged file could loop.
    for _ in 0..64 {
        let Ok(entity) = arena.get_by_id(at) else {
            return false;
        };
        if picture::is_picture(entity) {
            return picture::is_deep(entity);
        }
        let relations = arena.relations();
        let Some(up) = relations
            .parent(at, CHILD)
            .or_else(|| relations.sources(at, doc::MASK).into_iter().next())
        else {
            return false;
        };
        at = up;
    }
    false
}

/// `raster` as a layer of `picture`: of its depth, rounded to 8 bits a
/// channel when the picture keeps no more.
#[must_use]
pub fn fitting(arena: &Arena, picture: EntityId, mut raster: RasterTile2D) -> RasterTile2D {
    raster.set_deep(is_deep(arena, picture));
    raster
}

/// Makes the pixels of `layer`, about to join `picture`, [`fitting`].
pub fn fit(arena: &Arena, picture: EntityId, layer: &mut Entity) {
    if let Some(ComponentData::RasterTile2D(raster)) =
        layer.component_mut(ComponentKind::RasterTile2D)
    {
        raster.set_deep(is_deep(arena, picture));
    }
}

/// The rasters of `picture`: its layers' and their masks'.
fn rasters(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    let mut out = Vec::new();
    let mut open = vec![picture];
    while let Some(id) = open.pop() {
        if let Some(mask) = doc::mask_of(arena, id) {
            out.push(mask);
        }
        for child in arena.relations().children(id) {
            if doc::raster(arena, child).is_some() {
                out.push(child);
            }
            open.push(child);
        }
    }
    out
}

/// Makes `picture` one of 16 bits a channel, which changes no pixel, or
/// one of 8, which rounds every layer to what it looks like: one undo
/// step. `None` when it is that already.
#[must_use]
pub fn convert(arena: &Arena, picture: EntityId, deep: bool) -> Option<Edit> {
    if is_deep(arena, picture) == deep {
        return None;
    }
    let mut edit = Batch::new(tr!("change-color-depth")).then(SetProperty::new(
        picture,
        picture::DEPTH,
        if deep { 16_i64 } else { 8 },
    ));
    if !deep {
        for id in rasters(arena, picture) {
            if let Some(raster) = doc::raster(arena, id).filter(|raster| raster.is_deep()) {
                let mut rounded = raster.clone();
                rounded.set_deep(false);
                edit = edit.then(ReplaceComponent::new(
                    id,
                    rounded,
                    tr!("change-color-depth"),
                ));
            }
        }
    }
    Some(edit)
}

/// The smallest patch that turns `before` into `after`, two states of one
/// layer, on 16 bits where they keep them. `None` when they are the same.
#[must_use]
pub fn patch(before: &RasterTile2D, after: &RasterTile2D) -> Option<RasterPatch> {
    let [x0, y0, x1, y1] = changed(before, after)?;
    RasterPatch::between(before, after, [x0, y0, x1 - x0, y1 - y0])
}

/// The smallest rectangle `[x0, y0, x1, y1]` outside of which `before` and
/// `after`, two states of one layer, are the same. `None` when they are
/// the same everywhere, or not of one size and format.
#[must_use]
pub fn changed(before: &RasterTile2D, after: &RasterTile2D) -> Option<[u32; 4]> {
    let (width, height) = (before.width(), before.height());
    if [width, height] != [after.width(), after.height()] || before.format() != after.format() {
        return None;
    }
    if before.fine().is_none() && after.fine().is_none() {
        let pixel = before.format().bytes_per_pixel() as u32;
        return doc::changed_bounds(before.bytes()?, after.bytes()?, width, height, pixel);
    }
    let row = width as usize * before.format().channels();
    let same = |a: Option<&[i8]>, b: Option<&[i8]>, at: std::ops::Range<usize>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a[at.clone()] == b[at],
        (Some(a), None) | (None, Some(a)) => a[at].iter().all(|part| *part == 0),
    };
    let (a, b) = (before.bytes()?, after.bytes()?);
    let differs = |y: u32| {
        let at = y as usize * row..(y as usize + 1) * row;
        a[at.clone()] != b[at.clone()] || !same(before.fine(), after.fine(), at)
    };
    let top = (0..height).find(|y| differs(*y))?;
    let bottom = (top..height).rev().find(|y| differs(*y))? + 1;
    let channels = before.format().channels();
    let column = |x: u32| {
        (top..bottom).any(|y| {
            let at = (y as usize * width as usize + x as usize) * channels;
            let at = at..at + channels;
            a[at.clone()] != b[at.clone()] || !same(before.fine(), after.fine(), at)
        })
    };
    let left = (0..width).find(|x| column(*x))?;
    let right = (left..width).rev().find(|x| column(*x))? + 1;
    Some([left, top, right, bottom])
}

/// The composited pixels of a picture, or of one of its layers, as rows
/// of straight RGBA floats, 0 to 1, at everything the picture holds: 16
/// bits a channel in a picture of 16 bits.
///
/// `layer` is `None` for the picture as it is flattened. A layer (or
/// folder) is given by itself on the picture's canvas, with its mask,
/// effects and opacity, no blending mode and no clipping, hidden or not.
/// `view` is the animation frame to show, if any
/// ([`crate::anim::frame_view`]). `linear` gives linear light; otherwise
/// the values are the display's (sRGB, as everywhere in Sue). Alpha is
/// linear either way and not multiplied in.
///
/// `each` is given the row number and `width * 4` values for every row
/// from the top. Rows are made a few at a time, so a large picture never
/// lies in memory as floats. Answers the size, or `None` (and gives no
/// row) for something that is not a picture.
pub fn float_rows(
    arena: &Arena,
    picture: EntityId,
    layer: Option<EntityId>,
    options: RenderOptions,
    view: Option<&FrameView>,
    linear: bool,
    mut each: impl FnMut(u32, &[f32]),
) -> Option<[u32; 2]> {
    crate::composite::float_rows(arena, picture, layer, options, view, linear, &mut each)
}
