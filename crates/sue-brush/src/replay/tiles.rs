//! A stored stroke painted again on a few tiles of its layer, to mend
//! what an edit of another stroke uncovered there.
//!
//! Tile by tile the pixels are the ones [`super::paint`] lays on the
//! whole layer, as long as the strokes under it were laid the same way
//! first. A stroke that does not read the picture is worked out on its
//! own ([`dry`]), on any thread and before the ones under it are laid;
//! one that mixes with the picture reads the tiles as they are when its
//! turn comes ([`wet`]).

use sue_core::RasterTile2D;
use sue_model::BrushPreset;

use super::paint::{ReplayError, painted_in, strongest};
use super::stroke::StoredStroke;
use crate::buffer::{MergeError, TILE, TileKey, TileSet};
use crate::paint::finish::Field;
use crate::paint::lay::{Lay, lay_field};
use crate::paint::wet::Backdrop;
use crate::paint::{PaintStroke, Resources};
use crate::raster::PixelRect;

/// The most pixels a stroke whose edge blurs all of it is worked out on
/// in one piece; a larger one is cut at the tiles, which can round a
/// pixel of it another way.
const WHOLE: i64 = 1 << 25;

/// Whether a stroke of `preset` reads the picture it is painted on.
#[must_use]
pub fn mixes(preset: &BrushPreset) -> bool {
    preset.mix.is_some() || matches!(preset.engine, sue_model::brush::EngineKind::Blend(_))
}

/// The layer pixels of tile `key`.
fn rect_of(key: TileKey) -> PixelRect {
    let [x0, y0] = key.origin();
    PixelRect {
        x0,
        y0,
        x1: x0 + TILE,
        y1: y0 + TILE,
    }
}

/// A stroke that does not mix, worked out but not laid yet.
#[derive(Clone, Debug)]
pub struct Dry {
    copies: Vec<PaintStroke>,
    /// The whole of it, when it can only be worked out at once.
    whole: Option<Field>,
    keys: Vec<TileKey>,
    lay: Option<Lay>,
}

/// Works out `stroke`, drawn with `preset` and reading `resources`, in
/// the tiles `only` (everywhere without them). The stroke must not mix
/// ([`mixes`]).
///
/// # Errors
/// [`ReplayError::Engine`] for a stroke of another engine version.
pub fn dry(
    stroke: &StoredStroke,
    preset: &BrushPreset,
    resources: &Resources,
    only: Option<&TileSet>,
) -> Result<Dry, ReplayError> {
    let copies = copies_of(stroke, preset, resources, only, 1)?;
    let mut keys = Vec::new();
    let mut whole = None;
    let by_tile = copies.iter().all(|copy| copy.extend_edit_keys(&mut keys));
    if !by_tile {
        keys.clear();
        let bounds: Vec<PixelRect> = copies.iter().filter_map(PaintStroke::bounds).collect();
        let around = bounds.iter().copied().reduce(|a, b| PixelRect {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        });
        if let Some(around) = around {
            let area = i64::from(around.x1 - around.x0) * i64::from(around.y1 - around.y0);
            if area <= WHOLE {
                let fields: Vec<Field> = copies
                    .iter()
                    .filter_map(|copy| copy.field(copy.bounds()?, false))
                    .collect();
                whole = strongest(&fields);
            }
            // Only the tiles near its paint, not all of the box.
            for copy in &copies {
                copy.extend_all_keys(&mut keys);
            }
        }
    }
    keys.sort_unstable();
    keys.dedup();
    if let Some(only) = only {
        keys.retain(|key| only.has(*key));
    }
    Ok(Dry {
        lay: copies.first().map(PaintStroke::lay),
        copies,
        whole,
        keys,
    })
}

/// The copies of `stroke`, painted `by` times as large in `only`.
fn copies_of(
    stroke: &StoredStroke,
    preset: &BrushPreset,
    resources: &Resources,
    only: Option<&TileSet>,
    by: u16,
) -> Result<Vec<PaintStroke>, ReplayError> {
    let one = |copy| painted_in(stroke, preset, resources.clone(), copy, None, only, by);
    if stroke.copies.is_empty() {
        return Ok(vec![one(None)?]);
    }
    stroke.copies.iter().map(|copy| one(Some(copy))).collect()
}

