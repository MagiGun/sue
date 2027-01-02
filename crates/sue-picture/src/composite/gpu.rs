//! The layer stack on the GPU, for the screen: the same compositing as
//! [`render_view`](super::render_view), worked out by `gpu.wgsl` on a
//! [`CanvasGpu`]. The CPU compositor stays the reference for export,
//! saving, the eyedropper and thumbnails; this one only makes the image
//! people look at, and agrees with it to within 1 in 255 a channel
//! (see `gpu_tests.rs`).
//!
//! [`GpuCompositor`] keeps each layer's pixels and mask on the GPU as
//! pages of the picture's own 256 pixel tiles, and sends again only the
//! tiles whose revision changed. For each 256 pixel tile of the canvas it
//! writes the words `gpu.wgsl` reads: one record a layer that can show
//! there, bottom first, as [`rows::picks`](super::rows) keeps them.
//!
//! A layer seen through an animation camera keeps its own pages; the
//! program reads them through the camera (the pages a tile can see go
//! into its words), so a camera that moves costs words, not pages.
//!
//! A layer the program does not draw itself (material layers, a layer
//! seen through a camera while a stroke is painted on it, tone and the
//! effects that look at neighbors, float pixels, a stroke only the CPU
//! shows) is baked:
//! what it lays before its opacity, clipping and blending is made on the
//! CPU into pages of the canvas's own squares, again only for the squares
//! whose rasters or stroke changed, and the program blends those like any
//! layer. That is exact, as none of it reads under the layer. What does
//! read under it and the program cannot do makes
//! [`GpuCompositor::render`] answer [`GpuRenderError::Unsupported`], and
//! the caller draws with the CPU.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use sue_core::pixels::TILE_SIZE;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::{BlendMode, picture};
use sue_platform::{CanvasGpu, CanvasGpuError, PAGE, Page, PageKind, Tile};

use super::gather::{Correction, Layer, Source, gather_stack, prepare, review_layer};
use super::rows;
use super::{FrameView, LiveStroke, RenderOptions};

mod filter;
mod preview;

pub use filter::LayerFilter;
pub use preview::{LayerMesh, Solid};

/// The program, after the executor's prelude.
pub const PROGRAM: &str = include_str!("gpu.wgsl");

/// The key the program is kept under on a [`CanvasGpu`].
pub const PROGRAM_KEY: u64 = 0x5375_655f_636f_6d70;

/// How deep folders composited on their own may nest (`DEPTH` in
/// `gpu.wgsl`).
const DEPTH: usize = 8;

/// Layers may sit this far off the picture at most.
const FARTHEST: i64 = 1 << 30;

const RASTER: u32 = 1;
const FLAT: u32 = 2;
const CORRECTION: u32 = 3;
const GROUP_BEGIN: u32 = 4;
const GROUP_END: u32 = 5;
const GRADIENT: u32 = 6;
const MIXING: u32 = 7;

const CLIP: u32 = 1;
const SHADE: u32 = 2;
const MASK: u32 = 4;
const TINT: u32 = 8;
const EFFECT: u32 = 16;
const LIVE: u32 = 32;
const ERASE: u32 = 64;
const PIXELS: u32 = 128;
const WARP: u32 = 256;

const NO_PAGE: u32 = 0xffff;

/// A raster seen through a camera with more pages than this is baked: the
/// pages a tile may read through the camera go into its words, and a
/// zoomed out camera may read all of them.
const MOST_WARPED_PAGES: u64 = 4096;

/// Why the GPU did not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuRenderError {
    /// The picture uses something only the CPU draws (which).
    Unsupported(&'static str),
    /// The GPU program is still being made (see
    /// [`GpuCompositor::without_waiting`]): ask again in a moment.
    Waiting,
    /// The GPU failed.
    Gpu(CanvasGpuError),
}

impl From<CanvasGpuError> for GpuRenderError {
    fn from(error: CanvasGpuError) -> Self {
        Self::Gpu(error)
    }
}

impl std::fmt::Display for GpuRenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "the GPU does not draw {what} yet"),
            Self::Waiting => write!(f, "the GPU program is still being made"),
            Self::Gpu(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for GpuRenderError {}

/// The number `gpu.wgsl` knows `mode` by.
#[must_use]
pub const fn mode_code(mode: BlendMode) -> u32 {
    match mode {
        BlendMode::Normal | BlendMode::Through => 0,
        BlendMode::Darken => 1,
        BlendMode::Multiply => 2,
        BlendMode::ColorBurn => 3,
        BlendMode::LinearBurn => 4,
        BlendMode::Subtract => 5,
        BlendMode::DarkerColor => 6,
        BlendMode::Lighten => 7,
        BlendMode::Screen => 8,
        BlendMode::ColorDodge => 9,
        BlendMode::GlowDodge => 10,
        BlendMode::Add => 11,
        BlendMode::AddGlow => 12,
        BlendMode::LighterColor => 13,
        BlendMode::Overlay => 14,
        BlendMode::SoftLight => 15,
        BlendMode::HardLight => 16,
        BlendMode::VividLight => 17,
        BlendMode::LinearLight => 18,
        BlendMode::PinLight => 19,
        BlendMode::HardMix => 20,
        BlendMode::Difference => 21,
        BlendMode::Exclusion => 22,
        BlendMode::Divide => 23,
        BlendMode::Hue => 24,
        BlendMode::Saturation => 25,
        BlendMode::Color => 26,
        BlendMode::Luminosity => 27,
    }
}

/// Where a raster's pages are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    /// A layer's own pixels.
    Pixels(EntityId),
    /// A layer's or a folder's own mask.
    Mask(EntityId),
    /// A raster known by what it holds (a Through folder's mask, a layer
    /// with no entity).
    Content(u64),
    /// A correction's tables, by what they hold.
    Table(u64),
    /// A baked layer (see [`bake_reason`]), in the canvas's own squares.
    Baked(u64),
    /// A gradient's colors along it (see [`ramp_bytes`]), by what they
    /// are.
    Ramp(u64),
}

/// A raster on the GPU: a page for each of its 256 pixel tiles that has
/// anything in it.
struct Paged {
    kind: PageKind,
    size: [u32; 2],
    format: PixelFormat,
    revisions: Vec<u64>,
    pages: Vec<Option<Page>>,
    /// When each page was last written or given back (see
    /// [`GpuCompositor::stamp`]).
    stamps: Vec<u64>,
    across: u32,
    seen: u64,
}

impl Paged {
    /// The page of tile `(x, y)`, if it is one of the raster's and holds
    /// anything.
    fn page(&self, x: i64, y: i64) -> (u32, u64) {
        let down = self.size[1].div_ceil(PAGE);
        if x < 0 || y < 0 || x >= i64::from(self.across) || y >= i64::from(down) {
            return (NO_PAGE, 0);
        }
        let index = (y as u32 * self.across + x as u32) as usize;
        (
            self.pages[index].map_or(NO_PAGE, |page| page.0),
            self.stamps[index],
        )
    }

    /// The word that reads this raster, placed at `offset`, over the
    /// canvas tile whose top left is `tile`: the canvas pixel of the top
    /// left of the first of the 2 by 2 pages around the tile, and those
    /// pages. `None` when none of them holds anything.
    fn word(&self, offset: [i64; 2], tile: [i64; 2]) -> Option<([u32; 4], u64)> {
        paged_word(offset, tile, |x, y| self.page(x, y))
    }
}

/// The word reading pages placed at `offset` over the canvas tile at
/// `tile` (see [`Paged::word`]), with `page(x, y)` the page of page
/// square `(x, y)` and its stamp; with the stamps of the four pages
/// summed up. `None` when none of the four is there.
fn paged_word(
    offset: [i64; 2],
    tile: [i64; 2],
    page: impl Fn(i64, i64) -> (u32, u64),
) -> Option<([u32; 4], u64)> {
    let size = i64::from(PAGE);
    let k = [
        (tile[0] - offset[0]).div_euclid(size),
        (tile[1] - offset[1]).div_euclid(size),
    ];
    // A tile on the pages' own squares reads one page only, so the
    // others' changes do not draw it again.
    let none = (NO_PAGE, 0);
    let (right, down) = (
        (tile[0] - offset[0]).rem_euclid(size) != 0,
        (tile[1] - offset[1]).rem_euclid(size) != 0,
    );
    let pages = [
        page(k[0], k[1]),
        if right { page(k[0] + 1, k[1]) } else { none },
        if down { page(k[0], k[1] + 1) } else { none },
        if right && down {
            page(k[0] + 1, k[1] + 1)
        } else {
            none
        },
    ];
    if pages.iter().all(|(page, _)| *page == NO_PAGE) {
        return None;
    }
    let origin = [offset[0] + k[0] * size, offset[1] + k[1] * size];
    let stamps = pages.iter().fold(0_u64, |sum, (_, stamp)| {
        sum.wrapping_mul(31).wrapping_add(*stamp)
    });
    Some((
        [
            origin[0] as i32 as u32,
            origin[1] as i32 as u32,
            pages[0].0 | (pages[1].0 << 16),
            pages[2].0 | (pages[3].0 << 16),
        ],
        stamps,
    ))
}

/// A stroke being painted, on the GPU: its coverage (or, for a stroke
/// with paint behaviours, its laid pixels) in pages of the layer's own
/// 256 pixel squares, each with its stamp.
#[derive(Default)]
struct LivePages {
    coverage: HashMap<[i64; 2], (Page, u64)>,
    pixels: HashMap<[i64; 2], (Page, u64)>,
    /// Laid pixels, not coverage and one ink.
    shows_pixels: bool,
}

impl LivePages {
    fn page(map: &HashMap<[i64; 2], (Page, u64)>, x: i64, y: i64) -> (u32, u64) {
        map.get(&[x, y])
            .map_or((NO_PAGE, 0), |(page, stamp)| (page.0, *stamp))
    }

    fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        for (_, (page, _)) in self.coverage.drain() {
            gpu.free_page(PageKind::Coverage, page);
        }
        for (_, (page, _)) in self.pixels.drain() {
            gpu.free_page(PageKind::Color, page);
        }
    }
}

/// The reason a picture whose pages pass the GPU's budget gives.
const TOO_LARGE: &str = "pictures this large";

