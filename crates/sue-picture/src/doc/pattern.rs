//! Editable repeating patterns. The document holds the settings and one
//! small, ordinary image material. Every reader, thumbnail and compositor
//! uses that same tile. Regeneration only happens when the settings change.
//! Unknown generators keep their visible tile and cannot be overwritten.

use sue_core::txn::{ReplaceComponent, SetProperty};
use sue_core::{Arena, Color, ColorSpace, Entity, EntityId, PixelFormat, RasterTile2D, Value};
use sue_model::picture;

use super::{Edit, MATERIAL_LAYER, Placement, linked, masks, new_material_layer, raster, size_of};
use crate::select::Selection;

mod draw;
#[cfg(test)]
mod tests;

const KIND: &str = "pattern.motif";
const SIZE: &str = "pattern.repeat_px";
const DETAIL: &str = "pattern.detail";
const WEIGHT: &str = "pattern.weight";
const VARIATION: &str = "pattern.variation";
const SEED: &str = "pattern.seed";
const INK: &str = "pattern.ink";
const PAPER: &str = "pattern.paper";
const CLEAR: &str = "pattern.transparent";

/// A single seamless repeat in native picture pixels.
pub const SIZES: std::ops::RangeInclusive<u32> = 24..=384;
/// The number of lines, cells or motifs in a repeat.
pub const DETAILS: std::ops::RangeInclusive<u32> = 2..=9;
/// Stroke or thread width, in percent of the motif's useful range.
pub const WEIGHTS: std::ops::RangeInclusive<u32> = 5..=95;
/// Shape variation, in percent.
pub const VARIATIONS: std::ops::RangeInclusive<u32> = 0..=100;
/// A repeatable variation number.
pub const SEEDS: std::ops::RangeInclusive<u32> = 0..=9999;

/// The five drawing rules. Stable text keys keep their meaning even if
/// the order in the editor changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motif {
    Ribbon,
    Contours,
    Twill,
    Fans,
    Inlay,
}

impl Motif {
    pub const ALL: [Self; 5] = [
        Self::Ribbon,
        Self::Contours,
        Self::Twill,
        Self::Fans,
        Self::Inlay,
    ];

    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Ribbon => "ribbon",
            Self::Contours => "contours",
            Self::Twill => "twill",
            Self::Fans => "fans",
            Self::Inlay => "inlay",
        }
    }
}

/// The complete generator. Placement, angle, scale, blend mode and mask
/// are independent properties of the material layer. Color is straight
/// sRGB with alpha. A clear background remembers the chosen paper color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub motif: Motif,
    pub size: u32,
    pub detail: u32,
    pub weight: u32,
    pub variation: u32,
    pub seed: u32,
    pub ink: [u8; 4],
    pub paper: [u8; 4],
    pub transparent: bool,
}

fn color([r, g, b, a]: [u8; 4]) -> Value {
    let mut color = Color::srgb8(r, g, b);
    color.alpha = f32::from(a) / 255.;
    Value::Color(color)
}

fn rgba(entity: &Entity, key: &str) -> Option<[u8; 4]> {
    let Value::Color(value) = entity.property(key)? else {
        return None;
    };
    let [r, g, b] = value.to_space(ColorSpace::Srgb).rgb;
    let channels = [r, g, b, value.alpha];
    channels
        .into_iter()
        .all(f32::is_finite)
        .then(|| super::bytes(channels))
}

/// A generator, including one written by a future build. Do not turn
/// its fallback into a link to somebody else's artwork.
#[must_use]
pub fn is_pattern(entity: &Entity) -> bool {
    entity.class() == MATERIAL_LAYER && entity.property(KIND).is_some()
}

impl Pattern {
    /// A starting point for each motif.
    #[must_use]
    pub fn preset(motif: Motif) -> Self {
        let (size, detail, weight, variation) = match motif {
            Motif::Ribbon => (144, 6, 32, 57),
            Motif::Contours => (192, 5, 38, 68),
            Motif::Twill => (120, 4, 61, 52),
            Motif::Fans => (192, 2, 36, 74),
            Motif::Inlay => (168, 3, 39, 58),
        };
        Self {
            motif,
            size,
            detail,
            weight,
            variation,
            seed: 0,
            ink: [0, 0, 0, 255],
            paper: [255; 4],
            transparent: true,
        }
    }

    fn bounded(self) -> Self {
        let limit = |value: u32, range: std::ops::RangeInclusive<u32>| {
            value.clamp(*range.start(), *range.end())
        };
        Self {
            size: limit(self.size, SIZES),
            detail: limit(self.detail, DETAILS),
            weight: limit(self.weight, WEIGHTS),
            variation: limit(self.variation, VARIATIONS),
            seed: limit(self.seed, SEEDS),
            ..self
        }
    }

