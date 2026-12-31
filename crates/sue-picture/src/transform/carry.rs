//! A part of a layer on its way: taken off it, shown elsewhere on it and
//! kept there, or put back. What it costs follows what is moved and not
//! the size of the canvas, and what is large can be worked out on another
//! thread while the layer stays as it is.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use sue_core::pixels::{TILE_SIZE, in_bands_on};
use sue_core::txn::RasterPatch;
use sue_core::{PixelFormat, RasterTile2D};

use super::Interpolation;
use super::lay::{Placement, Source, lay};
use super::lift::{Shape, crossing, ink, split};
use crate::depth::{Depth, Region, Samples};

/// `[x0, y0, x1, y1]`, the last two just past the end.
pub type Rect = [u32; 4];

/// A result of more pixels than this is made apart and then put in the
/// layer's place, not written into it.
const APART: u64 = 8 << 20;

/// The tiles of a layer of `size` that `rect` meets.
pub(crate) fn blocks(rect: Rect, size: [u32; 2]) -> impl Iterator<Item = Rect> {
    let [x0, y0, x1, y1] = [
        rect[0] / TILE_SIZE,
        rect[1] / TILE_SIZE,
        rect[2].min(size[0]).div_ceil(TILE_SIZE),
        rect[3].min(size[1]).div_ceil(TILE_SIZE),
    ];
    let any = rect[0] < rect[2] && rect[1] < rect[3];
    (y0..if any { y1 } else { y0 }).flat_map(move |row| {
        (x0..x1).map(move |column| block_at([column * TILE_SIZE, row * TILE_SIZE], size))
    })
}

/// The tile that starts at `at`.
fn block_at([x, y]: [u32; 2], size: [u32; 2]) -> Rect {
    [
        x,
        y,
        (x + TILE_SIZE).min(size[0]),
        (y + TILE_SIZE).min(size[1]),
    ]
}

fn area([x0, y0, x1, y1]: Rect) -> u64 {
    u64::from(x1 - x0) * u64::from(y1 - y0)
}

/// `rect` as `[x, y, width, height]`.
fn sides([x0, y0, x1, y1]: Rect) -> [u32; 4] {
    [x0, y0, x1 - x0, y1 - y0]
}

/// The pixels being moved.
#[derive(Clone, Debug)]
enum Piece {
    /// A part of the layer as it was, read where it lies.
    Layer(RasterTile2D, Rect),
    /// A copy, with the feathered edge of a selection or of 16 bits a
    /// channel.
    Cut(Arc<Samples>, [u32; 2]),
}

impl Piece {
    fn source<S: Region>(&self) -> Option<Source<'_, S>> {
        match self {
            Self::Layer(raster, rect) => match S::read(raster)? {
                Cow::Borrowed(pixels) => {
                    Source::part(pixels, [raster.width(), raster.height()], *rect)
                }
                Cow::Owned(_) => None,
            },
            Self::Cut(samples, size) => S::held(samples).map(|pixels| Source::new(pixels, *size)),
        }
    }
}

/// How the layer as it was is kept.
#[derive(Clone, Debug)]
enum Before {
    /// All of it: what it held is moved away as a whole, so an empty one
    /// takes its place.
    Whole(RasterTile2D),
    /// The tiles written since, by their corner.
    Tiles(BTreeMap<[u32; 2], RasterTile2D>),
}

/// Where the piece now lies on the layer.
#[derive(Clone, Debug)]
enum Laid {
    /// In these tiles of the layer itself.
    Here(Vec<Rect>),
    /// On a layer made apart, in the place of this one.
    Apart { bare: RasterTile2D, reach: Rect },
}

/// A part of a layer being moved.
#[derive(Clone, Debug)]
pub struct Carried {
    size: [u32; 2],
    rect: Rect,
    deep: bool,
    piece: Piece,
    /// What stays of the pixels under `rect`; nothing when `None`.
    rest: Option<Samples>,
    before: Before,
    /// `true` while the layer still has the piece where it was.
    original: bool,
    laid: Option<Laid>,
}

/// What a layer becomes once a transform is kept.
#[derive(Debug)]
pub enum Kept {
    /// These patches turn the layer as it was into what it is now.
    Patches(Vec<RasterPatch>),
    /// Most of it changed: this is the layer as it was.
    Before(RasterTile2D),
}

