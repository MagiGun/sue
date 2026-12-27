//! Native sub-tool exchange. The tool id belongs to each row rather than
//! the palette slot: a group can contain brushes from several tools.
//! Only the receiving profile assigns shape numbers and display names.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sue_brush::paint::{Behaviours, PaperChoice};
use sue_core::EntityId;
use sue_model::BrushPreset;
use sue_model::brush::{ContentHash, PictureRef, TipSource};

use super::{field, from_preset, put, text, tips_of, to_preset};
use crate::brush::Tip;
use crate::tools::{SubTool, Tool};
use art::Art;

mod art;
mod file;
mod names;
mod profile;
#[cfg(test)]
mod tests;

pub(super) use profile::Shelf;
pub(crate) use profile::install;

/// Limit input before passing it to inspection in a file picker.
pub(crate) const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 512;
const MAX_ASSETS: usize = 512;
const MAX_TIPS: usize = 128;
const STYLE: &str = "sue_paint.shared_rows";

#[derive(Clone, Debug)]
pub(crate) struct Row {
    // Private to the receiving profile. Exchange files never set it.
    id: EntityId,
    pub name: String,
    pub tool: Tool,
    // The source name in the preset chooses the original brush engine
    // even if the display name needs a suffix on this machine.
    preset: Arc<BrushPreset>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Package {
    pub rows: Vec<Row>,
    art: BTreeMap<ContentHash, Art>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Installed {
    pub added: usize,
    pub renamed: usize,
    pub skipped: usize,
    pub saved: bool,
}

fn invalid() -> String {
    tr!("brush-share-invalid")
}

fn large() -> String {
    tr!("brush-share-large")
}

fn missing(name: &str) -> String {
    tr!("brush-share-missing", name = name)
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
}

fn paint_tool(tool: Tool, name: &str) -> bool {
    match tool {
        Tool::Blend => crate::brush::engine::builtin("blend", name).is_some(),
        Tool::Figure => false,
        _ => tool.paints(),
    }
}

/// Inspecting a file does not change the palette or register its images.
pub(crate) fn inspect(bytes: &[u8]) -> Result<Package, String> {
    let package = file::decode(bytes)?;
    if package.rows.is_empty() {
        return Err(invalid());
    }
    Ok(package)
}

pub(crate) fn export(rows: &[SubTool]) -> Result<Vec<u8>, String> {
    if rows.is_empty() {
        return Err(invalid());
    }
    if rows.len() > MAX_ROWS {
        return Err(large());
    }
    let mut package = Package::default();
    let mut tips = BTreeMap::new();
    for sub in rows {
        package.push(sub, &mut tips)?;
    }
    file::encode(&package)
}

impl Package {
    fn push(&mut self, sub: &SubTool, tips: &mut BTreeMap<u32, ContentHash>) -> Result<(), String> {
        let source = sub
            .shared_brush
            .as_ref()
            .map_or(sub.name.as_str(), |b| b.preset.name.as_str());
        if !paint_tool(sub.tool, source) {
            return Err(tr!("brush-share-unsupported", name = sub.name.as_str()));
        }
        if sub.tip.shape_count as usize > MAX_TIPS
            || sub
                .brush_rows
                .preset
                .as_ref()
                .is_some_and(|r| r.tips.len() > MAX_TIPS)
        {
            return Err(large());
        }
        let mut refs = Vec::new();
        for id in tips_of(sub) {
            let hash = if let Some(&known) = tips.get(&id) {
                known
            } else {
                let shape = crate::brush::shape(id).ok_or_else(|| missing(&sub.name))?;
                let hash = art::shape_hash(&shape)?;
                self.art.entry(hash).or_insert(Art::Tip(shape));
                tips.insert(id, hash);
                hash
            };
            refs.push(PictureRef::Hash(hash));
        }
        // Preserve the original representation and any unknown fields
        // on an unchanged brush. Materializing a legacy image pipe uses
        // explicit ordered rows on this machine instead of adjacent IDs.
        if let Some(installation) = &sub.shared_brush {
            let mut saved = Row {
                id: installation.id,
                tool: sub.tool,
                name: sub.name.clone(),
                preset: installation.preset.clone(),
            };
            let ids: BTreeMap<_, _> = tips_of(sub)
                .into_iter()
                .filter_map(|id| Some((*tips.get(&id)?, id)))
                .collect();
            if saved
                .materialize(&ids)
                .as_ref()
                .is_ok_and(|known| known == sub)
            {
                saved.id = EntityId::NIL;
                return self.add_row(saved);
            }
        }
        let mut preset = to_preset(sub).ok_or_else(invalid)?;
        if let TipSource::Images { pictures, .. } = &mut preset.tip {
            *pictures = refs;
        } else if sub.tip.shape != 0 || !refs.is_empty() {
            return Err(missing(&sub.name));
        }
        preset.name = source.to_owned();
        // A name in this text would otherwise resolve to a local image
        // during loading. Only the ordered content references are portable.
        let tip = Tip {
            shape: 0,
            shape_count: 1,
            ..sub.tip
        };
        put(&mut preset, field::TIP, tip.to_text().into_bytes());
        put(&mut preset, field::TIPS, Vec::new());
        put(
            &mut preset,
            STYLE,
            vec![
                sub.kind,
                u8::from(sub.brush_rows.preset.is_some()),
                u8::from(sub.behaviours.is_some()),
            ],
        );
        let row = Row {
            id: EntityId::NIL,
            tool: sub.tool,
            name: sub.name.clone(),
            preset: Arc::new(preset),
        };
        self.add_row(row)
    }

    fn add_row(&mut self, row: Row) -> Result<(), String> {
        for (hash, _) in row.maps() {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.art.entry(hash) {
                let picture =
                    crate::material_props::paper(&hash).ok_or_else(|| missing(&row.name))?;
                slot.insert(Art::Map(picture));
            }
        }
        if self.art.len() > MAX_ASSETS {
            return Err(large());
        }
        self.rows.push(row);
        Ok(())
    }

    fn needed(&self) -> BTreeSet<ContentHash> {
        self.rows
            .iter()
            .flat_map(|row| {
                row.tips()
                    .chain(row.maps().into_iter().map(|(hash, _)| hash))
            })
            .collect()
    }

    fn prune(&mut self, pinned: &BTreeSet<ContentHash>) {
        let mut needed = self.needed();
        needed.extend(pinned.iter().copied());
        self.art.retain(|hash, _| needed.contains(hash));
    }

    /// Publish each verified picture once per role, independent of the
    /// number of ordered references to it in a dual stamp.
    fn maps(&self) -> BTreeMap<(ContentHash, bool), &str> {
        let mut unique = BTreeMap::new();
        for row in &self.rows {
            for key in row.maps() {
                unique.entry(key).or_insert(row.name.as_str());
            }
        }
        unique
    }

    fn register_maps(&self) {
        for ((hash, paper), name) in self.maps() {
            if let Some(Art::Map(picture)) = self.art.get(&hash) {
                crate::material_props::install_brush_picture(name, hash, picture, paper);
            }
        }
    }

    fn register_tips(
        &self,
        commit: impl FnOnce() -> Result<(), String>,
    ) -> Result<BTreeMap<ContentHash, u32>, String> {
        let (hashes, shapes): (Vec<_>, Vec<_>) = self
            .art
            .iter()
            .filter_map(|(&hash, art)| {
                if let Art::Tip(shape) = art {
                    Some((hash, shape.clone()))
                } else {
                    None
                }
            })
            .unzip();
        let ids = crate::brush::legacy::install_shapes_after(&shapes, missing, commit)?;
        Ok(hashes.into_iter().zip(ids).collect())
    }
}

impl Row {
    /// Match the effective setting, including a built-in whose brush
    /// behaviours have never been overridden in Sub Tool Detail.
    pub(crate) fn all_layers(&self) -> bool {
        Behaviours::from_preset(&self.preset).all_layers
            || (self.tool == Tool::Eraser
                && matches!(self.preset.extra(STYLE), Some([_, _, 0]))
                && crate::brush::engine::builtin("eraser", &self.preset.name)
                    .is_some_and(|p| Behaviours::from_preset(&p).all_layers))
    }

    fn tips(&self) -> impl Iterator<Item = ContentHash> + '_ {
        let pictures: &[PictureRef] = match &self.preset.tip {
            TipSource::Round => &[],
            TipSource::Images { pictures, .. } => pictures,
        };
        pictures.iter().filter_map(|picture| match picture {
            PictureRef::Hash(hash) => Some(*hash),
            PictureRef::Named(_) => None,
        })
    }

    /// The same coverage may serve both as a paper and as a dual stamp.
    fn maps(&self) -> Vec<(ContentHash, bool)> {
        Self::preset_maps(&self.preset)
    }

    fn preset_maps(preset: &BrushPreset) -> Vec<(ContentHash, bool)> {
        let settings = Behaviours::from_preset(preset);
        let mut maps = Vec::new();
        if let Some(texture) = settings.texture
            && let PaperChoice::Picture(hash) = texture.paper
        {
            maps.push((hash, true));
        }
        if let Some(dual) = settings.dual {
            maps.extend(dual.pictures.into_iter().map(|hash| (hash, false)));
        }
        maps
    }

    fn check(&self, art: &BTreeMap<ContentHash, Art>) -> Result<(), String> {
        let p = &self.preset;
        if !valid_name(&self.name)
            || !valid_name(&p.name)
            || p.extra.len() > 256
            || p.dynamics.len() > 128
            || p.params.len() > 256
            || !paint_tool(self.tool, &p.name)
            || !matches!(p.extra(STYLE), Some([_, 0..=1, 0..=1]))
            || !matches!(p.extra(field::MODE), Some([_]))
            || !matches!(p.extra(field::TIPS), Some([]))
            || p.params
                .values()
                .any(|x| !x.is_finite() || x.abs() > 1_000_000.)
            || p.input.stabilization > 100
            || p.input.post_correction > 100
            || p.texture
                .as_ref()
                .is_some_and(|t| !t.scale.is_finite() || !t.rotation.is_finite())
            || p.mix.as_ref().is_some_and(|m| {
                [m.amount, m.blur, m.pull, m.load]
                    .iter()
                    .any(|x| !x.is_finite())
            })
            || p.dynamics
                .iter()
                .any(|d| !d.min.is_finite() || !d.max.is_finite())
        {
            return Err(invalid());
        }
        let saved = text(p, field::TIP).ok_or_else(invalid)?;
        if saved.len() > 8192
            || saved.split(';').any(|item| {
                item.starts_with("shape=")
                    || item
                        .split_once('=')
                        .and_then(|(_, s)| s.parse::<f32>().ok())
                        .is_some_and(|x| !x.is_finite() || x.abs() > 1_000_000.)
            })
        {
            return Err(invalid());
        }
        let tip = Tip::from_text(saved);
        if tip.shape != 0
            || tip.shape_count != 1
            || !(0.0..=10000.).contains(&tip.size)
            || !(0.0..=1.).contains(&tip.opacity)
            || tip.to_text() != saved
        {
            return Err(invalid());
        }
        if let TipSource::Images { pictures, .. } = &p.tip
            && (pictures.is_empty()
                || pictures.len() > MAX_TIPS
                || self.tips().count() != pictures.len())
        {
            return Err(invalid());
        }
        if let Some(texture) = Behaviours::from_preset(p).texture
            && let PaperChoice::Builtin(name) = texture.paper
            && !sue_brush::texture::BUILTIN.contains(&name.as_str())
        {
            return Err(missing(&self.name));
        }
        let maps = self.maps();
        if maps.len() > MAX_TIPS + 1 {
            return Err(large());
        }
        if self
            .tips()
            .any(|hash| !matches!(art.get(&hash), Some(Art::Tip(_))))
            || maps
                .iter()
                .any(|(hash, _)| !matches!(art.get(hash), Some(Art::Map(_))))
        {
            return Err(missing(&self.name));
        }
        Ok(())
    }

    fn materialize(&self, tips: &BTreeMap<ContentHash, u32>) -> Result<SubTool, String> {
        let mut sub = from_preset(self.tool, &self.preset);
        let Some(&[kind, has_rows, has_behaviours]) = self.preset.extra(STYLE) else {
            return Err(invalid());
        };
        sub.kind = kind;
        sub.shared_brush = Some(crate::tools::SharedBrush {
            id: self.id,
            preset: self.preset.clone(),
        });
        sub.name.clone_from(&self.name);
        let mut ids = Vec::new();
        for hash in self.tips() {
            let id = *tips.get(&hash).ok_or_else(|| missing(&self.name))?;
            ids.push(id);
        }
        if let Some(id) = ids.first() {
            sub.tip.shape = *id;
        }
        if ids.len() > 1 {
            if let Some(preset) = &mut sub.brush_rows.preset {
                preset.tips = ids;
            }
        } else if has_rows == 0 {
            sub.brush_rows.preset = None;
        }
        if has_behaviours == 0 {
            // "No overrides" referred to the sending version's defaults.
            // Keep those defaults if the receiving brush has since changed.
            let saved = sub.behaviours.take();
            if let Some(original) = saved
                && original != crate::canvas::engine::behaviours_of(&sub)
            {
                sub.behaviours = Some(original);
            }
        }
        Ok(sub)
    }
}
