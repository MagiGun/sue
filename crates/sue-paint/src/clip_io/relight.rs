//! Relight is a clipped Multiply raster in Clip Studio. Sue also needs the
//! drawing it lights, the recipe and its original pixel stamp. Store those
//! in a versioned SueDocumentPart. Never copy arena ids into or out of it.
//!
//! A path names the light, a lower sibling index names the source. Both
//! native UUIDs must still match at those places. An intervening ordinary
//! clip, a changed blend or a moved source invalidates the link.

use std::collections::{BTreeMap, HashMap, HashSet};

use sue_core::codec::{Reader, Writer};
use sue_core::{Arena, Entity, EntityId, Value};
use sue_io::clip::{ClipDocument, ClipLayer, ClipLayerPath, ClipRow, RASTER, column};
use sue_io::sqlite::Value as Sql;
use sue_model::{BlendMode, class, foreign::Fingerprint};

use super::{Line, Outcome, Report, composite_of};
use crate::{doc, shading};

#[cfg(test)]
mod tests;

const TABLE: &str = "SueDocumentPart";
const KIND: &str = "relight";
const VERSION: i64 = 1;
const MAX_DEPTH: usize = 66;

struct Recipe<'a> {
    base: u32,
    settings: &'a str,
    origin: [i64; 2],
    stamp: &'a [u8],
    selection: Option<&'a [u8]>,
}

impl<'a> Recipe<'a> {
    fn from_layer(entity: &'a Entity, base: u32) -> Option<Self> {
        let Value::Bytes(stamp) = entity.property("shade.pixels")? else {
            return None;
        };
        let integer = |name| match entity.property(name)? {
            Value::Int(n) => Some(*n),
            _ => None,
        };
        if integer("shade.version") != Some(VERSION) || entity.class() != class::LAYER {
            return None;
        }
        Some(Self {
            base,
            settings: entity.property("shade.settings")?.as_str()?,
            origin: [integer("shade.x")?, integer("shade.y")?],
            stamp,
            selection: match entity.property("shade.selection") {
                Some(Value::Bytes(data)) => Some(data),
                Some(_) => return None,
                None => None,
            },
        })
    }

    fn row(&self, path: &ClipLayerPath, light: &str, source: &str) -> ClipRow {
        let mut out = Writer::new();
        out.len(path.0.len());
        for index in &path.0 {
            out.u32(*index);
        }
        out.u32(self.base);
        out.str(light);
        out.str(source);
        out.str(self.settings);
        for axis in self.origin {
            out.varint_signed(axis);
        }
        out.raw(self.stamp);
        out.bytes(self.selection.unwrap_or_default());
        ClipRow {
            table: TABLE.into(),
            columns: vec![
                ("Kind".into(), Sql::Text(KIND.into())),
                ("Version".into(), Sql::Integer(VERSION)),
                ("Data".into(), Sql::Blob(out.into_bytes())),
            ],
        }
    }

    fn read(doc: &ClipDocument, bytes: &'a [u8]) -> Option<(ClipLayerPath, Self)> {
        let mut input = Reader::new(bytes);
        let depth = input.len(4).ok()?;
        if !(1..=MAX_DEPTH).contains(&depth) {
            return None;
        }
        let mut path = ClipLayerPath(Vec::with_capacity(depth));
        for _ in 0..depth {
            path.0.push(input.u32().ok()?);
        }
        let base = input.u32().ok()?;
        let source = sibling(&path, base)?;
        let light_id = input.bytes().ok()?;
        let source_id = input.bytes().ok()?;
        if light_id.is_empty()
            || source_id.is_empty()
            || light_id == source_id
            || doc.layer_at(&path)?.uuid.as_bytes() != light_id
            || doc.layer_at(&source)?.uuid.as_bytes() != source_id
        {
            return None;
        }
        let settings = input.bytes().ok()?;
        if settings.len() > 200 {
            return None;
        }
        let settings = std::str::from_utf8(settings).ok()?;
        let origin = [input.varint_signed().ok()?, input.varint_signed().ok()?];
        let stamp = input.raw(32).ok()?;
        let selection = input.bytes().ok()?;
        input.is_empty().then_some((
            path,
            Self {
                base,
                settings,
                origin,
                stamp,
                selection: (!selection.is_empty()).then_some(selection),
            },
        ))
    }
}

fn sibling(path: &ClipLayerPath, base: u32) -> Option<ClipLayerPath> {
    let mut source = path.clone();
    let index = source.0.last_mut()?;
    if base >= *index {
        return None;
    }
    *index = base;
    Some(source)
}