/// Runs `$work::<S>` at the depth of a layer.
macro_rules! at {
    ($deep:expr, $this:ident.$work:ident($($argument:expr),*)) => {
        if $deep {
            $this.$work::<u16>($($argument),*)
        } else {
            $this.$work::<u8>($($argument),*)
        }
    };
}

impl Carried {
    /// Takes up the part of `raster` (straight RGBA) under `shape`, or all
    /// that is drawn on it. The layer stays as it is until [`Self::bare`].
    /// `None` when there is nothing to move.
    #[must_use]
    pub fn lift(raster: &RasterTile2D, shape: Option<Shape<'_>>) -> Option<Self> {
        if raster.format() != PixelFormat::Rgba8 {
            return None;
        }
        let size = [raster.width(), raster.height()];
        let rect = ink(raster, shape)?;
        let deep = raster.is_deep();
        // Most of the layer: nothing is copied.
        let whole = shape.is_none() && !deep && area(rect) * 4 >= area([0, 0, size[0], size[1]]);
        let (piece, rest) = if whole {
            (Piece::Layer(raster.clone(), rect), None)
        } else {
            let (piece, rest) = if deep {
                let (piece, rest) = split::<u16>(raster, rect, shape)?;
                (Samples::Deep(piece), rest.map(Samples::Deep))
            } else {
                let (piece, rest) = split::<u8>(raster, rect, shape)?;
                (Samples::Bytes(piece), rest.map(Samples::Bytes))
            };
            let cut = [rect[2] - rect[0], rect[3] - rect[1]];
            (Piece::Cut(Arc::new(piece), cut), rest)
        };
        let before = if whole {
            Before::Whole(raster.clone())
        } else {
            Before::Tiles(BTreeMap::new())
        };
        Some(Self {
            size,
            rect,
            deep,
            piece,
            rest,
            before,
            original: true,
            laid: None,
        })
    }

    /// Where the piece was, in the layer's pixels.
    #[must_use]
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The size of the layer.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Runs `work` on the piece's pixels, whichever depth they are of.
    pub fn with_piece<R>(&self, work: impl PieceWork<R>) -> Option<R> {
        if self.deep {
            self.piece.source::<u16>().map(|piece| work.run(piece))
        } else {
            self.piece.source::<u8>().map(|piece| work.run(piece))
        }
    }

    /// Whether the layer is as it was before anything moved.
    #[must_use]
    pub fn is_untouched(&self) -> bool {
        self.original && self.laid.is_none()
    }

    /// Whether the piece lies on the layer.
    #[must_use]
    pub fn is_laid(&self) -> bool {
        self.laid.is_some()
    }

    /// Leaves on the layer only what stays of it: with `original` all of
    /// it, else all but the piece. The rectangles that changed.
    pub fn bare(&mut self, raster: &mut RasterTile2D, original: bool) -> Vec<Rect> {
        let mut changed = Vec::new();
        match self.laid.take() {
            None => {}
            Some(Laid::Apart { bare, reach }) => {
                *raster = bare;
                changed.push(reach);
            }
            Some(Laid::Here(tiles)) => {
                changed.extend(tiles.iter().copied().reduce(super::lift::around));
                for tile in tiles {
                    at!(self.deep, self.write_bare(raster, tile, self.original));
                    if let Before::Tiles(kept) = &mut self.before
                        && (self.original || area(crossing(tile, self.rect)) == 0)
                    {
                        // As it was again: nothing to remember.
                        kept.remove(&[tile[0], tile[1]]);
                    }
                }
            }
        }
        if self.original != original {
            if let Before::Whole(before) = &self.before {
                *raster = if original {
                    before.clone()
                } else {
                    empty(self.size, self.deep).unwrap_or_else(|| before.clone())
                };
            } else {
                for tile in blocks(self.rect, self.size) {
                    self.remember(raster, tile);
                    at!(self.deep, self.write_bare(raster, tile, original));
                }
            }
            self.original = original;
            changed.push(self.rect);
        }
        changed
    }

    /// Keeps `tile` as the layer has it, unless it was kept before.
    fn remember(&mut self, raster: &RasterTile2D, tile: Rect) {
        if let Before::Tiles(kept) = &mut self.before {
            let at = [tile[0], tile[1]];
            if !kept.contains_key(&at)
                && let Some(cut) = raster.cut(sides(tile))
            {
                kept.insert(at, cut);
            }
        }
    }