/// A number for the layers `layers` shows and the size of each raster:
/// a picture found too large is tried again only once it changes.
fn layout_key(layers: &[Layer<'_>], hasher: &mut impl Hasher) {
    for layer in layers {
        if !layer.style.visible {
            continue;
        }
        layer.id.hash(hasher);
        match &layer.source {
            Source::Raster { raster, .. } => [raster.width(), raster.height()].hash(hasher),
            Source::Group(members) => layout_key(members, hasher),
            _ => {}
        }
        layer
            .mask
            .map(|mask| [mask.width(), mask.height()])
            .hash(hasher);
    }
}

/// Compositing a picture on a [`CanvasGpu`] (see the module), into a
/// canvas of its own.
pub struct GpuCompositor {
    canvas: u64,
    camera_rasters: super::scene::CameraRasters,
    /// Over the transparency checkerboard and opaque, as the screen
    /// shows it, rather than straight RGBA.
    shown: bool,
    slots: HashMap<Slot, Paged>,
    frame: u64,
    /// Counts page writes: a tile is drawn again when the stamps of the
    /// pages it reads change.
    stamp: u64,
    /// What each 256 pixel tile of the canvas was last drawn from (a
    /// hash of its words and the stamps of its pages), row by row.
    plans: Vec<Option<u64>>,
    plan_size: [u32; 2],
    live: Option<Arc<dyn LiveStroke>>,
    live_pages: LivePages,
    /// Canvas rectangles whose stroke tiles changed since they were
    /// last read.
    live_dirty: Vec<[u32; 4]>,
    /// Changes whenever a render draws anything, from the count the CPU
    /// compositor's versions come from.
    version: u64,
    /// The layers (see [`layout_key`]) last found to need more than the
    /// GPU's budget.
    refused: Option<u64>,
    /// Makes its program without waiting (see [`Self::without_waiting`]).
    hasty: bool,
    /// The budget of the GPU it last drew on.
    budget: u64,
    /// Pages written so far.
    sent: u64,
    /// The first layer drawn is the lowest layers made one (see
    /// [`fit_budget`]).
    prefix: bool,
    /// Strokes set or taken away since the last render: their layers and
    /// the layer pixels each showed.
    live_pending: Vec<(EntityId, [i64; 4])>,
    /// Canvas rectangles a stroke changed since baked layers were last
    /// baked.
    bake_dirty: Vec<(EntityId, [i64; 4])>,
    /// Which squares of each raster layer hold anything, to know what
    /// the picture will take on the GPU before sending it.
    content: HashMap<EntityId, Content>,
    /// The device its pages are on ([`CanvasGpu::device`]).
    device: u64,
    /// A layer shown from triangles in place of its pixels.
    preview: preview::Preview,
    /// A layer shown with a filter's preview on it.
    filter_preview: filter::FilterPreview,
}

impl std::fmt::Debug for GpuCompositor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCompositor")
            .field("rasters", &self.slots.len())
            .finish_non_exhaustive()
    }
}