fn raster(layer: &ClipLayer) -> Option<[u32; 2]> {
    if layer.is_folder()
        || layer.layer_type != RASTER
        || layer.content.is_some()
        || super::to_sue::drawn_by_clip_studio(&layer.columns)
    {
        return None;
    }
    let bitmap = layer.pixels.as_ref()?;
    let size = bitmap.size()?;
    (bitmap.channels() == Some(4)
        && size.iter().all(|side| (1..=doc::MAX_SIDE).contains(side))
        && layer
            .pixels_at()
            .iter()
            .all(|v| v.unsigned_abs() <= u64::from(doc::MAX_SIDE))
        && size[0] as usize * size[1] as usize <= shading::MAX_PIXELS)
        .then_some(size)
}

/// Validate both directions identically. Limit the cumulative work even
/// when a malformed file supplies many tiny compressed selections.
#[derive(Default)]
struct Checked {
    bases: HashMap<ClipLayerPath, u32>,
    ids: Option<HashMap<String, bool>>,
    expanded: usize,
    compressed: usize,
}

impl Checked {
    // The low-level writer replaces duplicate UUIDs. An ambiguous native
    // identity cannot safely anchor an editable light in either direction.
    fn unique(&mut self, doc: &ClipDocument, layer: &ClipLayer) -> bool {
        let ids = self.ids.get_or_insert_with(|| {
            let mut seen = HashMap::new();
            let mut pending = vec![&doc.root];
            while let Some(row) = pending.pop() {
                if (1..=128).contains(&row.uuid.len()) {
                    seen.entry(row.uuid.clone())
                        .and_modify(|unique| *unique = false)
                        .or_insert(true);
                }
                pending.extend(&row.children);
            }
            seen
        });
        layer.uuid.is_empty() || ids.get(&layer.uuid) == Some(&true)
    }

    fn accept(
        &mut self,
        doc: &ClipDocument,
        path: &ClipLayerPath,
        recipe: &Recipe<'_>,
    ) -> Option<ClipLayerPath> {
        let source = sibling(path, recipe.base)?;
        let index = *path.0.last()?;
        let below = sibling(path, index.checked_sub(1)?)?;
        if index - 1 != recipe.base && self.bases.get(&below) != Some(&recipe.base) {
            return None;
        }
        let light = doc.layer_at(path)?;
        let base = doc.layer_at(&source)?;
        if path.0.len() > MAX_DEPTH
            || !light.clipped()
            || base.clipped()
            || light.composite != composite_of(BlendMode::Multiply)
            || !self.unique(doc, light)
            || !self.unique(doc, base)
            || recipe.stamp.len() != 32
            || shading::Settings::from_recipe(recipe.settings).is_none()
            || recipe
                .origin
                .iter()
                .any(|v| v.unsigned_abs() > u64::from(doc::MAX_SIDE))
        {
            return None;
        }
        let size = raster(light)?;
        if base.is_folder() {
            if base.composite != composite_of(BlendMode::Normal)
                || base.content.is_some()
                || base.children.is_empty()
                || size != [doc.width, doc.height]
            {
                return None;
            }
        } else if raster(base)? != size {
            return None;
        }

        if let Some(data) = recipe.selection {
            let n = size[0] as usize * size[1] as usize;
            self.compressed = self.compressed.saturating_add(data.len());
            self.expanded = self.expanded.saturating_add(n);
            if data.len() > n + n / 8 + 128
                || self.compressed > 2 * shading::MAX_PIXELS
                || self.expanded > 2 * shading::MAX_PIXELS
                || !shading::layer::valid_selection(data, size)
            {
                return None;
            }
        }
        self.bases.insert(path.clone(), recipe.base);
        Some(source)
    }
}

/// The low-level writer normally fills blank UUIDs. Give just these rows
/// stable native UUIDs now so a later reorder cannot reattach the recipe
/// to another drawing. Keep native track identities intact.
fn uuid(layer: &mut ClipLayer, id: EntityId, ids: &mut HashMap<String, bool>) -> String {
    if layer.uuid.is_empty() {
        let mut print = Fingerprint::new();
        print.text("clip relight layer");
        print.bytes(&id.to_bytes());
        // The same export may have already been inserted in the picture.
        // Reserve a new native ID if that copy owns the first one.
        loop {
            let bits = print.clone().finish();
            let hex = format!(
                "{:032x}",
                u128::from_be_bytes(bits[..16].try_into().unwrap())
            );
            let candidate = format!(
                "{}-{}-{}-{}-{}",
                &hex[..10],
                &hex[10..14],
                &hex[14..18],
                &hex[18..22],
                &hex[22..]
            );
            if let std::collections::hash_map::Entry::Vacant(slot) = ids.entry(candidate) {
                layer.uuid = slot.key().clone();
                slot.insert(true);
                break;
            }
            print.word(1);
        }
    }
    layer.uuid.clone()
}

fn loss() -> Line {
    Line::new(tr!("clip-report-relight-loss"), Outcome::LeftOut)
}