    /// Writes what stays of `tile`.
    fn write_bare<S: Region>(&self, raster: &mut RasterTile2D, tile: Rect, original: bool) {
        let Before::Tiles(kept) = &self.before else {
            return;
        };
        let Some(before) = kept.get(&[tile[0], tile[1]]).and_then(S::read) else {
            return;
        };
        let hole = crossing(tile, self.rect);
        if original || area(hole) == 0 {
            S::write_in(raster, tile, &before);
            return;
        }
        let mut pixels = before.into_owned();
        let rest = self.rest.as_ref().and_then(S::held);
        let across = (hole[2] - hole[0]) as usize * 4;
        let (wide, broad) = (tile[2] - tile[0], self.rect[2] - self.rect[0]);
        for y in hole[1]..hole[3] {
            let to = ((y - tile[1]) * wide + hole[0] - tile[0]) as usize * 4;
            let to = &mut pixels[to..to + across];
            let from = (y - self.rect[1]) as usize * broad as usize;
            let from = (from + (hole[0] - self.rect[0]) as usize) * 4;
            match rest {
                Some(rest) => to.copy_from_slice(&rest[from..from + across]),
                None => to.fill(S::ZERO),
            }
        }
        S::write_in(raster, tile, &pixels);
    }

    /// The work of laying the piece on the layer as `placement` says, over
    /// what [`Self::bare`] left of it.
    #[must_use]
    pub fn render(
        &self,
        raster: &RasterTile2D,
        placement: Placement,
        interpolation: Interpolation,
    ) -> Render {
        let reach = placement.reach(self.size).unwrap_or_default();
        let whole = matches!(self.before, Before::Whole(_));
        Render {
            base: raster.clone(),
            origin: [0; 2],
            size: self.size,
            reach,
            piece: self.piece.clone(),
            placement,
            interpolation,
            apart: whole || area(reach) > APART,
            clear: whole && !self.original,
        }
    }

    /// Puts a [`Render`]'s result on the layer, which must be bare since
    /// it was asked for. The rectangle that changed.
    pub fn put(&mut self, raster: &mut RasterTile2D, made: Rendered) -> Option<Rect> {
        match made {
            Rendered::Apart {
                raster: made,
                reach,
            } => {
                let bare = std::mem::replace(raster, made);
                self.laid = Some(Laid::Apart { bare, reach });
                Some(reach)
            }
            Rendered::Tiles(made) => {
                let mut tiles = Vec::with_capacity(made.len());
                for (tile, pixels) in made {
                    self.remember(raster, tile);
                    match &pixels {
                        Samples::Bytes(pixels) => u8::write_in(raster, tile, pixels),
                        Samples::Deep(pixels) => u16::write_in(raster, tile, pixels),
                    };
                    tiles.push(tile);
                }
                let round = tiles.iter().copied().reduce(super::lift::around);
                self.laid = Some(Laid::Here(tiles));
                round
            }
        }
    }

    /// Ends it with the piece where it lies on `raster`: how the layer got
    /// there from what it was, or `None` when it is the same.
    #[must_use]
    pub fn keep(self, raster: &RasterTile2D) -> Option<Kept> {
        let size = self.size;
        let all = [0, 0, size[0], size[1]];
        let most = |tiles: usize| tiles * 4 >= blocks(all, size).count().max(8);
        let patches = |tiles: Vec<Rect>, before: &dyn Fn(Rect) -> Option<RasterTile2D>| {
            let patches: Vec<RasterPatch> = tiles
                .into_iter()
                .filter_map(|tile| RasterPatch::capture_cut(raster, sides(tile), &before(tile)?))
                .filter(|patch| !patch.is_same())
                .collect();
            (!patches.is_empty()).then_some(Kept::Patches(patches))
        };
        match self.before {
            Before::Whole(before) => {
                let tiles: Vec<Rect> = blocks(all, size)
                    .filter(|tile| !(before.is_blank_over(*tile) && raster.is_blank_over(*tile)))
                    .collect();
                if most(tiles.len()) {
                    return Some(Kept::Before(before));
                }
                patches(tiles, &|tile| before.cut(sides(tile)))
            }
            Before::Tiles(kept) => {
                let mut tiles: Vec<Rect> = kept.keys().map(|at| block_at(*at, size)).collect();
                let Some(Laid::Apart { mut bare, reach }) = self.laid else {
                    return patches(tiles, &|tile| kept.get(&[tile[0], tile[1]]).cloned());
                };
                tiles.extend(
                    blocks(reach, size).filter(|tile| !kept.contains_key(&[tile[0], tile[1]])),
                );
                if most(tiles.len()) {
                    for (at, tile) in &kept {
                        let there = block_at(*at, size);
                        if self.deep {
                            u16::write_in(&mut bare, there, &u16::read(tile)?);
                        } else {
                            u8::write_in(&mut bare, there, &u8::read(tile)?);
                        }
                    }
                    return Some(Kept::Before(bare));
                }
                patches(tiles, &|tile| {
                    let kept = kept.get(&[tile[0], tile[1]]).cloned();
                    kept.or_else(|| bare.cut(sides(tile)))
                })
            }
        }
    }
}

