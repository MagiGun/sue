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
//! What the GPU does not do yet (gradient and material layers, layers
//! seen through a camera, a stroke being painted, corrections that mix
//! channels, effects that look at neighbors, float pixels) makes
//! [`GpuCompositor::render`] answer [`GpuRenderError::Unsupported`], and
//! the caller draws with the CPU.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use sue_core::pixels::TILE_SIZE;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::{BlendMode, picture};
use sue_platform::{CanvasGpu, CanvasGpuError, PAGE, Page, PageKind, Tile};

use super::gather::{Correction, Layer, Source, gather_view};
use super::{FrameView, RenderOptions};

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

const CLIP: u32 = 1;
const MASK: u32 = 4;
const TINT: u32 = 8;
const EFFECT: u32 = 16;

const NO_PAGE: u32 = 0xffff;

/// Why the GPU did not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuRenderError {
    /// The picture uses something only the CPU draws (which).
    Unsupported(&'static str),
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
}

/// A raster on the GPU: a page for each of its 256 pixel tiles that has
/// anything in it.
struct Paged {
    kind: PageKind,
    size: [u32; 2],
    format: PixelFormat,
    revisions: Vec<u64>,
    pages: Vec<Option<Page>>,
    across: u32,
    seen: u64,
}

impl Paged {
    /// The page of tile `(x, y)`, if it is one of the raster's and holds
    /// anything.
    fn page(&self, x: i64, y: i64) -> u32 {
        let down = self.size[1].div_ceil(PAGE);
        if x < 0 || y < 0 || x >= i64::from(self.across) || y >= i64::from(down) {
            return NO_PAGE;
        }
        self.pages[(y as u32 * self.across + x as u32) as usize].map_or(NO_PAGE, |page| page.0)
    }

    /// The word that reads this raster, placed at `offset`, over the
    /// canvas tile whose top left is `tile`: the canvas pixel of the top
    /// left of the first of the 2 by 2 pages around the tile, and those
    /// pages. `None` when none of them holds anything.
    fn word(&self, offset: [i64; 2], tile: [i64; 2]) -> Option<[u32; 4]> {
        let size = i64::from(PAGE);
        let k = [
            (tile[0] - offset[0]).div_euclid(size),
            (tile[1] - offset[1]).div_euclid(size),
        ];
        let pages = [
            self.page(k[0], k[1]),
            self.page(k[0] + 1, k[1]),
            self.page(k[0], k[1] + 1),
            self.page(k[0] + 1, k[1] + 1),
        ];
        if pages.iter().all(|page| *page == NO_PAGE) {
            return None;
        }
        let origin = [offset[0] + k[0] * size, offset[1] + k[1] * size];
        Some([
            origin[0] as i32 as u32,
            origin[1] as i32 as u32,
            pages[0] | (pages[1] << 16),
            pages[2] | (pages[3] << 16),
        ])
    }
}

/// Compositing a picture on a [`CanvasGpu`] (see the module), into a
/// canvas of its own.
pub struct GpuCompositor {
    canvas: u64,
    slots: HashMap<Slot, Paged>,
    frame: u64,
}

impl std::fmt::Debug for GpuCompositor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCompositor")
            .field("rasters", &self.slots.len())
            .finish_non_exhaustive()
    }
}