    /// Read only a recognized, complete generator. A damaged or unsupported
    /// one still draws its embedded image instead of assuming new defaults.
    #[must_use]
    pub fn of(entity: &Entity) -> Option<Self> {
        if !is_pattern(entity) || entity.property(linked::SOURCE).is_some() {
            return None;
        }
        let key = entity.property(KIND)?.as_str()?;
        let number = |key: &str| u32::try_from(entity.property(key)?.as_i64()?).ok();
        let value = Self {
            motif: Motif::ALL.into_iter().find(|kind| kind.key() == key)?,
            size: number(SIZE)?,
            detail: number(DETAIL)?,
            weight: number(WEIGHT)?,
            variation: number(VARIATION)?,
            seed: number(SEED)?,
            ink: rgba(entity, INK)?,
            paper: rgba(entity, PAPER)?,
            transparent: entity.property(CLEAR)?.as_bool()?,
        };
        (value == value.bounded()).then_some(value)
    }

    fn properties(self) -> [(&'static str, Value); 9] {
        [
            (KIND, Value::from(self.motif.key())),
            (SIZE, Value::Int(i64::from(self.size))),
            (DETAIL, Value::Int(i64::from(self.detail))),
            (WEIGHT, Value::Int(i64::from(self.weight))),
            (VARIATION, Value::Int(i64::from(self.variation))),
            (SEED, Value::Int(i64::from(self.seed))),
            (INK, color(self.ink)),
            (PAPER, color(self.paper)),
            (CLEAR, Value::Bool(self.transparent)),
        ]
    }

    /// A single tile for the editor's live preview. Never canvas-sized.
    #[must_use]
    pub fn pixels(self) -> Vec<u8> {
        draw::pixels(self.bounded())
    }

    fn tile(self) -> Result<RasterTile2D, String> {
        let pattern = self.bounded();
        RasterTile2D::from_bytes(
            pattern.size,
            pattern.size,
            PixelFormat::Rgba8,
            pattern.pixels(),
        )
        .map_err(|error| error.to_string())
    }
}

/// New pattern layer. A selection, including a feathered one, becomes a
/// regular editable layer mask in the same transaction.
///
/// # Errors
/// If the canvas or selection changed or the tile could not be created.
pub fn create(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    pattern: Pattern,
    selection: Option<&Selection>,
) -> Result<(Edit, EntityId), String> {
    let size = size_of(arena, picture)?;
    if size
        .into_iter()
        .any(|v| !(1..=super::MAX_SIDE).contains(&v))
        || current.is_some_and(|id| picture::picture_of(arena, id) != Some(picture))
        || selection.is_some_and(|s| s.size() != size)
    {
        return Err(tr!("pattern-canvas-changed"));
    }
    let pattern = pattern.bounded();
    // Keep the repeat anchored on the pixel grid for odd sizes as well.
    let at = size.map(|v| (v / 2) as f32 + (pattern.size % 2) as f32 * 0.5);
    let place = Placement {
        at,
        scale: 1.,
        angle: 0.,
        tile: true,
    };
    let (mut edit, layer) = new_material_layer(
        arena,
        picture,
        current,
        &tr!("pattern-layer"),
        pattern.tile()?,
        place,
    );
    for (key, value) in pattern.properties() {
        edit = edit.then(SetProperty::new(layer, key, value));
    }
    if let Some(selection) = selection {
        let (mask, _) =
            masks::layer_mask(layer, size, [0, 0], |x, y| selection.at(x as u32, y as u32))?;
        edit = edit.then(mask);
    }
    Ok((edit, layer))
}

fn editable(arena: &Arena, layer: EntityId, original: Pattern) -> Result<EntityId, String> {
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    if picture::is_locked(entity) {
        return Err(tr!("is-locked", name = entity.name()));
    }
    if Pattern::of(entity) != Some(original) {
        return Err(tr!("pattern-settings-changed"));
    }
    let image = linked::embedded(arena, layer).ok_or_else(|| tr!("linked-invalid-owner"))?;
    if !raster(arena, image).is_some_and(|tile| {
        tile.format() == PixelFormat::Rgba8
            && tile.width() == original.size
            && tile.height() == original.size
    }) {
        return Err(tr!("pattern-invalid-tile"));
    }
    Ok(image)
}

/// Replace the private tile and only the changed settings. The layer,
/// mask and placement stay put. Accepting unchanged settings has no cost.
///
/// # Errors
/// If the layer is locked, changed, broken or has a shared fallback.
pub fn revise(
    arena: &Arena,
    layer: EntityId,
    original: Pattern,
    next: Pattern,
) -> Result<Option<Edit>, String> {
    let image = editable(arena, layer, original)?;
    let next = next.bounded();
    if next == original {
        return Ok(None);
    }
    let label = tr!("pattern-edit");
    let mut edit = Edit::new(label.clone()).then(ReplaceComponent::new(image, next.tile()?, label));
    for ((key, value), (_, before)) in next.properties().into_iter().zip(original.properties()) {
        if value != before {
            edit = edit.then(SetProperty::new(layer, key, value));
        }
    }
    Ok(Some(edit))
}

/// Keep this exact tile as a plain embedded image material. No pixels are
/// copied or resampled. Undo restores all the controls.
///
/// # Errors
/// If the generator cannot safely be edited.
pub fn embed(arena: &Arena, layer: EntityId, original: Pattern) -> Result<Edit, String> {
    editable(arena, layer, original)?;
    Ok(original
        .properties()
        .into_iter()
        .fold(Edit::new(tr!("pattern-embed")), |edit, (key, _)| {
            edit.then(SetProperty::remove(layer, key))
        }))
}