/// [`dry`] on a canvas `by` times as wide and as high, for a view closer
/// than the picture's pixels: the same dabs in the same places with the
/// same chance and grain, their rims as crisp as the larger canvas can
/// show. `only` and the tiles of what it answers are the larger
/// canvas's.
///
/// # Errors
/// [`ReplayError::Engine`] for a stroke of another engine version.
pub fn larger(
    stroke: &StoredStroke,
    preset: &BrushPreset,
    resources: &Resources,
    only: &TileSet,
    by: u16,
) -> Result<Dry, ReplayError> {
    let copies = copies_of(stroke, preset, resources, Some(only), by)?;
    let mut keys = Vec::new();
    for copy in &copies {
        copy.extend_all_keys(&mut keys);
    }
    keys.sort_unstable();
    keys.dedup();
    keys.retain(|key| only.has(*key));
    // An edge reads far around a tile here: once for all of them.
    let whole = if copies.iter().any(PaintStroke::reads_around) {
        let tiles = TileSet::new(keys.iter().copied()).rect();
        let fields: Vec<Field> = copies
            .iter()
            .filter_map(|copy| {
                let bounds = copy.bounds()?;
                let cut = PixelRect {
                    x0: bounds.x0.max(tiles.x0),
                    y0: bounds.y0.max(tiles.y0),
                    x1: bounds.x1.min(tiles.x1),
                    y1: bounds.y1.min(tiles.y1),
                };
                (!cut.is_empty()).then(|| copy.field(cut, false))?
            })
            .collect();
        strongest(&fields)
    } else {
        None
    };
    Ok(Dry {
        lay: copies.first().map(PaintStroke::lay),
        copies,
        whole,
        keys,
    })
}

impl Dry {
    /// The tiles it may lay paint in, by row, then column.
    #[must_use]
    pub fn keys(&self) -> &[TileKey] {
        &self.keys
    }

    /// Lays it on `tile`, the [`TILE`] by [`TILE`] pixels of `key`.
    ///
    /// # Errors
    /// [`MergeError::Format`] for a raster with no color.
    pub fn lay(&self, key: TileKey, tile: &mut RasterTile2D) -> Result<(), MergeError> {
        let Some(lay) = self.lay else {
            return Ok(());
        };
        let rect = rect_of(key);
        let field = if let Some(whole) = &self.whole {
            let cut = PixelRect {
                x0: rect.x0.max(whole.rect.x0),
                y0: rect.y0.max(whole.rect.y0),
                x1: rect.x1.min(whole.rect.x1),
                y1: rect.y1.min(whole.rect.y1),
            };
            (cut.x0 < cut.x1 && cut.y0 < cut.y1).then(|| whole.cropped(cut))
        } else if let [only] = self.copies.as_slice() {
            only.field(rect, false)
        } else {
            let fields: Vec<Field> = self
                .copies
                .iter()
                .filter_map(|copy| copy.field(rect, false))
                .collect();
            strongest(&fields)
        };
        if let Some(field) = field {
            lay_field(&field, tile, key.origin(), lay, false)?;
        }
        Ok(())
    }
}

/// The part of a layer a mixing stroke is painted on, in tiles.
pub trait Picture: Backdrop {
    /// The [`TILE`] by [`TILE`] pixels of `key`, to paint on; `None`
    /// where nothing is painted.
    fn tile(&mut self, key: TileKey) -> Option<&mut RasterTile2D>;
}

/// Paints `stroke`, drawn with `preset` and reading `resources`, on
/// `picture`, reading what is there: every tile it reads must be, for
/// it to come out as on the whole layer.
///
/// # Errors
/// [`ReplayError::Engine`] for a stroke of another engine version,
/// [`ReplayError::Merge`] for a tile with no color.
pub fn wet(
    stroke: &StoredStroke,
    preset: &BrushPreset,
    resources: &Resources,
    picture: &mut (impl Picture + ?Sized),
) -> Result<(), ReplayError> {
    let copies: Vec<Option<&[f32; 6]>> = if stroke.copies.is_empty() {
        vec![None]
    } else {
        stroke.copies.iter().map(Some).collect()
    };
    // Each copy reads the picture as the copies before it left it.
    for copy in copies {
        let reading = Reading(&*picture);
        let done = painted_in(
            stroke,
            preset,
            resources.clone(),
            copy,
            Some(&reading),
            None,
            1,
        )?;
        let mut keys = Vec::new();
        done.extend_all_keys(&mut keys);
        for key in keys {
            if let Some(tile) = picture.tile(key) {
                done.merge(tile, key.origin(), false)?;
            }
        }
    }
    Ok(())
}

/// The picture as what a stroke reads.
struct Reading<'a, P: ?Sized>(&'a P);

impl<P: Picture + ?Sized> Backdrop for Reading<'_, P> {
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        self.0.pixel(x, y)
    }
}