/// Whether the GPU draws every layer of `layers` that can show, `depth`
/// folders deep.
fn supported(layers: &[Layer<'_>], depth: usize) -> Result<(), GpuRenderError> {
    for layer in layers {
        if !layer.style.visible {
            continue;
        }
        let effects = &layer.effects;
        let unsupported = match &layer.source {
            Source::Gradient(_) => Some("gradient layers"),
            Source::Material { .. } => Some("material layers"),
            Source::Correction(Correction::Pixel(_)) => Some("corrections that mix channels"),
            Source::Raster { raster, .. } if raster.format() == PixelFormat::RgbaF32 => {
                Some("float pixels")
            }
            Source::Group(members) => {
                if depth + 1 >= DEPTH {
                    Some("folders nested this deep")
                } else {
                    supported(members, depth + 1)
                        .err()
                        .map(|error| match error {
                            GpuRenderError::Unsupported(what) => what,
                            GpuRenderError::Gpu(_) => "this",
                        })
                }
            }
            _ => None,
        }
        .or_else(|| layer.warp.map(|_| "layers seen through a camera"))
        .or_else(|| layer.live.as_ref().map(|_| "a stroke being painted"))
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
        });
        if let Some(what) = unsupported {
            return Err(GpuRenderError::Unsupported(what));
        }
    }
    Ok(())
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
            slots: HashMap::new(),
            frame: 0,
        }
    }

    /// The canvas it draws into.
    #[must_use]
    pub fn canvas(&self) -> u64 {
        self.canvas
    }

    /// Composites `rect` of `picture` (as [`render_view`](super::render_view)
    /// does, straight RGBA) into its canvas on `gpu`, which is made the
    /// picture's size; the rest of the canvas stays as it was.
    ///
    /// # Errors
    /// [`GpuRenderError::Unsupported`] when the picture uses something
    /// only the CPU draws, before anything is sent; a GPU failure as it
    /// comes.
    pub fn render(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        arena: &Arena,
        picture: EntityId,
        rect: [u32; 4],
        options: RenderOptions,
        view: Option<&FrameView>,
    ) -> Result<(), GpuRenderError> {
        let Some(size) = arena.get_by_id(picture).ok().and_then(picture::size) else {
            return Ok(());
        };
        let layers = gather_view(arena, picture, options, view);
        supported(&layers, 0)?;
        gpu.program(PROGRAM_KEY, PROGRAM)?;
        gpu.canvas(self.canvas, size)?;
        self.frame += 1;
        self.sync(gpu, &layers)?;
        let [x0, y0, x1, y1] = [
            rect[0].min(size[0]),
            rect[1].min(size[1]),
            rect[2].min(size[0]),
            rect[3].min(size[1]),
        ];
        let mut lists = Vec::new();
        for ty in y0 / PAGE..y1.div_ceil(PAGE) {
            for tx in x0 / PAGE..x1.div_ceil(PAGE) {
                let tile = [i64::from(tx * PAGE), i64::from(ty * PAGE)];
                let mut words = Vec::new();
                self.encode(&layers, tile, &mut words);
                let rect = [
                    (tx * PAGE).max(x0),
                    (ty * PAGE).max(y0),
                    ((tx + 1) * PAGE).min(x1),
                    ((ty + 1) * PAGE).min(y1),
                ];
                lists.push((rect, words));
            }
        }
        let tiles: Vec<Tile<'_>> = lists
            .iter()
            .filter(|(rect, _)| rect[0] < rect[2] && rect[1] < rect[3])
            .map(|(rect, words)| Tile { rect: *rect, words })
            .collect();
        gpu.run(PROGRAM_KEY, self.canvas, &tiles)?;
        self.sweep(gpu);
        Ok(())
    }

    /// Gives every page back.
    pub fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        for (_, paged) in self.slots.drain() {
            for page in paged.pages.into_iter().flatten() {
                gpu.free_page(paged.kind, page);
            }
        }
    }

    /// Frees the pages of rasters this frame did not use.
    fn sweep(&mut self, gpu: &mut dyn CanvasGpu) {
        let frame = self.frame;
        self.slots.retain(|_, paged| {
            if paged.seen == frame {
                return true;
            }
            for page in paged.pages.drain(..).flatten() {
                gpu.free_page(paged.kind, page);
            }
            false
        });
    }

    /// Puts what the visible `layers` read on the GPU.
    fn sync(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        layers: &[Layer<'_>],
    ) -> Result<(), GpuRenderError> {
        for layer in layers {
            if !layer.style.visible {
                continue;
            }
            match &layer.source {
                Source::Raster { raster, .. } => {
                    let slot = layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels);
                    self.raster(gpu, slot, raster, PageKind::Color)?;
                }
                Source::Correction(Correction::Table(table)) => self.table(gpu, table)?,
                Source::Group(members) => self.sync(gpu, members)?,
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
        let size = [raster.width(), raster.height()];
        let across = size[0].div_ceil(PAGE);
        let count = (across * size[1].div_ceil(PAGE)) as usize;
        let paged = self.slots.entry(slot).or_insert_with(|| Paged {
            kind,
            size,
            format: raster.format(),
            revisions: Vec::new(),
            pages: vec![None; count],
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
                across: 1,
                seen: self.frame,
            },
        );
        Ok(())
    }

    /// The word of `raster` in `slot`, placed at `offset`, over the canvas
    /// tile at `tile`.
    fn word(&self, slot: Slot, offset: [i64; 2], tile: [i64; 2]) -> Option<[u32; 4]> {
        self.slots.get(&slot)?.word(offset, tile)
    }

    /// The word of a mask that reads nothing anywhere: no pages.
    const NOTHING: [u32; 4] = [0, 0, NO_PAGE | (NO_PAGE << 16), NO_PAGE | (NO_PAGE << 16)];

    /// The words of the layers of `layers` that can show in the canvas
    /// tile at `tile`, bottom first, as `rows::picks` keeps them; `true`
    /// if any of them is not empty there.
    fn encode(&self, layers: &[Layer<'_>], tile: [i64; 2], out: &mut Vec<[u32; 4]>) -> bool {
        let mut base = true;
        let mut any = false;
        for layer in layers {
            let style = layer.style;
            if let Source::Correction(Correction::Table(table)) = &layer.source {
                if style.visible {
                    any = true;
                    let page = self
                        .slots
                        .get(&Slot::Table(table_key(table)))
                        .and_then(|paged| paged.pages[0])
                        .map_or(NO_PAGE, |page| page.0);
                    self.record(layer, CORRECTION, Some([page, 0, 0, 0]), tile, out);
                }
                continue;
            }
            // What the layer reads here, `None` when it is empty here.
            let mut inner = Vec::new();
            let source = match &layer.source {
                Source::Raster { raster, offset } => {
                    let slot = layer
                        .id
                        .map_or_else(|| Slot::Content(content(raster)), Slot::Pixels);
                    self.word(slot, *offset, tile)
                        .map(|word| (RASTER, Some(word)))
                }
                Source::Paper(rgb) => Some((FLAT, Some(floats([rgb[0], rgb[1], rgb[2], 1.0])))),
                Source::Solid(rgba) => Some((FLAT, Some(floats(*rgba)))),
                Source::Group(members) => {
                    if style.visible && self.encode(members, tile, &mut inner) {
                        Some((GROUP_END, None))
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
            let Some((kind, word)) = source else {
                continue;
            };
            if kind == GROUP_END {
                out.push([GROUP_BEGIN, 0, 0, 0]);
                out.extend(inner);
            }
            self.record(layer, kind, word, tile, out);
        }
        any
    }

    /// One layer's record (see `gpu.wgsl`).
    fn record(
        &self,
        layer: &Layer<'_>,
        kind: u32,
        source: Option<[u32; 4]>,
        tile: [i64; 2],
        out: &mut Vec<[u32; 4]>,
    ) {
        let style = layer.style;
        let mut flags = 0;
        if style.clip {
            flags |= CLIP;
        }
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
        out.push([
            kind | (mode_code(style.blend) << 8) | (flags << 16),
            effects.laid_opacity(style.opacity).to_bits(),
            layer.outer.len() as u32,
            0,
        ]);
        out.extend(source);
        if let Some(mask) = layer.mask {
            let slot = layer
                .id
                .map_or_else(|| Slot::Content(content(mask)), Slot::Mask);
            out.push(
                self.word(slot, layer.mask_offset, tile)
                    .unwrap_or(Self::NOTHING),
            );
        }
        for (mask, at) in &layer.outer {
            out.push(
                self.word(Slot::Content(content(mask)), *at, tile)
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

fn floats(values: [f32; 4]) -> [u32; 4] {
    values.map(f32::to_bits)
}

fn table_key(table: &[[u8; 256]; 3]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    table.hash(&mut hasher);
    hasher.finish()
}