/// The shown layers of `picture` (at its top level) that only the CPU
/// draws, each with what in it the GPU does not draw: hidden, the rest
/// of the picture composites on the GPU.
#[must_use]
pub fn cpu_only_layers(
    arena: &Arena,
    picture: EntityId,
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Vec<(EntityId, &'static str)> {
    let layers = gather_stack(arena, picture, options, view, false);
    layers
        .iter()
        .filter_map(|layer| {
            let id = layer.id?;
            refusal(std::slice::from_ref(layer)).map(|what| (id, what))
        })
        .collect()
}

/// Whether the GPU draws every layer of `layers` that can show, by its
/// program or baked: everything but a correction that mixes channels,
/// which reads what is under it.
fn supported(layers: &[Layer<'_>]) -> Result<(), GpuRenderError> {
    match refusal(layers) {
        Some(what) => Err(GpuRenderError::Unsupported(what)),
        None => Ok(()),
    }
}

/// What among `layers` (at one level: a folder that is baked takes its
/// own members along) only the CPU draws.
fn refusal(layers: &[Layer<'_>]) -> Option<&'static str> {
    layers.iter().find_map(|layer| match &layer.source {
        Source::Correction(Correction::Pixel(filter))
            if layer.style.visible && mixing(filter, NO_PAGE).is_none() =>
        {
            Some("this correction")
        }
        _ => None,
    })
}

/// The words `gpu.wgsl` does correction `filter` by, one that mixes
/// channels (see `mixing` there), with `ramp` the page of its gradient
/// map's colors; `None` for one it does not do.
fn mixing(filter: &crate::filters::Filter, ramp: u32) -> Option<[[u32; 4]; 4]> {
    use crate::filters::Filter;
    let unit = |rgb: [u8; 3]| rgb.map(|value| f32::from(value) / 255.0);
    let (op, params) = match *filter {
        Filter::HueSaturation {
            hue,
            saturation,
            luminosity,
        } => (1, [[hue, saturation, luminosity, 0.0], [0.0; 4], [0.0; 4]]),
        Filter::ColorBalance { shifts, .. } => {
            let row = |[r, g, b]: [f32; 3]| [r, g, b, 0.0];
            (2, [row(shifts[0]), row(shifts[1]), row(shifts[2])])
        }
        Filter::Binarize { threshold } => (3, [[threshold, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4]]),
        Filter::GradientMap { from, to } => {
            let ([a, b, c], [d, e, f]) = (unit(from), unit(to));
            (4, [[a, b, c, 0.0], [d, e, f, 0.0], [0.0; 4]])
        }
        Filter::Gradient { .. } => (5, [[0.0; 4]; 3]),
        _ => return None,
    };
    Some([
        [op, ramp, 0, 0],
        floats(params[0]),
        floats(params[1]),
        floats(params[2]),
    ])
}

/// Why the program cannot draw `layer` itself, `depth` folders deep, so
/// it is baked: what [`rows::unblended`](super::rows) gives for it, made
/// on the CPU into pages of the canvas's own squares and blended by the
/// program like any raster. Exact, as nothing it bakes reads under the
/// layer (its opacity, clipping and blending stay the program's).
fn bake_reason(layer: &Layer<'_>, depth: usize) -> Option<&'static str> {
    if !layer.style.visible {
        return None;
    }
    let effects = &layer.effects;
    match &layer.source {
        Source::Material { .. } => Some("material layers"),
        Source::Gradient(gradient) if gradient.look.dither.is_some() => Some("dithered gradients"),
        Source::Raster { raster, .. } if raster.format() == PixelFormat::RgbaF32 => {
            Some("float pixels")
        }
        Source::Group(members) => {
            if depth + 1 >= DEPTH {
                Some("folders nested this deep")
            } else {
                refusal(members)
            }
        }
        _ => None,
    }
    .or_else(|| layer.bend.is_some().then_some("animated deformation pins"))
    .or_else(|| {
        (layer.warp.is_some() && !warp_drawn(layer)).then_some("layers seen through a camera")
    })
    .or_else(|| {
        layer
            .live
            .as_ref()
            .filter(|live| live.brush_view().is_none())
            .map(|_| "this kind of stroke being painted")
    })
    .or_else(|| {
        (effects.border.is_some()
            || effects.watercolor.is_some()
            || effects.extract.is_some()
            || effects.tone.is_some())
        .then_some("these layer effects")
    })
    .or_else(|| {
        let float = |mask: &RasterTile2D| mask.format() == PixelFormat::RgbaF32;
        (layer.mask.is_some_and(float) || layer.outer.iter().any(|(mask, _)| float(mask)))
            .then_some("float masks")
    })
    .or_else(|| {
        let far = |at: [i64; 2]| at.iter().any(|value| value.abs() >= FARTHEST);
        let offset = match &layer.source {
            Source::Raster { offset, .. } => *offset,
            _ => [0, 0],
        };
        (far(offset) || far(layer.mask_offset) || layer.outer.iter().any(|(_, at)| far(*at)))
            .then_some("layers this far off the picture")
    })
}

/// [`bake_reason`] of a layer at the top of the picture, for the tests.
#[cfg(test)]
pub(super) fn bake_reason_of(layer: &Layer<'_>) -> Option<&'static str> {
    bake_reason(layer, 0)
}

/// Whether the program draws `layer`, seen through a camera, itself: its
/// pixels read through the camera as `Layer::sample` reads them
/// (bilinear, premultiplied) and its mask as `Layer::seen` does (the
/// nearest pixel). Not while a stroke is painted on it (`Layer::sample`
/// reads the stroke too), for a camera that is not a number, or a raster
/// with more than [`MOST_WARPED_PAGES`] pages.
fn warp_drawn(layer: &Layer<'_>) -> bool {
    let pages = |raster: &RasterTile2D| {
        u64::from(raster.width().div_ceil(PAGE)) * u64::from(raster.height().div_ceil(PAGE))
    };
    let small = |raster: &RasterTile2D| pages(raster) <= MOST_WARPED_PAGES;
    layer.live.is_none()
        && layer
            .warp
            .is_some_and(|m| m.iter().all(|value| value.is_finite()))
        && match &layer.source {
            Source::Raster { raster, .. } => small(raster),
            _ => true,
        }
        && layer.mask.is_none_or(small)
}

/// The camera the program reads `layer` through: its warp, when it
/// changes what shows (its pixels, or its mask).
fn warp_used(layer: &Layer<'_>) -> Option<[f32; 6]> {
    layer
        .warp
        .filter(|_| matches!(layer.source, Source::Raster { .. }) || layer.mask.is_some())
}

/// The words reading `paged`, placed at `offset`, through the camera `m`
/// over the canvas tile at `tile` (see `table_page` in `gpu.wgsl`): a
/// head `[origin x, origin y, columns | rows << 16, table words]`, the
/// origin the canvas pixel of the top left of the first page, then the
/// pages of every page square the tile can see, row by row, eight to a
/// word; with the stamps of those pages summed up. `shift` is what the
/// sampling takes off the point the camera sees (half a pixel for
/// bilinear). `None` when none of those pages holds anything.
fn warped_words(
    paged: &Paged,
    offset: [i64; 2],
    m: [f32; 6],
    tile: [i64; 2],
    shift: f32,
) -> Option<(Vec<[u32; 4]>, u64)> {
    let size = i64::from(PAGE);
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (dx, dy) in [(0.5, 0.5), (255.5, 0.5), (0.5, 255.5), (255.5, 255.5)] {
        let (px, py) = (tile[0] as f32 + dx, tile[1] as f32 + dy);
        let seen = [
            m[0] * px + m[1] * py + m[4] - shift,
            m[2] * px + m[3] * py + m[5] - shift,
        ];
        for axis in 0..2 {
            low[axis] = low[axis].min(seen[axis]);
            high[axis] = high[axis].max(seen[axis]);
        }
    }
    let down = i64::from(paged.size[1].div_ceil(PAGE));
    let ends = [i64::from(paged.across), down];
    let mut first = [0_i64; 2];
    let mut last = [0_i64; 2];
    for axis in 0..2 {
        // A pixel of margin for rounding, and the next pixel bilinear
        // reads.
        let from = (low[axis].floor() as i64).saturating_sub(1 + offset[axis]);
        let to = (high[axis].floor() as i64)
            .saturating_add(2)
            .saturating_sub(offset[axis]);
        first[axis] = from.div_euclid(size).max(0);
        last[axis] = to.div_euclid(size).min(ends[axis] - 1);
        if first[axis] > last[axis] {
            return None;
        }
    }
    let (columns, rows) = (last[0] - first[0] + 1, last[1] - first[1] + 1);
    let mut pages = Vec::with_capacity((columns * rows) as usize);
    let mut stamps = 0_u64;
    let mut any = false;
    for y in first[1]..=last[1] {
        for x in first[0]..=last[0] {
            let (page, stamp) = paged.page(x, y);
            any |= page != NO_PAGE;
            stamps = stamps.wrapping_mul(31).wrapping_add(stamp);
            pages.push(page);
        }
    }
    if !any {
        return None;
    }
    let origin = [offset[0] + first[0] * size, offset[1] + first[1] * size];
    let table = pages.len().div_ceil(8);
    let mut words = Vec::with_capacity(table + 1);
    words.push([
        origin[0] as i32 as u32,
        origin[1] as i32 as u32,
        columns as u32 | ((rows as u32) << 16),
        table as u32,
    ]);
    for eight in pages.chunks(8) {
        let mut word = [NO_PAGE | (NO_PAGE << 16); 4];
        for (n, page) in eight.iter().enumerate() {
            let half = &mut word[n / 2];
            if n % 2 == 0 {
                *half = (*half & 0xffff_0000) | page;
            } else {
                *half = (*half & 0xffff) | (page << 16);
            }
        }
        words.push(word);
    }
    Some((words, stamps))
}

/// The table words of a warped raster that reads nothing (see
/// [`warped_words`]): no page squares.
const WARPED_NOTHING: [u32; 4] = [0, 0, 0, 0];

/// Whether `layer`, member `index` of a list `depth` folders deep, is
/// baked: by [`bake_reason`], or as the run of the lowest layers made one
/// (`prefix`, see [`fit_budget`]).
fn bakes(prefix: bool, layer: &Layer<'_>, depth: usize, index: usize) -> bool {
    (prefix && depth == 0 && index == 0) || bake_reason(layer, depth).is_some()
}

/// About how many bytes of pages `layer` takes on the GPU on a canvas of
/// `size` (its rasters' whole size, a baked one the canvas's).
fn page_cost(
    layer: &Layer<'_>,
    depth: usize,
    size: [u32; 2],
    content: &mut dyn FnMut(EntityId, &RasterTile2D) -> u64,
) -> u64 {
    if !layer.style.visible {
        return 0;
    }
    let pages = |w: u32, h: u32, kind: PageKind| {
        u64::from(w.div_ceil(PAGE))
            * u64::from(h.div_ceil(PAGE))
            * u64::from(PAGE * PAGE * kind.bytes())
    };
    if bake_reason(layer, depth).is_some() {
        return pages(size[0], size[1], PageKind::Color);
    }
    let own = match &layer.source {
        // Only the squares it has pixels in are sent.
        Source::Raster { raster, .. } => match layer.id {
            Some(id) if raster.format() == PixelFormat::Rgba8 => {
                content(id, raster) * u64::from(PAGE * PAGE * PageKind::Color.bytes())
            }
            _ => pages(raster.width(), raster.height(), PageKind::Color),
        },
        Source::Group(members) => members
            .iter()
            .map(|member| page_cost(member, depth + 1, size, content))
            .sum(),
        _ => 0,
    };
    let masks: u64 = layer
        .mask
        .iter()
        .chain(layer.outer.iter().map(|(mask, _)| mask))
        .map(|mask| pages(mask.width(), mask.height(), PageKind::Gray))
        .sum();
    own + masks
}

/// `layers` as the GPU draws them within `budget` bytes on a canvas of
/// `size`: as they are when they fit, or with their lowest layers made
/// one folder that is baked (composited on the CPU into one layer's
/// pages), as few as leave the rest room. Exact, as the lowest layers
/// composite from nothing either way; the first layer left on its own is
/// never a clipped one. The second answer says whether it made one.
fn fit_budget<'a>(
    layers: Vec<Layer<'a>>,
    size: [u32; 2],
    budget: u64,
    content: &mut dyn FnMut(EntityId, &RasterTile2D) -> u64,
) -> (Vec<Layer<'a>>, bool) {
    let room = budget / 10 * 9;
    let costs: Vec<u64> = layers
        .iter()
        .map(|layer| page_cost(layer, 0, size, content))
        .collect();
    if costs.iter().sum::<u64>() <= room || layers.len() < 2 {
        return (layers, false);
    }
    let baked = u64::from(size[0].div_ceil(PAGE))
        * u64::from(size[1].div_ceil(PAGE))
        * u64::from(PAGE * PAGE * PageKind::Color.bytes());
    let mut left = room.saturating_sub(baked);
    let mut split = layers.len();
    while split > 1 && costs[split - 1] <= left {
        left -= costs[split - 1];
        split -= 1;
    }
    while split < layers.len() && layers[split].style.clip {
        split += 1;
    }
    if split < 2 {
        return (layers, false);
    }
    let mut layers = layers;
    let rest = layers.split_off(split);
    let mut out = vec![Layer::new(
        Source::Group(layers),
        picture::LayerStyle::default(),
    )];
    out.extend(rest);
    (out, true)
}

/// Which page squares of a raster hold anything: each square's tile
/// revision when it was looked at, and what was found.
#[derive(Debug, Default)]
struct Content {
    revisions: Vec<u64>,
    any: Vec<bool>,
}

/// How many page squares of `raster` hold anything, looking again only at
/// the squares whose pixels changed since `known` was found.
fn content_pages(known: &mut Content, raster: &RasterTile2D) -> u64 {
    let across = raster.width().div_ceil(PAGE);
    let count = (across * raster.height().div_ceil(PAGE)) as usize;
    let revisions = raster.tile_revisions();
    if known.any.len() != count {
        *known = Content {
            revisions: vec![u64::MAX; count],
            any: vec![false; count],
        };
    }
    let same = TILE_SIZE == PAGE && revisions.len() == count;
    let now = |index: usize| revisions.get(index).copied().filter(|_| same);
    let changed: Vec<usize> = (0..count)
        .filter(|index| now(*index).is_none_or(|now| now != known.revisions[*index]))
        .collect();
    // A picture opened looks at every square, gigabytes for a hundred
    // layers: on every core.
    let found = super::tiles::each_index(changed.len(), |n| {
        let index = changed[n];
        square_has_pixels(raster, index as u32 % across, index as u32 / across)
    });
    for (index, any) in changed.into_iter().zip(found) {
        known.any[index] = any;
        known.revisions[index] = now(index).unwrap_or(u64::MAX);
    }
    known.any.iter().filter(|any| **any).count() as u64
}

/// Whether page square `(tx, ty)` of an 8-bit RGBA `raster` has any
/// pixel that is not clear.
fn square_has_pixels(raster: &RasterTile2D, tx: u32, ty: u32) -> bool {
    let Some(bytes) = raster.bytes() else {
        return true;
    };
    let width = raster.width();
    let (x0, y0) = (tx * PAGE, ty * PAGE);
    let (w, h) = ((width - x0).min(PAGE), (raster.height() - y0).min(PAGE));
    (0..h).any(|y| {
        let row = ((y0 + y) * width + x0) as usize * 4;
        bytes[row..row + w as usize * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    })
}

/// The slot a baked layer's pages are kept in: by its entity, or by its
/// place (`path`) for a layer with none.
fn baked_slot(layer: &Layer<'_>, path: u64) -> Slot {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match layer.id {
        Some(id) => id.hash(&mut hasher),
        None => path.hash(&mut hasher),
    }
    Slot::Baked(hasher.finish())
}

/// The place of member `index` of the layers at place `path`.
fn member_path(path: u64, index: usize) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (path, index).hash(&mut hasher);
    hasher.finish()
}

/// How far from a pixel the effects of `layer` itself read (border,
/// watercolor edge, extracted lines), in pixels.
fn reach(layer: &Layer<'_>) -> i64 {
    let effects = &layer.effects;
    let widest = [
        effects.border.map(|border| border.0),
        effects.watercolor.map(|rim| rim.0),
        effects.extract.map(|lines| lines.1),
    ]
    .into_iter()
    .flatten()
    .filter(|width| width.is_finite())
    .fold(0.0_f32, f32::max);
    if widest > 0.0 {
        widest.min(65_536.0).ceil() as i64 + 2
    } else {
        0
    }
}

/// [`reach`] of `layer` and, for a folder, of whatever it holds.
fn total_reach(layer: &Layer<'_>) -> i64 {
    let inner = match &layer.source {
        Source::Group(members) => members.iter().map(total_reach).max().unwrap_or(0),
        _ => 0,
    };
    reach(layer) + inner
}

/// Feeds what of `layer` holds everywhere into `hasher`: its settings and
/// the sizes of its rasters, and of its members for a folder.
fn bake_settings(layer: &Layer<'_>, hasher: &mut impl Hasher) {
    layer.shade.hash(hasher);
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}",
        layer.style, layer.effects, layer.tint, layer.warp, layer.mask_offset
    )
    .hash(hasher);
    layer.id.hash(hasher);
    if let Some(bend) = &layer.bend {
        bend.stamp(hasher);
    }
    let shape = |raster: &RasterTile2D| (raster.width(), raster.height(), raster.format() as u8);
    layer.mask.map(shape).hash(hasher);
    for (mask, at) in &layer.outer {
        (shape(mask), at).hash(hasher);
    }
    match &layer.source {
        Source::Paper(rgb) => format!("paper {rgb:?}").hash(hasher),
        Source::Solid(rgba) => format!("solid {rgba:?}").hash(hasher),
        Source::Gradient(gradient) => format!("{gradient:?}").hash(hasher),
        Source::Material { image, place } => {
            content(image).hash(hasher);
            format!("{place:?}").hash(hasher);
        }
        Source::Raster { raster, offset } => (shape(raster), offset).hash(hasher),
        Source::Correction(Correction::Table(table)) => table.hash(hasher),
        Source::Correction(Correction::Pixel(filter) | Correction::Exact(filter)) => {
            format!("{filter:?}").hash(hasher);
        }
        Source::Group(members) => {
            members.len().hash(hasher);
            for member in members {
                bake_settings(member, hasher);
            }
        }
    }
}

/// Feeds the revisions of the raster tiles `layer` reads for the canvas
/// rectangle `rect` into `hasher`.
fn bake_tiles(layer: &Layer<'_>, rect: [i64; 4], hasher: &mut impl Hasher) {
    if !layer.style.visible {
        return;
    }
    let r = reach(layer);
    let rect = [rect[0] - r, rect[1] - r, rect[2] + r, rect[3] + r];
    // Through a camera a pixel may look anywhere on the layer.
    let whole = layer.warp.is_some();
    match &layer.source {
        Source::Raster { raster, offset } => revisions_in(raster, *offset, rect, whole, hasher),
        Source::Group(members) => {
            for member in members {
                bake_tiles(member, rect, hasher);
            }
        }
        _ => {}
    }
    if let Some(mask) = layer.mask {
        revisions_in(mask, layer.mask_offset, rect, whole, hasher);
    }
    for (mask, at) in &layer.outer {
        revisions_in(mask, *at, rect, false, hasher);
    }
}

/// Feeds the revisions of the tiles of `raster`, placed at `offset`,
/// that the canvas rectangle `rect` covers (all of them when `whole`)
/// into `hasher`.
fn revisions_in(
    raster: &RasterTile2D,
    offset: [i64; 2],
    rect: [i64; 4],
    whole: bool,
    hasher: &mut impl Hasher,
) {
    let revisions = raster.tile_revisions();
    let size = i64::from(TILE_SIZE);
    let across = i64::from(raster.width().div_ceil(TILE_SIZE));
    let down = i64::from(raster.height().div_ceil(TILE_SIZE));
    if whole || revisions.len() as i64 != across * down {
        revisions.hash(hasher);
        return;
    }
    let x0 = (rect[0] - offset[0]).div_euclid(size).max(0);
    let y0 = (rect[1] - offset[1]).div_euclid(size).max(0);
    let x1 = (rect[2] - 1 - offset[0]).div_euclid(size).min(across - 1);
    let y1 = (rect[3] - 1 - offset[1]).div_euclid(size).min(down - 1);
    for ty in y0..=y1 {
        for tx in x0..=x1 {
            revisions[(ty * across + tx) as usize].hash(hasher);
        }
    }
}

/// A number for the colors of `map` along it.
fn ramp_key(map: &crate::gradient_map::GradientMap) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{map:?}").hash(&mut hasher);
    hasher.finish()
}

/// The colors of `map` along it as two color pages, the high bytes and
/// the low bytes of 16 bit straight RGBA: texel `n` (row by row) is the
/// color at place `n / 65535` (`ramp` in `gpu.wgsl` reads them).
fn ramp_bytes(map: &crate::gradient_map::GradientMap) -> [Vec<u8>; 2] {
    let count = PAGE * PAGE;
    let mut high = Vec::with_capacity(count as usize * 4);
    let mut low = Vec::with_capacity(count as usize * 4);
    for n in 0..count {
        let color = map.at(n as f32 / (count - 1) as f32);
        for value in color {
            let wide = (value.clamp(0.0, 1.0) * 65535.0).round() as u16;
            high.push((wide >> 8) as u8);
            low.push(wide as u8);
        }
    }
    [high, low]
}

/// The number `gpu.wgsl` knows a gradient's shape by.
const fn shape_code(shape: crate::gradient::Shape) -> u32 {
    match shape {
        crate::gradient::Shape::Linear => 0,
        crate::gradient::Shape::Circle => 1,
        crate::gradient::Shape::Ellipse => 2,
    }
}

/// The number `gpu.wgsl` knows a gradient's edge process by.
const fn edge_code(edge: crate::gradient::Edge) -> u32 {
    match edge {
        crate::gradient::Edge::Extend => 0,
        crate::gradient::Edge::Repeat => 1,
        crate::gradient::Edge::Mirror => 2,
        crate::gradient::Edge::Clip => 3,
    }
}

/// The page of a baked `layer` (see [`bake_reason`]) over the canvas
/// rectangle `rect` (in one page square), straight RGBA8; `None` when
/// nothing of it shows there.
fn bake_page(layer: &Layer<'_>, rect: [u32; 4]) -> Option<Vec<u8>> {
    let mut out = vec![0_u8; (PAGE * PAGE * 4) as usize];
    let mut any = false;
    if let Source::Group(members) = &layer.source {
        // A folder's members as the CPU compositor's tiles take them:
        // only those that show in each 64 pixel square, read along rows
        // where they are plain.
        for by in (rect[1]..rect[3]).step_by(64) {
            for bx in (rect[0]..rect[2]).step_by(64) {
                let picks = rows::picks(members, bx, by);
                let plain = rows::picks_plain(members, &picks);
                for y in by..(by + 64).min(rect[3]) {
                    let sources = if plain {
                        rows::pick_rows(members, &picks, y)
                    } else {
                        Vec::new()
                    };
                    for x in bx..(bx + 64).min(rect[2]) {
                        let color = rows::unblended(layer, x, y, |members| {
                            if plain {
                                rows::fold_plain_picked(members, &picks, &sources, x)
                            } else {
                                rows::fold_picked(members, &picks, x, y)
                            }
                        });
                        any |= put(&mut out, rect, x, y, color);
                    }
                }
            }
        }
        return any.then_some(out);
    }
    for y in rect[1]..rect[3] {
        for x in rect[0]..rect[2] {
            let color = rows::unblended(layer, x, y, |members| rows::pixel(members, x, y));
            any |= put(&mut out, rect, x, y, color);
        }
    }
    any.then_some(out)
}

/// Writes `color` (straight) at canvas pixel `(x, y)` of the page over
/// `rect` as bytes; `true` when it shows at all.
fn put(out: &mut [u8], rect: [u32; 4], x: u32, y: u32, color: [f32; 4]) -> bool {
    let alpha = rows::to_byte(color[3]);
    if alpha == 0 {
        return false;
    }
    let at = (((y - rect[1]) * PAGE + (x - rect[0])) * 4) as usize;
    out[at..at + 4].copy_from_slice(&[
        rows::to_byte(color[0]),
        rows::to_byte(color[1]),
        rows::to_byte(color[2]),
        alpha,
    ]);
    true
}

/// Whether the program that composites pictures for the screen is made
/// on `gpu`, starting to make it beside the caller when it is not; once
/// it is, the program with the extras ([`program_with`]) is started
/// beside the caller too.
///
/// # Errors
/// When it does not compile.
pub fn program_ready(gpu: &mut dyn CanvasGpu) -> Result<bool, CanvasGpuError> {
    let ready = gpu.program_ready(program_key(true, false), &program(true))?;
    if ready {
        // The program with the extras next, beside the interface, so a
        // picture or a filter's preview that needs it finds it made.
        gpu.program_soon(program_key(true, true), &program_with(true, true));
    }
    Ok(ready)
}

/// The key of the program [`program_with`] makes.
#[must_use]
pub fn program_key(shown: bool, extra: bool) -> u64 {
    PROGRAM_KEY ^ u64::from(shown) ^ (u64::from(extra) << 1)
}

/// The program for a canvas over the checkerboard (`shown`) or of
/// straight RGBA, without what few pictures use (see [`program_with`]).
#[must_use]
pub fn program(shown: bool) -> String {
    program_with(shown, false)
}

/// The program for a canvas over the checkerboard (`shown`) or of
/// straight RGBA; with `extra`, it also draws layers seen through a
/// camera, the corrections that mix channels, gradient layers and layer
/// effects (see [`needs_extra`]). Direct3D's shader compiler takes about
/// 0.6 s for the plain one and 2.5 s for the other (an RTX 5070).
#[must_use]
pub fn program_with(shown: bool, extra: bool) -> String {
    let end = if shown {
        "fn composite(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32> {
    let c = stack(pixel, first, count);
    let under = checker_gray(pixel);
    return vec4<f32>(c.xyz * c.w + vec3<f32>(under) * (1.0 - c.w), 1.0);
}
"
    } else {
        "fn composite(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32> {
    return stack(pixel, first, count);
}
"
    };
    format!("const EXTRA: bool = {extra};\n{PROGRAM}\n{end}")
}