fn is_recipe(row: &ClipRow) -> bool {
    row.table == TABLE && column(&row.columns, "Kind").and_then(Sql::text) == Some(KIND)
}

pub(super) fn write(
    arena: &Arena,
    doc: &mut ClipDocument,
    paths: &[(EntityId, ClipLayerPath)],
    report: &mut Report,
) {
    let mut checked = Checked::default();
    // Previous recipes that could not be restored travel as opaque bytes.
    // Do not claim exact lighting when re-exporting one of those files.
    let mut lost = doc.foreign.rows.iter().any(is_recipe);
    let mut positions = None;
    // An omitted layer has a report line but no path in the file.
    let lines = report
        .lines
        .iter_mut()
        .filter(|line| line.outcome != Outcome::LeftOut);
    for ((id, path), line) in paths.iter().zip(lines) {
        let Ok(entity) = arena.get_by_id(*id) else {
            continue;
        };
        if entity.property("shade.version").is_none() {
            continue;
        }
        let path_of = positions.get_or_insert_with(|| {
            paths
                .iter()
                .map(|(id, path)| (*id, path))
                .collect::<HashMap<_, _>>()
        });
        let mut save = || {
            let source = entity.property("shade.source")?.as_entity()?;
            let base = *path_of.get(&source)?;
            let recipe = Recipe::from_layer(entity, *base.0.last()?)?;
            if &sibling(path, recipe.base)? != base {
                return None;
            }
            checked.accept(doc, path, &recipe)?;
            let ids = checked.ids.as_mut()?;
            let light = uuid(doc.layer_at_mut(path)?, *id, ids);
            let source = uuid(doc.layer_at_mut(base)?, source, ids);
            doc.foreign.rows.push(recipe.row(path, &light, &source));
            Some(())
        };
        line.approximated = true;
        if save().is_some() {
            line.outcome = line.outcome.max(Outcome::Live);
        } else {
            line.outcome = line.outcome.max(Outcome::Flattened);
            lost = true;
        }
    }
    if !checked.bases.is_empty() {
        report
            .parts
            .push(Line::new(tr!("clip-report-relight"), Outcome::SueOnly));
    }
    if lost {
        report.parts.push(loss());
    }
}

#[derive(Default)]
pub(super) struct Lights<'a> {
    recipes: HashMap<ClipLayerPath, Recipe<'a>>,
    drawings: HashSet<ClipLayerPath>,
    pub(super) restored: HashSet<usize>,
    lost: bool,
}

impl<'a> Lights<'a> {
    pub(super) fn read(doc: &'a ClipDocument) -> Self {
        let mut lights = Self::default();
        let mut candidates = BTreeMap::new();
        for (at, row) in doc.foreign.rows.iter().enumerate() {
            if !is_recipe(row) {
                continue;
            }
            if column(&row.columns, "Version") != Some(&Sql::Integer(VERSION)) {
                lights.lost = true;
                continue;
            }
            let Some((path, recipe)) = column(&row.columns, "Data").and_then(|data| match data {
                Sql::Blob(bytes) if row.columns.len() == 3 => Recipe::read(doc, bytes),
                _ => None,
            }) else {
                lights.lost = true;
                continue;
            };
            // Ambiguous rows stay opaque. Order by layer path, not SQLite
            // row order, so a variation can rely on the light below it.
            candidates
                .entry(path)
                .and_modify(|entry| *entry = None)
                .or_insert(Some((at, recipe)));
        }
        let mut checked = Checked::default();
        for (path, candidate) in candidates {
            if let Some((at, recipe)) = candidate
                && let Some(base) = checked.accept(doc, &path, &recipe)
            {
                lights.restored.insert(at);
                lights.drawings.insert(base);
                lights.recipes.insert(path, recipe);
            } else {
                lights.lost = true;
            }
        }
        lights
    }

    pub(super) fn report(&self, report: &mut Report) {
        if self.lost {
            report.parts.push(loss());
        }
    }

    pub(super) fn uses(&self, path: &ClipLayerPath) -> bool {
        self.drawings.contains(path) || self.recipes.contains_key(path)
    }

    pub(super) fn restore(&self, path: &ClipLayerPath, siblings: &[EntityId], entity: &mut Entity) {
        let Some(recipe) = self.recipes.get(path) else {
            return;
        };
        let Some(&source) = siblings.get(recipe.base as usize) else {
            return;
        };
        let props = entity.properties_mut();
        props.set("shade.version", VERSION);
        props.set("shade.source", Value::Entity(source));
        props.set("shade.settings", recipe.settings);
        props.set("shade.x", recipe.origin[0]);
        props.set("shade.y", recipe.origin[1]);
        props.set("shade.pixels", Value::Bytes(recipe.stamp.to_vec()));
        if let Some(selection) = recipe.selection {
            props.set("shade.selection", Value::Bytes(selection.to_vec()));
        }
    }
}