/// Something done with the pixels being moved, whichever depth they are of.
pub trait PieceWork<R> {
    /// Does it.
    fn run<S: Depth>(self, piece: Source<'_, S>) -> R;
}

/// A layer of `size` with nothing on it.
fn empty(size: [u32; 2], deep: bool) -> Option<RasterTile2D> {
    let mut raster = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).ok()?;
    raster.set_deep(deep);
    Some(raster)
}

/// Laying a piece on a layer, as work any thread can do.
#[derive(Clone, Debug)]
pub struct Render {
    /// The layer without the piece.
    base: RasterTile2D,
    /// Where the result starts in the layer's pixels, and its size.
    origin: [i64; 2],
    size: [u32; 2],
    /// The part of the result the piece can reach.
    reach: Rect,
    piece: Piece,
    /// In the result's pixels.
    placement: Placement,
    interpolation: Interpolation,
    /// The result is a layer of its own.
    apart: bool,
    /// The layer without the piece is empty.
    clear: bool,
}

/// What a [`Render`] made.
#[derive(Debug)]
pub enum Rendered {
    /// The tiles the piece reached.
    Tiles(Vec<(Rect, Samples)>),
    /// A layer of its own, and the part of it the piece can have reached.
    Apart {
        /// The layer.
        raster: RasterTile2D,
        /// The part.
        reach: Rect,
    },
}

impl Render {
    /// The same on a layer that starts at `origin`, in this one's pixels,
    /// and is `size` wide and tall: one that grows with what leaves it.
    #[must_use]
    pub fn grown(mut self, origin: [i64; 2], size: [u32; 2]) -> Self {
        let by = origin.map(|v| -(v as f32));
        self.placement = self.placement.moved(by);
        self.reach = self.placement.reach(size).unwrap_or_default();
        (self.origin, self.size, self.apart) = (origin, size, true);
        self
    }

    /// Roughly how many pixels it takes.
    #[must_use]
    pub fn cost(&self) -> u64 {
        let copied = self.apart && !self.clear;
        area(self.reach)
            + if copied {
                area([0, 0, self.size[0], self.size[1]])
            } else {
                0
            }
    }

    /// Does it on `threads` threads. `None` when `stop` says so, or there
    /// is no memory for it.
    #[must_use]
    pub fn run(&self, threads: usize, stop: &(dyn Fn() -> bool + Sync)) -> Option<Rendered> {
        if self.base.is_deep() {
            self.at::<u16>(threads, stop)
        } else {
            self.at::<u8>(threads, stop)
        }
    }

    fn at<S: Region>(&self, threads: usize, stop: &(dyn Fn() -> bool + Sync)) -> Option<Rendered> {
        let whole = [0, 0, self.size[0], self.size[1]];
        let same = self.origin == [0; 2] && self.size == [self.base.width(), self.base.height()];
        let mut apart = if !self.apart {
            None
        } else if same {
            Some(self.base.clone())
        } else {
            Some(empty(self.size, self.base.is_deep())?)
        };
        let piece = self.piece.source::<S>()?;
        // A layer that grows has everything on it to take along.
        let tiles: Vec<Rect> = blocks(if same { self.reach } else { whole }, self.size).collect();
        let mut made = Vec::new();
        for tiles in tiles.chunks(threads.max(1) * 4) {
            if stop() {
                return None;
            }
            let mut done: Vec<Option<Vec<S>>> = vec![None; tiles.len()];
            in_bands_on(threads, &mut done, 1, |at, done| {
                done[0] = self.tile(tiles[at], same, &piece);
            });
            for (tile, pixels) in tiles.iter().zip(done) {
                let Some(pixels) = pixels else {
                    continue;
                };
                match &mut apart {
                    Some(raster) => {
                        S::write_in(raster, *tile, &pixels);
                    }
                    None => made.push((*tile, S::samples(pixels))),
                }
            }
        }
        Some(match apart {
            Some(raster) => Rendered::Apart {
                raster,
                reach: if same { self.reach } else { whole },
            },
            None => Rendered::Tiles(made),
        })
    }