/// Whether `layers` (folders and all) need the program with the extras:
/// a layer seen through a camera, a correction that mixes channels, a
/// gradient layer or layer effects. It may say yes for a layer that ends
/// up baked; never no for one the shader draws.
fn needs_extra(layers: &[Layer<'_>]) -> bool {
    layers.iter().any(|layer| {
        warp_used(layer).is_some()
            || !layer.effects.is_plain()
            || matches!(
                layer.source,
                Source::Gradient(_) | Source::Correction(Correction::Pixel(_))
            )
            || matches!(&layer.source, Source::Group(members) if needs_extra(members))
    })
}

/// Puts `live` on the layer of `layers` it is painted on.
fn attach_live(layers: &mut [Layer<'_>], live: &Arc<dyn LiveStroke>) {
    for layer in layers {
        if let Source::Group(members) = &mut layer.source {
            attach_live(members, live);
        } else if !layer.filtered
            && matches!(layer.source, Source::Raster { .. })
            && layer.id == Some(live.layer())
        {
            layer.live = Some(Arc::clone(live));
        }
    }
}

/// Where the raster layer `id` of `layers` sits, if it is one of them.
fn live_offset(layers: &[Layer<'_>], id: EntityId) -> Option<[i64; 2]> {
    layers.iter().find_map(|layer| match &layer.source {
        Source::Group(members) => live_offset(members, id),
        Source::Raster { offset, .. } if layer.id == Some(id) => Some(*offset),
        _ => None,
    })
}

/// The page of page square `square` in `map`, taken (and cleared) when
/// there is none yet; stamped `stamp`.
fn live_page(
    gpu: &mut dyn CanvasGpu,
    map: &mut HashMap<[i64; 2], (Page, u64)>,
    square: [i64; 2],
    kind: PageKind,
    stamp: u64,
) -> Result<Page, GpuRenderError> {
    if let Some((page, at)) = map.get_mut(&square) {
        *at = stamp;
        return Ok(*page);
    }
    let page = gpu.alloc_page(kind)?;
    let stride = (PAGE * kind.bytes()) as usize;
    gpu.write_page(
        kind,
        page,
        [0, 0],
        [PAGE, PAGE],
        &vec![0; stride * PAGE as usize],
        stride,
    );
    map.insert(square, (page, stamp));
    Ok(page)
}

/// A number for what `raster` holds now.
fn content(raster: &RasterTile2D) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (raster.width(), raster.height(), raster.format() as u8).hash(&mut hasher);
    raster.tile_revisions().hash(&mut hasher);
    hasher.finish()
}

/// The 256 by 256 page of tile `(tx, ty)` of `raster` as `kind` holds
/// it, zero past the raster's edge; `None` when it holds nothing (no
/// alpha for colors, no cover for masks).
fn page_bytes(raster: &RasterTile2D, kind: PageKind, tx: u32, ty: u32) -> Option<Vec<u8>> {
    let bytes = raster.bytes()?;
    let (width, height) = (raster.width(), raster.height());
    let (x0, y0) = (tx * PAGE, ty * PAGE);
    let (w, h) = ((width - x0).min(PAGE), (height - y0).min(PAGE));
    let per = kind.bytes() as usize;
    let mut out = vec![0_u8; (PAGE * PAGE) as usize * per];
    let mut any = false;
    for y in 0..h {
        let row = ((y0 + y) * width + x0) as usize;
        let to = (y * PAGE) as usize * per;
        match (raster.format(), kind) {
            (PixelFormat::Rgba8, PageKind::Color) => {
                let from = &bytes[row * 4..(row + w as usize) * 4];
                any |= from.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
                out[to..to + from.len()].copy_from_slice(from);
            }
            (PixelFormat::Gray8, PageKind::Color) => {
                any = true;
                for (x, value) in bytes[row..row + w as usize].iter().enumerate() {
                    out[to + x * 4..to + x * 4 + 4].copy_from_slice(&[*value, *value, *value, 255]);
                }
            }
            (PixelFormat::Gray8, PageKind::Gray) => {
                let from = &bytes[row..row + w as usize];
                any |= from.iter().any(|value| *value != 0);
                out[to..to + from.len()].copy_from_slice(from);
            }
            (PixelFormat::Rgba8, PageKind::Gray) => {
                for (x, p) in bytes[row * 4..(row + w as usize) * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                {
                    any |= p[3] != 0;
                    out[to + x] = p[3];
                }
            }
            _ => return None,
        }
    }
    any.then_some(out)
}

impl GpuCompositor {
    /// A compositor drawing into canvas `canvas` of the GPUs it is given,
    /// with nothing on them yet.
    #[must_use]
    pub fn new(canvas: u64) -> Self {
        Self {
            canvas,
            camera_rasters: super::scene::CameraRasters::default(),
            shown: false,
            slots: HashMap::new(),
            frame: 0,
            stamp: 0,
            plans: Vec::new(),
            plan_size: [0, 0],
            live: None,
            live_pages: LivePages::default(),
            live_dirty: Vec::new(),
            version: super::next_version(),
            refused: None,
            hasty: false,
            budget: u64::MAX,
            sent: 0,
            prefix: false,
            live_pending: Vec::new(),
            bake_dirty: Vec::new(),
            content: HashMap::new(),
            device: 0,
            preview: preview::Preview::default(),
            filter_preview: filter::FilterPreview::default(),
        }
    }

    /// Never waits for its program to be made: until it is, a render
    /// answers [`GpuRenderError::Unsupported`] (the interface shows the
    /// CPU's picture meanwhile).
    #[must_use]
    pub fn without_waiting(mut self) -> Self {
        self.hasty = true;
        self
    }

    /// A number that changes whenever a render draws anything (from the
    /// same count as the CPU compositor's display versions, so the two
    /// never pass for each other).
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// [`Self::new`] for the screen: the canvas holds the picture over
    /// the transparency checkerboard, opaque, as the CPU compositor's
    /// display does.
    #[must_use]
    pub fn shown(canvas: u64) -> Self {
        Self {
            shown: true,
            ..Self::new(canvas)
        }
    }

    /// Shows `live` (a stroke being painted) over its layer, or no stroke.
    pub fn set_live(&mut self, live: Option<Arc<dyn LiveStroke>>) {
        let same = match (&self.live, &live) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            // What the old stroke showed and the new one shows, in its
            // layer's pixels: baked layers holding them are baked again.
            for stroke in [&self.live, &live]
                .into_iter()
                .flatten()
                .filter(|stroke| stroke.projected_revision().is_none())
            {
                if let Some(bounds) = stroke.bounds() {
                    self.live_pending.push((stroke.layer(), bounds));
                }
            }
            self.live = live;
            self.live_dirty.clear();
        }
    }

    /// The stroke tiles in canvas rectangles `rects` changed: the next
    /// render reads them again.
    pub fn live_changed(&mut self, rects: &[[u32; 4]]) {
        if let Some(live) = &self.live {
            let layer = live.layer();
            self.live_dirty.extend_from_slice(rects);
            self.bake_dirty
                .extend(rects.iter().map(|rect| (layer, rect.map(i64::from))));
        }
    }

    /// Forgets what the canvas holds: the next render draws every tile.
    pub fn invalidate(&mut self) {
        self.plans.clear();
    }

    /// About how many bytes of pages it keeps on the GPU.
    #[must_use]
    pub fn memory(&self) -> u64 {
        let slots: u64 = self
            .slots
            .values()
            .map(|paged| {
                paged.pages.iter().flatten().count() as u64
                    * u64::from(PAGE * PAGE * paged.kind.bytes())
            })
            .sum();
        let live = (self.live_pages.coverage.len() as u64 * 2
            + self.live_pages.pixels.len() as u64 * 4)
            * u64::from(PAGE * PAGE);
        slots + live + self.preview.bytes() + self.filter_preview.bytes()
    }

    /// How many pages it has written to the GPU so far (whole or in
    /// part).
    #[must_use]
    pub fn pages_sent(&self) -> u64 {
        self.sent
    }

    /// The canvas it draws into.
    #[must_use]
    pub fn canvas(&self) -> u64 {
        self.canvas
    }

    /// Composites `picture` (as [`render_view`](super::render_view)
    /// does, straight RGBA, or over the checkerboard for [`Self::shown`])
    /// into its canvas on `gpu`, which is made the picture's size. Only
    /// the 256 pixel tiles whose layers, pages or stroke changed since
    /// the last render are drawn; their rectangles come back.
    ///
    /// # Errors
    /// [`GpuRenderError::Unsupported`] when the picture uses something
    /// only the CPU draws, before anything is sent, or needs more than
    /// the GPU's budget ([`CanvasGpu::budget`]; its pages are given back,
    /// and the same layers are not tried again); a GPU failure as it
    /// comes. After an error the next render draws every tile.
    pub fn render(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        arena: &Arena,
        picture: EntityId,
        options: RenderOptions,
        view: Option<&FrameView>,
    ) -> Result<Vec<[u32; 4]>, GpuRenderError> {
        let result = self.render_inner(gpu, arena, picture, options, view);
        if result.is_err() {
            self.plans.clear();
            // Bake every baked layer again: what changed may not be in
            // its pages yet.
            for (slot, paged) in &mut self.slots {
                if matches!(slot, Slot::Baked(_)) {
                    paged.revisions.clear();
                }
            }
        }
        result
    }

    /// Render the interactive screen. Lend it the document's camera
    /// projections, so switching to the GPU, reading a pixel and falling
    /// back to CPU rendering do not each redraw the same 3D scene.
    ///
    /// # Errors
    /// The same as [Self::render]. On error the caller can resume the CPU
    /// compositor at its prior version.
    pub fn render_screen(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        arena: &Arena,
        screen: &mut super::Compositor,
    ) -> Result<Vec<[u32; 4]>, GpuRenderError> {
        std::mem::swap(&mut self.camera_rasters, &mut screen.camera_rasters);
        let result = self.render(
            gpu,
            arena,
            screen.picture,
            RenderOptions::default(),
            screen.view(),
        );
        if result.is_ok() {
            // Park first. This tracks the display version for tab dirtiness
            // without doing a full, hidden CPU composite before the GPU.
            screen.park();
            screen.sync(arena);
        }
        std::mem::swap(&mut self.camera_rasters, &mut screen.camera_rasters);
        result
    }

    fn render_inner(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        arena: &Arena,
        picture: EntityId,
        options: RenderOptions,
        view: Option<&FrameView>,
    ) -> Result<Vec<[u32; 4]>, GpuRenderError> {
        let Some(size) = arena.get_by_id(picture).ok().and_then(picture::size) else {
            return Ok(Vec::new());
        };
        // Given a new device (the old one was lost): none of what was
        // sent is there.
        if gpu.device() != self.device {
            self.forget();
            self.device = gpu.device();
        }
        let mut layers =
            self.camera_rasters
                .gather(arena, picture, options, view, self.live.as_ref());
        layers.extend(review_layer(arena, picture, view));
        if let Some(live) = &self.live
            && live.projected_revision().is_none()
        {
            attach_live(&mut layers, live);
        }
        self.wrap_filtered(&mut layers);
        // Strokes set or taken away, in canvas pixels.
        for (layer, bounds) in std::mem::take(&mut self.live_pending) {
            let Some(offset) = live_offset(&layers, layer) else {
                continue;
            };
            let rect = [
                bounds[0] + offset[0],
                bounds[1] + offset[1],
                bounds[2] + offset[0],
                bounds[3] + offset[1],
            ];
            self.bake_dirty.push((layer, rect));
            if self.live.as_ref().is_some_and(|live| live.layer() == layer) {
                let clamp = |v: i64| v.clamp(0, i64::from(u32::MAX)) as u32;
                self.live_dirty.push(rect.map(clamp));
            }
        }
        supported(&layers)?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        layout_key(&layers, &mut hasher);
        let layout = hasher.finish();
        if self.refused == Some(layout) {
            return Err(GpuRenderError::Unsupported(TOO_LARGE));
        }
        let extra = needs_extra(&layers);
        let key = program_key(self.shown, extra);
        if self.hasty {
            if !gpu.program_ready(key, &program_with(self.shown, extra))? {
                return Err(GpuRenderError::Waiting);
            }
        } else {
            gpu.program(key, &program_with(self.shown, extra))?;
        }
        self.budget = gpu.budget();
        let found = &mut self.content;
        let mut touched = HashSet::new();
        let (mut layers, prefix) = fit_budget(layers, size, self.budget, &mut |id, raster| {
            touched.insert(id);
            content_pages(found.entry(id).or_default(), raster)
        });
        self.content.retain(|id, _| touched.contains(id));
        if prefix != self.prefix {
            self.prefix = prefix;
            self.plans.clear();
        }
        if gpu.canvas(self.canvas, size)? || self.plan_size != size {
            self.plans.clear();
            self.plan_size = size;
        }
        self.frame += 1;
        self.mark_used(&layers, 0, 0);
        let force = std::mem::take(&mut self.bake_dirty);
        let synced = self
            .sync(gpu, &layers, 0)
            .and_then(|()| self.bake(gpu, &mut layers, 0, 0, size, &force))
            .and_then(|()| self.sync_live(gpu, &layers))
            .and_then(|()| self.sync_preview(gpu, size))
            .and_then(|()| self.sync_filter(gpu));
        let synced = match synced {
            Ok(()) if self.over_budget(gpu) => Err(GpuRenderError::Unsupported(TOO_LARGE)),
            other => other,
        };
        if let Err(error) = synced {
            if error == GpuRenderError::Unsupported(TOO_LARGE) {
                self.refused = Some(layout);
                self.release(gpu);
            }
            return Err(error);
        }
        self.refused = None;
        let (columns, rows) = (size[0].div_ceil(PAGE), size[1].div_ceil(PAGE));
        let count = (columns * rows) as usize;
        if self.plans.len() != count {
            self.plans = vec![None; count];
        }
        let mut lists = Vec::new();
        let mut plans = Vec::new();
        for ty in 0..rows {
            for tx in 0..columns {
                let tile = [i64::from(tx * PAGE), i64::from(ty * PAGE)];
                let mut words = Vec::new();
                let stamps = Cell::new(0);
                self.encode(&layers, 0, 0, tile, &mut words, &stamps);
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                words.hash(&mut hasher);
                stamps.get().hash(&mut hasher);
                let plan = hasher.finish();
                let index = (ty * columns + tx) as usize;
                if self.plans[index] == Some(plan) {
                    continue;
                }
                plans.push((index, plan));
                let rect = [
                    tx * PAGE,
                    ty * PAGE,
                    ((tx + 1) * PAGE).min(size[0]),
                    ((ty + 1) * PAGE).min(size[1]),
                ];
                lists.push((rect, words));
            }
        }
        let tiles: Vec<Tile<'_>> = lists
            .iter()
            .map(|(rect, words)| Tile { rect: *rect, words })
            .collect();
        gpu.run(key, self.canvas, &tiles)?;
        for (index, plan) in plans {
            self.plans[index] = Some(plan);
        }
        if !lists.is_empty() {
            self.version = super::next_version();
        }
        self.sweep(gpu);
        Ok(lists.into_iter().map(|(rect, _)| rect).collect())
    }

    /// Reads the stroke tiles that changed into its pages.
    fn sync_live(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        layers: &[Layer<'_>],
    ) -> Result<(), GpuRenderError> {
        let found = self.live.clone().and_then(|live| {
            let offset = live_offset(layers, live.layer())?;
            Some((live, offset))
        });
        let Some((live, offset)) = found else {
            self.live_pages.release(gpu);
            self.live_dirty.clear();
            return Ok(());
        };
        let Some(view) = live.brush_view() else {
            return Ok(());
        };
        let pixels = view.shows_pixels();
        if pixels != self.live_pages.shows_pixels {
            self.live_pages.release(gpu);
            self.live_pages.shows_pixels = pixels;
            if let Some(bounds) = live.bounds() {
                let clamp = |v: i64| v.clamp(0, i64::from(u32::MAX)) as u32;
                self.live_dirty.push([
                    clamp(bounds[0] + offset[0]),
                    clamp(bounds[1] + offset[1]),
                    clamp(bounds[2] + offset[0]),
                    clamp(bounds[3] + offset[1]),
                ]);
            }
        }
        let tile = i64::from(sue_brush::buffer::TILE);
        let mut keys = HashSet::new();
        for [x0, y0, x1, y1] in std::mem::take(&mut self.live_dirty) {
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (lx0, ly0) = (i64::from(x0) - offset[0], i64::from(y0) - offset[1]);
            let (lx1, ly1) = (i64::from(x1) - offset[0], i64::from(y1) - offset[1]);
            for ky in ly0.div_euclid(tile)..=(ly1 - 1).div_euclid(tile) {
                for kx in lx0.div_euclid(tile)..=(lx1 - 1).div_euclid(tile) {
                    keys.insert((kx, ky));
                }
            }
        }
        let area = sue_brush::buffer::AREA;
        let mut coverage = vec![0_u16; area];
        let mut rgba = vec![0_u8; area * 4];
        let side = tile as u32;
        for (kx, ky) in keys {
            let (Ok(x), Ok(y)) = (i32::try_from(kx), i32::try_from(ky)) else {
                continue;
            };
            let key = sue_brush::buffer::TileKey { x, y };
            let square = [
                (kx * tile).div_euclid(i64::from(PAGE)),
                (ky * tile).div_euclid(i64::from(PAGE)),
            ];
            let at = [
                (kx * tile).rem_euclid(i64::from(PAGE)) as u32,
                (ky * tile).rem_euclid(i64::from(PAGE)) as u32,
            ];
            let laid = if pixels {
                let got = view.tile_pixels(key, &mut rgba);
                coverage.fill(u16::from(got));
                got
            } else {
                view.tile_coverage(key, &mut coverage)
            };
            if !laid && !self.live_pages.coverage.contains_key(&square) {
                continue;
            }
            if !laid {
                coverage.fill(0);
            }
            let bytes: Vec<u8> = coverage.iter().flat_map(|c| c.to_le_bytes()).collect();
            self.stamp += 1;
            let stamp = self.stamp;
            let page = live_page(
                gpu,
                &mut self.live_pages.coverage,
                square,
                PageKind::Coverage,
                stamp,
            )?;
            self.sent += 1;
            gpu.write_page(
                PageKind::Coverage,
                page,
                at,
                [side, side],
                &bytes,
                (side * 2) as usize,
            );
            if pixels && laid {
                let page = live_page(
                    gpu,
                    &mut self.live_pages.pixels,
                    square,
                    PageKind::Color,
                    stamp,
                )?;
                self.sent += 1;
                gpu.write_page(
                    PageKind::Color,
                    page,
                    at,
                    [side, side],
                    &rgba,
                    (side * 4) as usize,
                );
            }
        }
        Ok(())
    }

    /// Forgets everything it had on a GPU that is gone (its device lost),
    /// giving nothing back to it: the next render on a new one sends
    /// every page again.
    pub fn forget(&mut self) {
        self.slots.clear();
        self.preview.forget();
        self.filter_preview.forget();
        self.live_pages = LivePages {
            shows_pixels: self.live_pages.shows_pixels,
            ..LivePages::default()
        };
        self.plans.clear();
        self.refused = None;
        // A stroke being painted goes up whole again.
        if let Some(live) = &self.live
            && let Some(bounds) = live.bounds()
        {
            self.live_pending.push((live.layer(), bounds));
        }
    }

    /// Gives every page back (and forgets what the canvas holds).
    pub fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        self.camera_rasters = super::scene::CameraRasters::default();
        self.plans.clear();
        self.live_pages.release(gpu);
        self.preview.release(gpu);
        self.filter_preview.release(gpu);
        for (_, paged) in self.slots.drain() {
            for page in paged.pages.into_iter().flatten() {
                gpu.free_page(paged.kind, page);
            }
        }
    }

    /// Keeps the pages of rasters this frame did not use (a hidden layer
    /// shown again sends nothing) while they fit the budget.
    fn sweep(&mut self, gpu: &mut dyn CanvasGpu) {
        self.evict(gpu, self.budget);
    }

    /// Frees the pages of rasters this frame does not use, the longest
    /// unused first, until it keeps at most `limit` bytes.
    fn evict(&mut self, gpu: &mut dyn CanvasGpu, limit: u64) {
        if self.memory() <= limit {
            return;
        }
        let frame = self.frame;
        let mut unused: Vec<(u64, Slot)> = self
            .slots
            .iter()
            .filter(|(_, paged)| paged.seen != frame)
            .map(|(slot, paged)| (paged.seen, *slot))
            .collect();
        unused.sort_unstable_by_key(|(seen, _)| *seen);
        for (_, slot) in unused {
            if self.memory() <= limit {
                break;
            }
            if let Some(paged) = self.slots.remove(&slot) {
                for page in paged.pages.into_iter().flatten() {
                    gpu.free_page(paged.kind, page);
                }
            }
        }
    }

    /// `true` when what this frame uses passes the budget, after freeing
    /// what it does not use.
    fn over_budget(&mut self, gpu: &mut dyn CanvasGpu) -> bool {
        self.evict(gpu, self.budget);
        self.memory() > self.budget
    }

    /// Marks the slots the visible `layers` read as used this frame, so
    /// none of them is freed to make room for another.
    fn mark_used(&mut self, layers: &[Layer<'_>], depth: usize, path: u64) {
        let frame = self.frame;
        let mut mark = |slot: Slot| {
            if let Some(paged) = self.slots.get_mut(&slot) {
                paged.seen = frame;
            }
        };
        let prefix = self.prefix;
        let mut groups = Vec::new();
        for (index, layer) in layers.iter().enumerate() {
            if !layer.style.visible {
                continue;
            }
            let place = member_path(path, index);
            if bakes(prefix, layer, depth, index) {
                mark(baked_slot(layer, place));
                continue;
            }
            match &layer.source {
                Source::Raster { raster, .. } => mark(
                    layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels),
                ),
                Source::Correction(Correction::Table(table)) => {
                    mark(Slot::Table(table_key(table)));
                }
                Source::Gradient(gradient) => mark(Slot::Ramp(ramp_key(&gradient.look.map))),
                Source::Correction(Correction::Pixel(filter)) => {
                    if let crate::filters::Filter::Gradient { map } = filter.as_ref() {
                        mark(Slot::Ramp(ramp_key(map)));
                    }
                }
                Source::Group(members) => groups.push((members, place)),
                _ => {}
            }
            if let Some(mask) = layer.mask {
                mark(
                    layer
                        .id
                        .map_or_else(|| Slot::Content(content(mask)), Slot::Mask),
                );
            }
            for (mask, _) in &layer.outer {
                mark(Slot::Content(content(mask)));
            }
        }
        for (members, place) in groups {
            self.mark_used(members, depth + 1, place);
        }
    }

    /// Puts what the visible `layers` read on the GPU.
    fn sync(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        layers: &[Layer<'_>],
        depth: usize,
    ) -> Result<(), GpuRenderError> {
        for (index, layer) in layers.iter().enumerate() {
            // A baked layer's own rasters are read on the CPU.
            if !layer.style.visible || bakes(self.prefix, layer, depth, index) {
                continue;
            }
            match &layer.source {
                Source::Raster { raster, .. } => {
                    let slot = layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels);
                    self.raster(gpu, slot, raster, PageKind::Color)?;
                    // Past the budget, stop sending what will not be used.
                    if self.over_budget(gpu) {
                        return Err(GpuRenderError::Unsupported(TOO_LARGE));
                    }
                }
                Source::Correction(Correction::Table(table)) => self.table(gpu, table)?,
                Source::Gradient(gradient) => self.ramp(gpu, &gradient.look.map)?,
                Source::Correction(Correction::Pixel(filter)) => {
                    if let crate::filters::Filter::Gradient { map } = filter.as_ref() {
                        self.ramp(gpu, map)?;
                    }
                }
                Source::Group(members) => self.sync(gpu, members, depth + 1)?,
                _ => {}
            }
            if let Some(mask) = layer.mask {
                let slot = layer
                    .id
                    .map_or_else(|| Slot::Content(content(mask)), Slot::Mask);
                self.raster(gpu, slot, mask, PageKind::Gray)?;
            }
            for (mask, _) in &layer.outer {
                self.raster(gpu, Slot::Content(content(mask)), mask, PageKind::Gray)?;
            }
        }
        Ok(())
    }

    /// Bakes the baked layers of `layers` (see [`bake_reason`]), `depth`
    /// folders deep at place `path`, on a canvas of `size`: the page
    /// squares whose rasters changed, or that a stroke changed (canvas
    /// rectangles `force`, with the layer each stroke is on), are baked
    /// and sent again.
    fn bake(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        layers: &mut [Layer<'_>],
        depth: usize,
        path: u64,
        size: [u32; 2],
        force: &[(EntityId, [i64; 4])],
    ) -> Result<(), GpuRenderError> {
        for (index, layer) in layers.iter_mut().enumerate() {
            let place = member_path(path, index);
            if bakes(self.prefix, layer, depth, index) {
                // Only the strokes on what it holds change it.
                let own: Vec<[i64; 4]> = force
                    .iter()
                    .filter(|(id, _)| live_offset(std::slice::from_ref(layer), *id).is_some())
                    .map(|(_, rect)| *rect)
                    .collect();
                self.bake_layer(gpu, layer, baked_slot(layer, place), size, &own)?;
                if self.over_budget(gpu) {
                    return Err(GpuRenderError::Unsupported(TOO_LARGE));
                }
            } else if layer.style.visible
                && let Source::Group(members) = &mut layer.source
            {
                self.bake(gpu, members, depth + 1, place, size, force)?;
            }
        }
        Ok(())
    }

    /// Bakes `layer` into `slot` (see [`Self::bake`]).
    fn bake_layer(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        layer: &mut Layer<'_>,
        slot: Slot,
        size: [u32; 2],
        force: &[[i64; 4]],
    ) -> Result<(), GpuRenderError> {
        let across = size[0].div_ceil(PAGE);
        let count = (across * size[1].div_ceil(PAGE)) as usize;
        let mut settings = std::collections::hash_map::DefaultHasher::new();
        bake_settings(layer, &mut settings);
        let settings = settings.finish();
        let spread = total_reach(layer);
        let rect_of = |index: usize| {
            let (tx, ty) = (index as u32 % across, index as u32 / across);
            [
                tx * PAGE,
                ty * PAGE,
                ((tx + 1) * PAGE).min(size[0]),
                ((ty + 1) * PAGE).min(size[1]),
            ]
        };
        let mut keys = Vec::with_capacity(count);
        for index in 0..count {
            let rect = rect_of(index).map(i64::from);
            let forced = force.iter().any(|dirty| {
                dirty[0] - spread < rect[2]
                    && rect[0] < dirty[2] + spread
                    && dirty[1] - spread < rect[3]
                    && rect[1] < dirty[3] + spread
            });
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            settings.hash(&mut hasher);
            bake_tiles(layer, rect, &mut hasher);
            if forced {
                self.stamp += 1;
                ("forced", self.stamp).hash(&mut hasher);
            }
            keys.push(hasher.finish());
        }
        let frame = self.frame;
        let paged = self.slots.entry(slot).or_insert_with(|| Paged {
            kind: PageKind::Color,
            size,
            format: PixelFormat::Rgba8,
            revisions: Vec::new(),
            pages: vec![None; count],
            stamps: vec![0; count],
            across,
            seen: frame,
        });
        paged.seen = frame;
        if paged.size != size {
            for page in paged.pages.drain(..).flatten() {
                gpu.free_page(PageKind::Color, page);
            }
            *paged = Paged {
                kind: PageKind::Color,
                size,
                format: PixelFormat::Rgba8,
                revisions: Vec::new(),
                pages: vec![None; count],
                stamps: vec![0; count],
                across,
                seen: frame,
            };
        }
        let dirty: Vec<usize> = (0..count)
            .filter(|index| paged.revisions.get(*index) != Some(&keys[*index]))
            .collect();
        if dirty.is_empty() {
            return Ok(());
        }
        // The effects that look at neighbors, over what is baked.
        let mut union = [u32::MAX, u32::MAX, 0, 0];
        for index in &dirty {
            let rect = rect_of(*index);
            union = [
                union[0].min(rect[0]),
                union[1].min(rect[1]),
                union[2].max(rect[2]),
                union[3].max(rect[3]),
            ];
        }
        prepare(std::slice::from_mut(layer), union);
        let layer: &Layer<'_> = layer;
        let baked = super::tiles::each_index(dirty.len(), |n| bake_page(layer, rect_of(dirty[n])));
        let stride = (PAGE * 4) as usize;
        for (index, bytes) in dirty.into_iter().zip(baked) {
            self.stamp += 1;
            paged.stamps[index] = self.stamp;
            match bytes {
                Some(bytes) => {
                    let page = match paged.pages[index] {
                        Some(page) => page,
                        None => {
                            let page = gpu.alloc_page(PageKind::Color)?;
                            paged.pages[index] = Some(page);
                            page
                        }
                    };
                    self.sent += 1;
                    gpu.write_page(PageKind::Color, page, [0, 0], [PAGE, PAGE], &bytes, stride);
                }
                None => {
                    if let Some(page) = paged.pages[index].take() {
                        gpu.free_page(PageKind::Color, page);
                    }
                }
            }
        }
        paged.revisions = keys;
        Ok(())
    }

    /// Brings `slot` up to `raster`: the tiles whose revision changed
    /// are sent again, all of them when its size or format did.
    fn raster(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        slot: Slot,
        raster: &RasterTile2D,
        kind: PageKind,
    ) -> Result<(), GpuRenderError> {
        let frame = self.frame;
        let stamp = &mut self.stamp;
        let size = [raster.width(), raster.height()];
        let across = size[0].div_ceil(PAGE);
        let count = (across * size[1].div_ceil(PAGE)) as usize;
        let paged = self.slots.entry(slot).or_insert_with(|| Paged {
            kind,
            size,
            format: raster.format(),
            revisions: Vec::new(),
            pages: vec![None; count],
            stamps: vec![0; count],
            across,
            seen: frame,
        });
        if paged.seen == frame && !paged.revisions.is_empty() && paged.size == size {
            // Read twice in one frame (a mask shared by layers).
            if paged.revisions == raster.tile_revisions() {
                return Ok(());
            }
        }
        paged.seen = frame;
        if paged.size != size || paged.format != raster.format() || paged.kind != kind {
            for page in paged.pages.drain(..).flatten() {
                gpu.free_page(paged.kind, page);
            }
            *paged = Paged {
                kind,
                size,
                format: raster.format(),
                revisions: Vec::new(),
                pages: vec![None; count],
                stamps: vec![0; count],
                across,
                seen: frame,
            };
        }
        let revisions = raster.tile_revisions();
        // Pages and tiles are the same squares.
        let same = TILE_SIZE == PAGE && revisions.len() == count;
        for index in 0..count {
            let known = same
                && paged.revisions.len() == count
                && paged.revisions.get(index) == revisions.get(index);
            if known {
                continue;
            }
            let (tx, ty) = (index as u32 % across, index as u32 / across);
            *stamp += 1;
            paged.stamps[index] = *stamp;
            // A whole square of 8-bit pixels goes up straight from the
            // raster, without a copy of its own; whether it holds anything
            // is known from the look at the picture's size this frame.
            let whole = (tx + 1) * PAGE <= size[0] && (ty + 1) * PAGE <= size[1];
            let plain = matches!(
                (raster.format(), kind),
                (PixelFormat::Rgba8, PageKind::Color) | (PixelFormat::Gray8, PageKind::Gray)
            );
            if whole
                && plain
                && let Some(bytes) = raster.bytes()
            {
                let known = match slot {
                    Slot::Pixels(id) => self
                        .content
                        .get(&id)
                        .filter(|found| found.any.len() == count && same)
                        .map(|found| found.any[index]),
                    _ => None,
                };
                let per = kind.bytes() as usize;
                let stride = size[0] as usize * per;
                let start = (ty * PAGE) as usize * stride + (tx * PAGE) as usize * per;
                let any = known.unwrap_or_else(|| {
                    (0..PAGE as usize).any(|y| {
                        let row =
                            &bytes[start + y * stride..start + y * stride + PAGE as usize * per];
                        match kind {
                            PageKind::Color => row.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
                            _ => row.iter().any(|value| *value != 0),
                        }
                    })
                });
                if any {
                    let page = match paged.pages[index] {
                        Some(page) => page,
                        None => {
                            let page = gpu.alloc_page(kind)?;
                            paged.pages[index] = Some(page);
                            page
                        }
                    };
                    self.sent += 1;
                    gpu.write_page(kind, page, [0, 0], [PAGE, PAGE], &bytes[start..], stride);
                } else if let Some(page) = paged.pages[index].take() {
                    gpu.free_page(kind, page);
                }
                continue;
            }
            match page_bytes(raster, kind, tx, ty) {
                Some(bytes) => {
                    let page = match paged.pages[index] {
                        Some(page) => page,
                        None => {
                            let page = gpu.alloc_page(kind)?;
                            paged.pages[index] = Some(page);
                            page
                        }
                    };
                    let stride = (PAGE * kind.bytes()) as usize;
                    self.sent += 1;
                    gpu.write_page(kind, page, [0, 0], [PAGE, PAGE], &bytes, stride);
                }
                None => {
                    if let Some(page) = paged.pages[index].take() {
                        gpu.free_page(kind, page);
                    }
                }
            }
        }
        paged.revisions = if same { revisions.to_vec() } else { Vec::new() };
        Ok(())
    }

    /// Puts a gradient's colors along it on the GPU (see [`ramp_bytes`]).
    fn ramp(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        map: &crate::gradient_map::GradientMap,
    ) -> Result<(), GpuRenderError> {
        let slot = Slot::Ramp(ramp_key(map));
        if let Some(paged) = self.slots.get_mut(&slot) {
            paged.seen = self.frame;
            return Ok(());
        }
        let mut pages = Vec::new();
        for bytes in ramp_bytes(map) {
            let page = gpu.alloc_page(PageKind::Color)?;
            self.sent += 1;
            gpu.write_page(
                PageKind::Color,
                page,
                [0, 0],
                [PAGE, PAGE],
                &bytes,
                (PAGE * 4) as usize,
            );
            pages.push(Some(page));
        }
        self.stamp += 1;
        self.slots.insert(
            slot,
            Paged {
                kind: PageKind::Color,
                size: [PAGE, PAGE * 2],
                format: PixelFormat::Rgba8,
                revisions: Vec::new(),
                pages,
                stamps: vec![self.stamp; 2],
                across: 1,
                seen: self.frame,
            },
        );
        Ok(())
    }

    /// Puts a correction's tables on the GPU: a gray page whose rows 0,
    /// 1 and 2 are the red, green and blue tables.
    fn table(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        table: &[[u8; 256]; 3],
    ) -> Result<(), GpuRenderError> {
        let slot = Slot::Table(table_key(table));
        if let Some(paged) = self.slots.get_mut(&slot) {
            paged.seen = self.frame;
            return Ok(());
        }
        let page = gpu.alloc_page(PageKind::Gray)?;
        let mut bytes = vec![0_u8; 3 * PAGE as usize];
        for (channel, row) in table.iter().enumerate() {
            bytes[channel * PAGE as usize..(channel + 1) * PAGE as usize].copy_from_slice(row);
        }
        self.sent += 1;
        gpu.write_page(
            PageKind::Gray,
            page,
            [0, 0],
            [PAGE, 3],
            &bytes,
            PAGE as usize,
        );
        self.slots.insert(
            slot,
            Paged {
                kind: PageKind::Gray,
                size: [PAGE, 3],
                format: PixelFormat::Gray8,
                revisions: Vec::new(),
                pages: vec![Some(page)],
                stamps: vec![0],
                across: 1,
                seen: self.frame,
            },
        );
        Ok(())
    }

    /// The word of `raster` in `slot`, placed at `offset`, over the canvas
    /// tile at `tile`.
    /// The stamps of the pages it reads go into `stamps`.
    fn word(
        &self,
        slot: Slot,
        offset: [i64; 2],
        tile: [i64; 2],
        stamps: &Cell<u64>,
    ) -> Option<[u32; 4]> {
        let (word, stamp) = self.slots.get(&slot)?.word(offset, tile)?;
        stamps.set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
        Some(word)
    }

    /// The words of `raster` in `slot`, placed at `offset`, seen through
    /// the camera `m` over the canvas tile at `tile` (see
    /// [`warped_words`]). The stamps of the pages they read go into
    /// `stamps`.
    fn warped(
        &self,
        slot: Slot,
        offset: [i64; 2],
        m: [f32; 6],
        tile: [i64; 2],
        shift: f32,
        stamps: &Cell<u64>,
    ) -> Option<Vec<[u32; 4]>> {
        let (words, stamp) = warped_words(self.slots.get(&slot)?, offset, m, tile, shift)?;
        stamps.set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
        Some(words)
    }

    /// The word of a mask that reads nothing anywhere: no pages.
    const NOTHING: [u32; 4] = [0, 0, NO_PAGE | (NO_PAGE << 16), NO_PAGE | (NO_PAGE << 16)];

    /// The words of the layers of `layers` that can show in the canvas
    /// tile at `tile`, bottom first, as `rows::picks` keeps them; `true`
    /// if any of them is not empty there.
    fn encode(
        &self,
        layers: &[Layer<'_>],
        depth: usize,
        path: u64,
        tile: [i64; 2],
        out: &mut Vec<[u32; 4]>,
        stamps: &Cell<u64>,
    ) -> bool {
        let mut base = true;
        let mut any = false;
        for (index, layer) in layers.iter().enumerate() {
            let style = layer.style;
            let place = member_path(path, index);
            if bakes(self.prefix, layer, depth, index) {
                let word = self.word(baked_slot(layer, place), [0, 0], tile, stamps);
                if !style.clip {
                    base = word.is_some();
                }
                any |= word.is_some();
                if let (Some(word), true) = (word, base) {
                    Self::record_baked(layer, word, out);
                }
                continue;
            }
            if let Source::Correction(Correction::Table(table)) = &layer.source {
                if style.visible {
                    any = true;
                    let page = self
                        .slots
                        .get(&Slot::Table(table_key(table)))
                        .and_then(|paged| paged.pages[0])
                        .map_or(NO_PAGE, |page| page.0);
                    let words = [[page, 0, 0, 0]];
                    self.record(layer, CORRECTION, 0, &words, tile, out, stamps);
                }
                continue;
            }
            if let Source::Correction(Correction::Pixel(filter)) = &layer.source {
                if style.visible {
                    let ramp = match filter.as_ref() {
                        crate::filters::Filter::Gradient { map } => self.ramp_page(map),
                        _ => NO_PAGE,
                    };
                    if let Some(words) = mixing(filter, ramp) {
                        any = true;
                        self.record(layer, MIXING, 0, &words, tile, out, stamps);
                    }
                }
                continue;
            }
            // What the layer reads here, `None` when it is empty here.
            let mut inner = Vec::new();
            let mut flags = 0;
            let source: Option<(u32, Vec<[u32; 4]>)> = match &layer.source {
                Source::Raster { raster, offset } if warp_used(layer).is_some() => {
                    // Seen through a camera (never with a stroke on it:
                    // that is baked).
                    let slot = layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels);
                    warp_used(layer)
                        .and_then(|m| self.warped(slot, *offset, m, tile, 0.5, stamps))
                        .map(|words| (RASTER, words))
                }
                Source::Raster { raster, offset } => {
                    let slot = layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels);
                    let own = self
                        .preview_word(layer.id, *offset, tile, stamps)
                        .or_else(|| self.filter_word(layer.id, *offset, tile, stamps))
                        .unwrap_or_else(|| self.word(slot, *offset, tile, stamps));
                    match layer.live.as_ref().and_then(|live| live.brush_view()) {
                        Some(view) => {
                            let live = &self.live_pages;
                            let read = |map: &HashMap<[i64; 2], (Page, u64)>| {
                                paged_word(*offset, tile, |x, y| LivePages::page(map, x, y)).map(
                                    |(word, stamp)| {
                                        stamps
                                            .set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
                                        word
                                    },
                                )
                            };
                            let coverage = read(&live.coverage);
                            let pixels = read(&live.pixels);
                            if coverage.is_none() {
                                // Where the stroke laid nothing the layer
                                // reads as it is, so a stroke starting or
                                // ending draws only the tiles it touches.
                                own.map(|word| (RASTER, vec![word]))
                            } else {
                                flags |= LIVE;
                                if live.shows_pixels {
                                    flags |= PIXELS;
                                }
                                let ink = match view.ink() {
                                    sue_brush::raster::kernel::Ink::Paint { color, opacity } => {
                                        let opacity = clean(opacity);
                                        floats([
                                            clean(color[0]) * opacity,
                                            clean(color[1]) * opacity,
                                            clean(color[2]) * opacity,
                                            opacity,
                                        ])
                                    }
                                    sue_brush::raster::kernel::Ink::Erase { opacity } => {
                                        flags |= ERASE;
                                        floats([0.0, 0.0, 0.0, clean(opacity)])
                                    }
                                };
                                Some((
                                    RASTER,
                                    vec![
                                        own.unwrap_or(Self::NOTHING),
                                        coverage.unwrap_or(Self::NOTHING),
                                        pixels.unwrap_or(Self::NOTHING),
                                        ink,
                                    ],
                                ))
                            }
                        }
                        None => own.map(|word| (RASTER, vec![word])),
                    }
                }
                Source::Paper(rgb) => Some((FLAT, vec![floats([rgb[0], rgb[1], rgb[2], 1.0])])),
                Source::Gradient(gradient) => {
                    let look = &gradient.look;
                    let page = self.ramp_page(&look.map);
                    let [from, to] = gradient.line;
                    Some((
                        GRADIENT,
                        vec![
                            [
                                page,
                                shape_code(look.shape),
                                edge_code(look.edge),
                                look.aspect.to_bits(),
                            ],
                            floats([from[0], from[1], to[0], to[1]]),
                        ],
                    ))
                }
                Source::Solid(rgba) => Some((FLAT, vec![floats(*rgba)])),
                Source::Group(members) => {
                    if style.visible
                        && self.encode(members, depth + 1, place, tile, &mut inner, stamps)
                    {
                        Some((GROUP_END, Vec::new()))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let shows = style.visible && source.is_some();
            if !style.clip {
                base = shows;
            }
            any |= source.is_some();
            if !shows || !base {
                continue;
            }
            let Some((kind, words)) = source else {
                continue;
            };
            if kind == GROUP_END {
                out.push([GROUP_BEGIN, 0, 0, 0]);
                out.extend(inner);
            }
            self.record(layer, kind, flags, &words, tile, out, stamps);
        }
        any
    }

    /// The pages of the colors of gradient `map` (see [`Self::ramp`]),
    /// the high bytes' in the low 16 bits.
    fn ramp_page(&self, map: &crate::gradient_map::GradientMap) -> u32 {
        let pages = self
            .slots
            .get(&Slot::Ramp(ramp_key(map)))
            .map(|paged| paged.pages.clone())
            .unwrap_or_default();
        let page = |at: usize| {
            pages
                .get(at)
                .copied()
                .flatten()
                .map_or(NO_PAGE, |page| page.0)
        };
        page(0) | (page(1) << 16)
    }

    /// A baked layer's record: its pages, read from the canvas's own
    /// squares, laid with its opacity, clipping and blending only.
    fn record_baked(layer: &Layer<'_>, word: [u32; 4], out: &mut Vec<[u32; 4]>) {
        let style = layer.style;
        let flags = Self::clipping(layer);
        out.push([
            RASTER | (mode_code(style.blend) << 8) | (flags << 16),
            layer.effects.laid_opacity(style.opacity).to_bits(),
            0,
            0,
        ]);
        out.push(word);
    }

    // Baked and live pages use the same post-mask compositing rules.
    fn clipping(layer: &Layer<'_>) -> u32 {
        if layer.shade {
            SHADE
        } else if layer.style.clip {
            CLIP
        } else {
            0
        }
    }

    /// One layer's record (see `gpu.wgsl`): its first word with `flags`
    /// added, then its source `words`, then the rest.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one record, all needed where it is written"
    )]
    fn record(
        &self,
        layer: &Layer<'_>,
        kind: u32,
        flags: u32,
        words: &[[u32; 4]],
        tile: [i64; 2],
        out: &mut Vec<[u32; 4]>,
        stamps: &Cell<u64>,
    ) {
        let style = layer.style;
        let mut flags = flags | Self::clipping(layer);
        if layer.mask.is_some() {
            flags |= MASK;
        }
        if layer.tint.is_some() {
            flags |= TINT;
        }
        let effects = &layer.effects;
        if !effects.is_plain() {
            flags |= EFFECT;
        }
        let warp = warp_used(layer);
        if warp.is_some() {
            flags |= WARP;
        }
        out.push([
            kind | (mode_code(style.blend) << 8) | (flags << 16),
            effects.laid_opacity(style.opacity).to_bits(),
            layer.outer.len() as u32,
            0,
        ]);
        if let Some(m) = warp {
            out.push(floats([m[0], m[1], m[2], m[3]]));
            out.push(floats([m[4], m[5], 0.0, 0.0]));
        }
        out.extend_from_slice(words);
        if let Some(mask) = layer.mask {
            let slot = layer
                .id
                .map_or_else(|| Slot::Content(content(mask)), Slot::Mask);
            match warp {
                // Through the camera, to the nearest pixel.
                Some(m) => out.extend(
                    self.warped(slot, layer.mask_offset, m, tile, 0.0, stamps)
                        .unwrap_or_else(|| vec![WARPED_NOTHING]),
                ),
                None => out.push(
                    self.word(slot, layer.mask_offset, tile, stamps)
                        .unwrap_or(Self::NOTHING),
                ),
            }
        }
        for (mask, at) in &layer.outer {
            out.push(
                self.word(Slot::Content(content(mask)), *at, tile, stamps)
                    .unwrap_or(Self::NOTHING),
            );
        }
        if let Some((color, amount)) = layer.tint {
            out.push(floats([color[0], color[1], color[2], amount]));
        }
        if flags & EFFECT != 0 {
            let color = effects.color.unwrap_or_default();
            let sub = effects.sub_color.unwrap_or_default();
            let mut bits = 0;
            if effects.color.is_some() {
                bits |= 1;
            }
            if effects.sub_color.is_some() {
                bits |= 2;
            }
            if effects.expression <= 2 {
                bits |= u32::from(effects.expression) << 2;
            }
            if effects.mono[0] {
                bits |= 16;
            }
            if effects.mono[1] {
                bits |= 32;
            }
            out.push([
                color[0].to_bits(),
                color[1].to_bits(),
                color[2].to_bits(),
                bits,
            ]);
            out.push([
                sub[0].to_bits(),
                sub[1].to_bits(),
                sub[2].to_bits(),
                effects.threshold.to_bits(),
            ]);
        }
    }
}

/// A value held to 0 to 1, 0 when it is not a number (as `paint_row`
/// cleans its ink).
fn clean(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn floats(values: [f32; 4]) -> [u32; 4] {
    values.map(f32::to_bits)
}

fn table_key(table: &[[u8; 256]; 3]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    table.hash(&mut hasher);
    hasher.finish()
}

// Exercise the GPU page cache inputs without requiring a graphics device.
#[test]
fn animated_pins_invalidate_baked_pages_without_a_raster_change() {
    let raster = RasterTile2D::from_bytes(
        4,
        1,
        PixelFormat::Rgba8,
        vec![243, 70, 20, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    )
    .unwrap();
    let mut layer = Layer::new(
        Source::Raster {
            raster: std::borrow::Cow::Borrowed(&raster),
            offset: [0, 0],
        },
        picture::LayerStyle::default(),
    );
    layer.warp = Some([1., 0., 0., 1., 0., 0.]);
    let mut pose = |x: u32| {
        let pin = crate::warp::Pin::at([0.5, 0.5]).dragged([x as f32 + 0.5, 0.5]);
        layer.bend = super::PinWarp::new([4, 1], vec![pin]);
        assert!(bake_reason(&layer, 0).is_some());
        let mut settings = std::collections::hash_map::DefaultHasher::new();
        bake_settings(&layer, &mut settings);
        let page = bake_page(&layer, [0, 0, 4, 1]).unwrap();
        let offset = 4 * x as usize;
        assert_eq!(&page[offset..offset + 4], [243, 70, 20, 255]);
        settings.finish()
    };
    let first = pose(1);
    assert_ne!(first, pose(2));
    assert_eq!(first, pose(1));
}
