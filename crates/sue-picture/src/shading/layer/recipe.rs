//! A linked light stores the parameters and the artist's local selection.
//! Keep the rendered pixels editable. Recalculate in place only when the
//! last generated pixels are still intact.
use super::*;
use crate::ramp::Look;
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};
use sha2::{Digest, Sha256};
use sue_core::{
    Value,
    txn::{ReplaceComponent, SetProperty},
};

const VERSION: &str = "shade.version";
const SOURCE: &str = "shade.source";
const SETTINGS: &str = "shade.settings";
const PIXELS: &str = "shade.pixels";
const ORIGIN_X: &str = "shade.x";
const ORIGIN_Y: &str = "shade.y";
const AREA: &str = "shade.selection";

impl Settings {
    /// Also used when recording and replaying a lighting action. The look
    /// of each color's own shadows stands at the end, when they are used.
    #[must_use]
    pub fn recipe(self) -> String {
        let Settings {
            angle,
            elevation,
            reach,
            strength,
            color: [r, g, b],
            ramp,
            detail,
            bands,
            regions,
        } = self;
        let ramp = ramp.map_or_else(String::new, |look| format!(",{}", look.to_text()));
        format!(
            "v1,{angle},{elevation},{reach},{strength},{r},{g},{b},{detail},{bands},{regions}{ramp}"
        )
    }