    /// The pixels of `tile` of the result, or `None` when they are those
    /// the layer starts with.
    fn tile<S: Region>(&self, tile: Rect, same: bool, piece: &Source<'_, S>) -> Option<Vec<S>> {
        let (mut pixels, taken) = if same {
            (S::read_in(&self.base, tile)?, false)
        } else {
            self.moved_base(tile)
        };
        let laid = lay(
            &mut pixels,
            tile,
            piece,
            &self.placement,
            self.interpolation,
        );
        (laid || taken).then_some(pixels)
    }

    /// What lies in `tile` of a result that starts elsewhere than the
    /// layer, and whether anything does.
    fn moved_base<S: Region>(&self, tile: Rect) -> (Vec<S>, bool) {
        let mut pixels = vec![S::ZERO; area(tile) as usize * 4];
        let held = [self.base.width(), self.base.height()];
        let there = [0, 1, 2, 3].map(|i| {
            (i64::from(tile[i]) + self.origin[i % 2]).clamp(0, i64::from(held[i % 2])) as u32
        });
        if there[0] >= there[2] || there[1] >= there[3] || self.base.is_blank_over(there) {
            return (pixels, false);
        }
        let Some(from) = S::read_in(&self.base, there) else {
            return (pixels, false);
        };
        let across = (there[2] - there[0]) as usize * 4;
        let wide = (tile[2] - tile[0]) as usize * 4;
        let left = (i64::from(there[0]) - self.origin[0] - i64::from(tile[0])) as usize * 4;
        let top = (i64::from(there[1]) - self.origin[1] - i64::from(tile[1])) as usize;
        for (row, line) in from.chunks(across).enumerate() {
            let at = (top + row) * wide + left;
            pixels[at..at + across].copy_from_slice(line);
        }
        (pixels, true)
    }
}

#[cfg(test)]
mod tests {
    use sue_core::txn::RasterEdit;
    use sue_core::{Arena, EntityId, ReversibleTransaction};

    use super::super::rotated;
    use super::*;
    use crate::doc::{NewPicture, add_layer_pixels, create, raster, raster_mut};
    use crate::select::{Op, Selection};

    const SIZE: [u32; 2] = [700, 560];

    /// A layer drawn on inside `ink` alone.
    fn layer(ink: Rect, deep: bool) -> (Arena, EntityId) {
        let mut arena = Arena::new();
        let (mut edit, picture) = create(&NewPicture {
            name: "Carried".to_owned(),
            width: SIZE[0],
            height: SIZE[1],
            deep,
            ..NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let mut pixels = RasterTile2D::blank(SIZE[0], SIZE[1], PixelFormat::Rgba8).unwrap();
        pixels.set_deep(deep);
        let drawn: Vec<u16> = (0..area(ink) as u32 * 4)
            .map(|i| match (i.wrapping_mul(2_654_435_761) >> 9) as u16 {
                // Whole levels on 8 bits, any at all on 16.
                value if deep => value,
                value => (value >> 8) * 257,
            })
            .collect();
        if deep {
            assert!(pixels.write16(sides(ink), &drawn));
        } else {
            let bytes: Vec<u8> = drawn.iter().map(|v| (v >> 8) as u8).collect();
            assert!(u8::write_in(&mut pixels, ink, &bytes));
        }
        let (mut edit, layer) =
            add_layer_pixels(&arena, picture, None, "Ink".to_owned(), pixels).unwrap();
        edit.apply(&mut arena).unwrap();
        (arena, layer)
    }

    fn samples(raster: &RasterTile2D) -> Vec<u16> {
        raster.samples16().unwrap()
    }

    /// The layer as a program that has all the time in the world makes it.
    fn plainly<S: Region>(
        raster: &RasterTile2D,
        shape: Option<Shape<'_>>,
        placement: &Placement,
        original: bool,
    ) -> Vec<S> {
        let whole = S::read(raster).unwrap().into_owned();
        let rect = ink(raster, shape).unwrap();
        let (mut piece, mut rest) = (whole.clone(), whole.clone());
        for (at, (piece, rest)) in piece.chunks_mut(4).zip(rest.chunks_mut(4)).enumerate() {
            let [x, y] = [at as u32 % SIZE[0], at as u32 / SIZE[0]];
            let share = shape.map_or(255, |(selection, offset)| {
                let at = |v: u32, by: i64| u32::try_from(i64::from(v) + by).unwrap_or(u32::MAX);
                selection.value(at(x, offset[0]), at(y, offset[1]))
            });
            // A pixel taken whole, or not at all, keeps every bit.
            match share {
                0 => piece.fill(S::ZERO),
                255 => rest.fill(S::ZERO),
                _ => {
                    let share = f32::from(share) / 255.0;
                    let alpha = piece[3].level();
                    piece[3] = S::round(alpha * share);
                    rest[3] = S::round(alpha * (1.0 - share));
                }
            }
        }
        // What stays, as a layer keeps it.
        let mut kept = raster.clone();
        assert!(S::write_in(&mut kept, [0, 0, SIZE[0], SIZE[1]], &rest));
        let rest = S::read(&kept).unwrap().into_owned();
        let mut out = if original { whole } else { rest };
        lay(
            &mut out,
            [0, 0, SIZE[0], SIZE[1]],
            &Source::part(&piece, SIZE, rect).unwrap(),
            placement,
            Interpolation::Smooth,
        );
        out
    }

    fn check(ink_in: Rect, deep: bool, selection: Option<&Selection>) {
        let offset = [-40, 25];
        let shape = selection.map(|selection| (selection, offset));
        let (mut arena, id) = layer(ink_in, deep);
        let start = raster(&arena, id).unwrap().clone();
        let places = [
            Placement::Quad(rotated([300.0, 260.0], 90.0, 70.0, [2.0, 1.4], 0.5)),
            Placement::Quad([[600.0, 9.0], [900.0, 80.0], [690.0, 300.0], [512.0, 256.0]]),
            Placement::Bend(crate::warp::lattice_faces(
                [2, 2],
                &[[0.0, 0.0], [60.0, 0.0], [0.0, 60.0], [60.0, 60.0]],
                &[[80.0, 20.0], [200.0, 44.0], [31.0, 260.0], [270.0, 300.0]],
            )),
        ];
        for original in [false, true] {
            let mut carried = Carried::lift(&start, shape).unwrap();
            assert!(carried.is_untouched());
            for placement in &places {
                let pixels = raster_mut(&mut arena, id).unwrap();
                carried.bare(pixels, original);
                let render = carried.render(pixels, placement.clone(), Interpolation::Smooth);
                let made = render.run(3, &|| false).unwrap();
                assert!(render.run(3, &|| true).is_none(), "it stops when asked");
                drop(render);
                carried.put(pixels, made);
                let want = if deep {
                    // As a layer keeps it.
                    let want = plainly::<u16>(&start, shape, placement, original);
                    samples(&start.with_samples16(&want).unwrap())
                } else {
                    let bytes = plainly::<u8>(&start, shape, placement, original);
                    bytes.iter().map(|v| u16::from(*v) * 257).collect()
                };
                // The color of a clear pixel shows nowhere.
                let differs = samples(pixels)
                    .chunks(4)
                    .zip(want.chunks(4))
                    .filter(|(a, b)| a != b && (a[3] != 0 || b[3] != 0))
                    .count();
                assert_eq!(differs, 0, "{placement:?} {original}");
            }
            // Put back, and moved again from there.
            let pixels = raster_mut(&mut arena, id).unwrap();
            let mut back = carried.clone();
            let mut undone = pixels.clone();
            back.bare(&mut undone, true);
            assert!(back.is_untouched() && samples(&undone) == samples(&start));
            // Kept: undo gives every sample back.
            let now = samples(pixels);
            match carried.keep(pixels).expect("something moved") {
                Kept::Before(before) => assert!(samples(&before) == samples(&start)),
                Kept::Patches(patches) => {
                    let mut edit = RasterEdit::new(id, "Moved", patches);
                    edit.revert(&mut arena).unwrap();
                    assert!(samples(raster(&arena, id).unwrap()) == samples(&start));
                    edit.apply(&mut arena).unwrap();
                    assert!(samples(raster(&arena, id).unwrap()) == now);
                }
            }
            *raster_mut(&mut arena, id).unwrap() = start.clone();
        }
    }

    #[test]
    fn a_piece_moves_as_if_the_whole_layer_were_drawn_again() {
        let mut round = Selection::new(500, 500);
        round.ellipse([30.0, 60.0, 290.0, 310.0], Op::Replace);
        for deep in [false, true] {
            for ink in [[100, 40, 260, 300], [3, 0, 700, 551], [513, 513, 514, 514]] {
                check(ink, deep, None);
            }
            check([0, 0, 700, 560], deep, Some(&round));
            check([200, 100, 420, 290], deep, Some(&round));
        }
    }

    #[test]
    fn a_layer_grows_with_what_leaves_it() {
        for (ink, deep) in [([100, 40, 260, 300], false), ([3, 0, 700, 551], true)] {
            let (mut arena, id) = layer(ink, deep);
            let start = raster(&arena, id).unwrap().clone();
            let mut carried = Carried::lift(&start, None).unwrap();
            let pixels = raster_mut(&mut arena, id).unwrap();
            carried.bare(pixels, true);
            let quad = {
                let [x0, y0, x1, y1] = ink.map(|v| v as f32);
                [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| [x - 300.0, y + 90.0])
            };
            let grown = carried
                .render(pixels, Placement::Quad(quad), Interpolation::Smooth)
                .grown([-297, 0], [997, 641]);
            let Some(Rendered::Apart { raster: made, .. }) = grown.run(2, &|| false) else {
                panic!("a layer of its own");
            };
            assert_eq!([made.width(), made.height()], [997, 641]);
            assert_eq!(made.is_deep(), deep);
            let (made, old) = (samples(&made), samples(&start));
            let at = |x: u32, y: u32| (y * SIZE[0] + x) as usize * 4;
            for y in 0..641_u32 {
                for x in 0..997_u32 {
                    let pixel = &made[(y * 997 + x) as usize * 4..][..4];
                    let under = (x >= 297 && y < 560).then(|| &old[at(x - 297, y)..][..4]);
                    let from = (x + 3 < 700 && y >= 90).then(|| (x + 3, y - 90));
                    let top = from.filter(|(x, y)| *x < 700 && *y < 560);
                    let top = top.map(|(x, y)| &old[at(x, y)..][..4]);
                    match (under.filter(|p| p[3] > 0), top.filter(|p| p[3] > 0)) {
                        (None, None) => assert_eq!(pixel[3], 0, "{x} {y}"),
                        (Some(only), None) | (None, Some(only)) => assert_eq!(pixel, only),
                        (Some(_), Some(_)) => assert!(pixel[3] > 0),
                    }
                }
            }
        }
    }

    /// What is moved on a huge canvas costs what is moved.
    #[test]
    fn a_huge_canvas_is_not_copied() {
        let size = [15_000_u32, 14_000];
        let mut layer = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).unwrap();
        assert!(u8::write_in(
            &mut layer,
            [9_000, 9_000, 9_100, 9_050],
            &[90; 100 * 50 * 4]
        ));
        let mut carried = Carried::lift(&layer, None).unwrap();
        assert_eq!(carried.rect(), [9_000, 9_000, 9_100, 9_050]);
        assert_eq!(carried.bare(&mut layer, false), [carried.rect()]);
        let quad = [[40.0, 30.0], [140.0, 30.0], [140.0, 80.0], [40.0, 80.0]];
        let render = carried.render(&layer, Placement::Quad(quad), Interpolation::Smooth);
        assert!(render.cost() < 6_000, "{}", render.cost());
        let made = render.run(1, &|| false).unwrap();
        drop(render);
        carried.put(&mut layer, made);
        let Some(Kept::Patches(patches)) = carried.keep(&layer) else {
            panic!("a small change");
        };
        assert_eq!(patches.len(), 2, "where it was and where it is");
    }
}