    /// Reject incomplete settings and parameters from unknown versions.
    #[must_use]
    pub fn from_recipe(text: &str) -> Option<Settings> {
        if text.len() > 200 {
            return None;
        }
        let parts: Vec<_> = text.split(',').collect();
        let [
            "v1",
            angle,
            elevation,
            reach,
            strength,
            r,
            g,
            b,
            detail,
            bands,
            regions,
            ramp @ ..,
        ] = parts.as_slice()
        else {
            return None;
        };
        let number =
            |s: &str, lo: f32, hi: f32| s.parse::<f32>().ok().filter(|v| (lo..=hi).contains(v));
        let bands = bands.parse::<u8>().ok()?;
        if bands > 8 {
            return None;
        }
        let ramp = match ramp {
            [] => None,
            [look] => Some(Look::from_text(look)?),
            _ => return None,
        };
        Some(Settings {
            angle: number(angle, 0., 360.)?,
            elevation: number(elevation, 0., 90.)?,
            reach: number(reach, 1., 2048.)?,
            strength: number(strength, 0., 1.)?,
            color: [r.parse().ok()?, g.parse().ok()?, b.parse().ok()?],
            ramp,
            detail: number(detail, 0., 1.)?,
            bands,
            regions: regions.parse().ok()?,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Existing {
    pub(super) id: EntityId,
    pub(super) base: EntityId,
    pub(super) settings: Settings,
    pub(super) changed: bool,
}

fn invalid() -> String {
    tr!("shade-light-unlinked")
}

fn stamp(tile: &RasterTile2D) -> Result<Vec<u8>, String> {
    let mut digest = Sha256::new();
    digest.update(tile.width().to_le_bytes());
    digest.update(tile.height().to_le_bytes());
    digest.update(tile.bytes().ok_or_else(invalid)?);
    Ok(digest.finalize().to_vec())
}

pub(super) fn find(
    arena: &Arena,
    page: EntityId,
    layer: EntityId,
) -> Result<Option<Existing>, String> {
    let entity = arena.get_by_id(layer).map_err(|_| invalid())?;
    let marked = entity.property(VERSION).is_some() || entity.property(SOURCE).is_some();
    let base = if marked {
        entity
            .property(SOURCE)
            .and_then(Value::as_entity)
            .ok_or_else(invalid)?
    } else {
        layer
    };
    let parent = doc::folder_of(arena, base);
    // An orphaned or rearranged shadow must never target a new neighbor.
    let stack = doc::layers(arena, page);
    let Some(at) = stack.iter().position(|row| row.id == base) else {
        return Err(invalid());
    };
    let candidate = stack[at + 1..]
        .iter()
        .filter(|row| doc::folder_of(arena, row.id) == parent)
        .take_while(|row| {
            row.style.clip
                && arena
                    .get_by_id(row.id)
                    .is_ok_and(|item| item.property(VERSION).is_some())
        })
        .find(|row| row.style.visible);
    // A moved, unclipped or second enabled light must never look like an
    // unlit source. Inserting another light would compound the shading.
    if stack.iter().any(|row| {
        row.style.visible
            && Some(row.id) != candidate.map(|c| c.id)
            && arena
                .get_by_id(row.id)
                .is_ok_and(|e| e.property(SOURCE).and_then(Value::as_entity) == Some(base))
    }) {
        return Err(tr!("shade-light-ambiguous"));
    }
    let Some(item) = candidate else {
        return if marked { Err(invalid()) } else { Ok(None) };
    };
    let id = item.id;
    let shadow = arena.get_by_id(id).map_err(|_| invalid())?;
    if marked && layer != id
        || shadow.property(SOURCE).and_then(Value::as_entity) != Some(base)
        || shadow.property(VERSION).and_then(Value::as_i64) != Some(1)
        || item.style.blend != blend(shadow)
        || item.style.opacity <= 0.0
        || !anim::motion::key_times(arena, id).is_empty()
    {
        return Err(invalid());
    }
    if item.locked || item.alpha_locked || crate::shading::timing::locked(arena, page, id) {
        return Err(tr!("shade-layer-locked"));
    }
    let settings = shadow
        .property(SETTINGS)
        .and_then(Value::as_str)
        .and_then(Settings::from_recipe)
        .ok_or_else(invalid)?;
    let raster = doc::raster(arena, id)
        .filter(|tile| tile.format() == PixelFormat::Rgba8)
        .ok_or_else(invalid)?;
    let bytes = stamp(raster)?;
    let original = [ORIGIN_X, ORIGIN_Y].map(|axis| shadow.property(axis).and_then(Value::as_i64));
    let moved =
        original != item.style.offset.map(Some) && item.style.offset != stack[at].style.offset;
    let changed = moved || !matches!(shadow.property(PIXELS), Some(Value::Bytes(s)) if s==&bytes);
    Ok(Some(Existing {
        id,
        base,
        settings,
        changed,
    }))
}

pub(super) fn area(
    arena: &Arena,
    id: EntityId,
    size: [u32; 2],
) -> Result<Option<Shared<Vec<u8>>>, String> {
    let entity = arena.get_by_id(id).map_err(|_| invalid())?;
    let Some(value) = entity.property(AREA) else {
        return Ok(None);
    };
    let Value::Bytes(data) = value else {
        return Err(invalid());
    };
    decode_selection(data, size).map(|weights| Some(Shared::new(weights)))
}

/// Verify a saved selection before accepting it from another file format.
/// The length is bounded before inflating untrusted data.
#[must_use]
pub fn valid_selection(data: &[u8], size: [u32; 2]) -> bool {
    decode_selection(data, size).is_ok()
}

fn decode_selection(data: &[u8], size: [u32; 2]) -> Result<Vec<u8>, String> {
    let len = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .filter(|v| *v > 0)
        .ok_or_else(invalid)?;
    if data.len() < 8
        || data[..4] != size[0].to_le_bytes()
        || data[4..8] != size[1].to_le_bytes()
        || len > MAX_PIXELS
    {
        return Err(tr!("shade-light-selection-size"));
    }
    let weights = decompress_to_vec_zlib_with_limit(&data[8..], len).map_err(|_| invalid())?;
    if weights.len() != len {
        return Err(invalid());
    }
    Ok(weights)
}

fn selection(input: &Prepared) -> Option<Vec<u8>> {
    let area = input.area.as_deref()?;
    let mut bytes = Vec::new();
    for side in input.size() {
        bytes.extend_from_slice(&side.to_le_bytes());
    }
    bytes.extend(compress_to_vec_zlib(area, 1));
    Some(bytes)
}

/// Pixels and metadata are computed on the same worker.
#[derive(Clone, Debug)]
pub struct Rendered {
    request: Shared<()>,
    tile: RasterTile2D,
    settings: Settings,
    stamp: Vec<u8>,
    selection: Option<Vec<u8>>,
}
impl Prepared {
    /// Evaluate the light and prepare its editable settings for a project.
    pub fn generate(&self, settings: Settings) -> Result<Rendered, String> {
        if Settings::from_recipe(&settings.recipe()) != Some(settings) {
            return Err(invalid());
        }
        let tile = self.render(settings)?;
        let stamp = stamp(&tile)?;
        Ok(Rendered {
            request: self.request.clone(),
            tile,
            settings,
            stamp,
            selection: selection(self),
        })
    }

    /// Settings of the selected light, or of the light already on this source.
    #[must_use]
    pub fn settings(&self) -> Option<Settings> {
        self.existing.as_ref().map(|old| old.settings)
    }
    /// True if painting or another pixel edit would be lost on replacement.
    #[must_use]
    pub fn edited(&self) -> bool {
        self.existing.as_ref().is_some_and(|old| old.changed)
    }
    /// The existing shadow, if relighting.
    #[must_use]
    pub fn shadow(&self) -> Option<EntityId> {
        self.existing.as_ref().map(|old| old.id)
    }
    /// Source raster or folder. For a pending group this is its top layer.
    #[must_use]
    pub fn source_id(&self) -> EntityId {
        self.base
    }
    /// Number of selected layers being grouped on acceptance.
    #[must_use]
    pub fn grouping(&self) -> usize {
        self.bundle.len()
    }

    /// Keep any hand-painted changes. A variation hides the previous shadow
    /// inside the same undoable operation, leaving its pixels untouched.
    pub fn apply(
        &self,
        arena: &Arena,
        rendered: Rendered,
        variation: bool,
    ) -> Result<(doc::Edit, EntityId), String> {
        self.validate(arena, &rendered.tile)?;
        if !Shared::ptr_eq(&rendered.request, &self.request) {
            return Err(tr!("shade-layer-stale"));
        }
        let Rendered {
            tile,
            settings,
            stamp,
            selection,
            ..
        } = rendered;
        let (mut edit, id, base) = if let Some(old) = &self.existing
            && !variation
        {
            if old.changed {
                return Err(tr!("shade-light-edited"));
            }
            let id = old.id;
            let label = tr!("shade-relight");
            let edit = doc::Edit::new(label.clone())
                .then(ReplaceComponent::new(id, tile, label))
                .then(SetProperty::new(
                    id,
                    picture::BLEND,
                    settings.blend().name(),
                ))
                .then(SetProperty::new(id, picture::X, self.offset[0]))
                .then(SetProperty::new(id, picture::Y, self.offset[1]));
            (edit, id, self.base)
        } else {
            let (mut edit, id, base) = self.spawn(arena, tile, settings.blend())?;
            if let Some(old) = &self.existing {
                edit = edit.then(SetProperty::new(old.id, picture::VISIBLE, false));
            }
            (edit, id, base)
        };
        edit = edit
            .then(SetProperty::new(id, VERSION, 1i64))
            .then(SetProperty::new(id, SOURCE, Value::Entity(base)))
            .then(SetProperty::new(id, ORIGIN_X, self.offset[0]))
            .then(SetProperty::new(id, ORIGIN_Y, self.offset[1]))
            .then(SetProperty::new(id, SETTINGS, settings.recipe()))
            .then(SetProperty::new(id, PIXELS, Value::Bytes(stamp)));
        if let Some(mask) = selection {
            edit = edit.then(SetProperty::new(id, AREA, Value::Bytes(mask)))
        } else if self.shadow() == Some(id)
            && arena
                .get_by_id(id)
                .is_ok_and(|item| item.property(AREA).is_some())
        {
            edit = edit.then(SetProperty::remove(id, AREA));
        }
        Ok((edit, id))
    }
}

/// The blending mode a generated shadow was made with. Its settings say.
pub(crate) fn blend(item: &Entity) -> BlendMode {
    item.property(SETTINGS)
        .and_then(Value::as_str)
        .and_then(Settings::from_recipe)
        .map_or(BlendMode::Multiply, Settings::blend)
}

/// Lightweight metadata for a layer listing. No pixel reads are needed.
/// Validate membership, order and artist edits again before writing.
#[must_use]
pub fn link(item: &Entity) -> Option<(EntityId, Settings)> {
    if item.property(VERSION)?.as_i64() != Some(1) {
        return None;
    }
    Some((
        item.property(SOURCE)?.as_entity()?,
        Settings::from_recipe(item.property(SETTINGS)?.as_str()?)?,
    ))
}
