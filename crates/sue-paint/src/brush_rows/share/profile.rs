//! The installed rows are profile data. The existing palette layout
//! keeps their positions, and Save as Default still owns local edits.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::{ErrorKind, Read};
use std::path::Path;
use sue_core::EntityId;
use sue_model::brush::ContentHash;
use sue_platform::fs::project::{self, Stamp};
use sue_wm::AppletContext;

use super::{Art, Installed, MAX_BYTES, Package, Row, field, file, invalid, large, names, text};
use crate::brush_rows::Kept;
use crate::studio::SuePaint;
use crate::tools::Toolbox;

const FILE: &str = "installed-brushes.suebrush";

#[derive(Default, Debug)]
pub(in crate::brush_rows) struct Shelf {
    loaded: bool,
    blocked: bool,
    stamp: Option<Stamp>,
    tips: BTreeMap<ContentHash, u32>,
    pinned: BTreeSet<ContentHash>,
    labels: Option<u64>,
    failed_labels: Option<u64>,
    package: Package,
}

fn read(folder: &Path) -> Result<Option<Vec<u8>>, String> {
    let path = folder.join(FILE);
    // On web open() copies the whole virtual file before take() runs.
    let size = match sue_platform::fs::metadata(&path) {
        Ok(meta) if meta.len() > MAX_BYTES as u64 => return Err(large()),
        Ok(meta) => meta.len() as usize,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::with_capacity(size);
    match sue_platform::fs::open(path) {
        Ok(file) => file
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if bytes.len() > MAX_BYTES {
        return Err(large());
    }
    Ok(Some(bytes))
}

impl Shelf {
    fn save(&mut self, folder: Option<&Path>, package: Package) -> Result<bool, String> {
        if self.blocked {
            return Err(tr!("brush-share-profile"));
        }
        // Preflight the *combined* shelf, even on a temporary profile.
        // No tips, papers or dual stamps enter their pickers until the
        // names are clear and the conditional write succeeds.
        let bytes = file::encode(&package)?;
        if let Some(folder) = folder {
            sue_platform::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let tips = package.register_tips(|| {
            if let Some(folder) = folder {
                project::write_if_unchanged(&folder.join(FILE), self.stamp, &bytes).map_err(
                    |error| {
                        if error.kind() == ErrorKind::AlreadyExists {
                            tr!("brush-share-profile")
                        } else {
                            error.to_string()
                        }
                    },
                )?;
            }
            Ok(())
        })?;
        if folder.is_some() {
            self.stamp = Some(Stamp::of_bytes(&bytes));
        }
        package.register_maps();
        self.package = package;
        self.tips = tips;
        self.labels = None;
        Ok(folder.is_some())
    }

    pub(super) fn open(
        &mut self,
        folder: Option<&Path>,
        tools: &mut Toolbox,
    ) -> Result<(), String> {
        self.loaded = true;
        let Some(folder) = folder else { return Ok(()) };
        let Some(bytes) = read(folder)? else {
            return Ok(());
        };
        let mut package = file::decode_shelf(&bytes)?;
        self.stamp = Some(Stamp::of_bytes(&bytes));
        drop(bytes);
        let mut seen = BTreeSet::new();
        let mut repaired = false;
        for row in &mut package.rows {
            if row.id.is_nil() || !seen.insert(row.id) {
                row.id = EntityId::new();
                seen.insert(row.id);
                repaired = true;
            }
        }
        let original: Vec<_> = package.rows.iter().map(|row| row.name.clone()).collect();
        names::repair(tools, &[], &mut package.rows);
        repaired |= package
            .rows
            .iter()
            .zip(original)
            .any(|(row, old)| row.name != old);

        // Persist local IDs for legacy rows once. Even if the profile
        // became read-only, keep its existing brushes available to paint.
        let mut repair_result = Ok(());
        if repaired {
            repair_result = self.save(Some(folder), package.clone()).map(|_| ());
        }
        if !repaired || repair_result.is_err() {
            self.tips = package.register_tips(|| Ok(()))?;
            package.register_maps();
            self.package = package;
        }
        for row in &self.package.rows {
            tools.add_sub_unpicked(row.materialize(&self.tips)?);
        }
        repair_result
    }

    /// Defaults and registered shapes in the other brush library store
    /// tip names and map hashes only. They can borrow from any installation,
    /// even after the user removes its last visible palette row.
    pub(in crate::brush_rows) fn pin_defaults(&mut self, kept: &Kept) {
        self.pinned.clear();
        if self.package.art.is_empty() {
            return;
        }
        let mut names = BTreeSet::new();
        let mut maps: BTreeSet<_> = self.package.maps().into_keys().collect();
        for preset in kept.defaults.values().chain(&kept.shapes) {
            if let Some(tip) = text(preset, field::TIP)
                && let Some(name) = tip.split(';').find_map(|part| part.strip_prefix("shape="))
            {
                names.insert(name);
            }
            if let Some(tips) = text(preset, field::TIPS) {
                names.extend(tips.lines());
            }
            for (hash, paper) in Row::preset_maps(preset) {
                if let Some(Art::Map(picture)) = self.package.art.get(&hash) {
                    self.pinned.insert(hash);
                    if maps.insert((hash, paper)) {
                        crate::material_props::install_brush_picture(
                            &preset.name,
                            hash,
                            picture,
                            paper,
                        );
                    }
                }
            }
        }
        for (hash, art) in &self.package.art {
            if let Art::Tip(shape) = art
                && names.contains(shape.name.as_str())
            {
                self.pinned.insert(*hash);
            }
        }
    }

    pub(in crate::brush_rows) fn pin_all(&mut self) {
        self.pinned.extend(self.package.art.keys().copied());
    }

    fn signature(tools: &Toolbox) -> u64 {
        // This runs while drawing. Hash the palette once and avoid
        // allocating labels or consulting the registry on unchanged frames.
        let mut labels = std::collections::hash_map::DefaultHasher::new();
        for sub in tools.slots().iter().flat_map(|slot| slot.subs()) {
            (
                sub.tool.id(),
                sub.shared_brush.as_ref().map(|source| source.id),
                &sub.name,
            )
                .hash(&mut labels);
        }
        labels.finish()
    }

    /// Follow a local row by ID across drag-and-drop and renames. A
    /// duplicate gets its own snapshot of the settings as copied.
    pub(super) fn follow(
        &mut self,
        folder: Option<&Path>,
        tools: &mut Toolbox,
    ) -> Result<(), String> {
        let now = Self::signature(tools);
        if self.labels == Some(now) {
            return Ok(());
        }
        let mut by_id: BTreeMap<_, _> = tools
            .slots()
            .iter()
            .flat_map(|slot| slot.subs())
            .filter_map(|sub| Some((sub.shared_brush.as_ref()?.id, sub)))
            .collect();
        let mut package = self.package.clone();
        package.rows.retain_mut(|row| {
            let Some(sub) = by_id.remove(&row.id) else {
                return false;
            };
            row.name.clone_from(&sub.name);
            true
        });
        package.prune(&self.pinned);
        let mut tips = BTreeMap::new();
        for (id, sub) in by_id {
            if package.rows.len() >= super::MAX_ROWS {
                return Err(large());
            }
            package.push(sub, &mut tips)?;
            package.rows.last_mut().ok_or_else(invalid)?.id = id;
        }
        names::repair(tools, &self.package.rows, &mut package.rows);
        if !package.rows.iter().map(|row| (row.id, &row.name)).eq(self
            .package
            .rows
            .iter()
            .map(|row| (row.id, &row.name)))
        {
            self.save(folder, package)?;
        }
        let saved: BTreeMap<_, _> = self.package.rows.iter().map(|row| (row.id, row)).collect();
        for sub in tools.every_sub_mut() {
            if let Some(source) = &mut sub.shared_brush
                && let Some(row) = saved.get(&source.id)
            {
                sub.name.clone_from(&row.name);
                source.preset = row.preset.clone();
            }
        }
        self.labels = Some(Self::signature(tools));
        Ok(())
    }

    pub(super) fn add(
        &mut self,
        folder: Option<&Path>,
        tools: &mut Toolbox,
        source: &Package,
    ) -> Result<Installed, String> {
        if self.blocked {
            return Err(tr!("brush-share-profile"));
        }
        self.follow(folder, tools)?;
        let mut report = Installed {
            saved: folder.is_some(),
            ..Default::default()
        };
        let mut next = self.package.clone();
        let first = next.rows.len();
        // Reserve exact labels before matching renamed copies. Otherwise
        // importing [B, A] over A can spend the same local row twice.
        let mut matched = BTreeSet::new();
        let mut exact = BTreeSet::new();
        for (index, row) in source.rows.iter().enumerate() {
            row.check(&source.art)?;
            if self.package.rows.iter().any(|known| {
                known.tool == row.tool
                    && known.name == row.name
                    && known.preset == row.preset
                    && matched.insert(known.id)
            }) {
                exact.insert(index);
            }
        }
        for (index, row) in source.rows.iter().enumerate() {
            // Count existing copies once each. Two deliberately named
            // copies with the same settings can travel in one group,
            // while a repeat installation still skips the whole group.
            if exact.contains(&index)
                || self.package.rows.iter().any(|known| {
                    known.tool == row.tool && known.preset == row.preset && matched.insert(known.id)
                })
                || next.rows[first..].iter().any(|known| {
                    known.tool == row.tool && known.name == row.name && known.preset == row.preset
                })
                || tools
                    .slots()
                    .iter()
                    .flat_map(|slot| slot.subs())
                    .filter(|sub| {
                        sub.shared_brush.is_none() && sub.tool == row.tool && sub.name == row.name
                    })
                    .any(|sub| {
                        let mut candidate = Package::default();
                        candidate.push(sub, &mut Default::default()).is_ok()
                            && candidate.rows[0].preset == row.preset
                    })
            {
                report.skipped += 1;
                continue;
            }
            let mut new = row.clone();
            // The incoming file can itself be a profile. Its local
            // IDs never get to claim another user's saved defaults.
            new.id = EntityId::new();
            next.rows.push(new);
        }
        report.added = next.rows.len() - self.package.rows.len();
        if report.added == 0 {
            return Ok(report);
        }
        for (hash, art) in &source.art {
            next.art.entry(*hash).or_insert_with(|| art.clone());
        }
        next.prune(&self.pinned);
        let previous: Vec<_> = next.rows[first..]
            .iter()
            .map(|row| row.name.clone())
            .collect();
        names::repair(tools, &self.package.rows, &mut next.rows);
        report.renamed = next.rows[first..]
            .iter()
            .zip(previous)
            .filter(|(row, name)| &row.name != name)
            .count();
        report.saved = self.save(folder, next)?;
        let added = &self.package.rows[first..];
        for (index, row) in added.iter().enumerate() {
            let sub = row.materialize(&self.tips)?;
            if index + 1 == added.len() && !row.all_layers() {
                tools.add_sub(sub);
            } else {
                tools.add_sub_unpicked(sub);
            }
        }
        Ok(report)
    }
}

impl SuePaint {
    /// Run before applying the profile's tool layout so its names resolve.
    pub(crate) fn load_shared_brushes(&mut self, cx: &mut AppletContext<'_>) {
        if self.brush_work.shared.loaded {
            return;
        }
        let folder = crate::colorsets::folder(cx);
        if let Err(error) = self
            .brush_work
            .shared
            .open(folder.as_deref(), &mut self.toolbox)
        {
            self.brush_work.shared.blocked = true;
            cx.fail(tr!(
                "cannot-read-the-kept-brushes",
                error = crate::why(&error)
            ));
        }
    }

    pub(in crate::brush_rows) fn follow_shared_brushes(&mut self, cx: &mut AppletContext<'_>) {
        let shelf = &mut self.brush_work.shared;
        if shelf.blocked || shelf.package.rows.is_empty() {
            return;
        }
        let folder = crate::colorsets::folder(cx);
        if let Some(failed) = shelf.failed_labels {
            if failed == Shelf::signature(&self.toolbox) {
                return;
            }
            shelf.failed_labels = None;
        }
        if let Err(error) = shelf.follow(folder.as_deref(), &mut self.toolbox) {
            // One invalid duplicate (for example, one over the shelf
            // size limit) must not disable subsequent deletes or renames.
            shelf.failed_labels = Some(Shelf::signature(&self.toolbox));
            cx.fail(tr!("cannot-keep-the-brushes", error = crate::why(&error)));
        }
    }

    pub(in crate::brush_rows) fn reset_shared_brush(&mut self) -> bool {
        let sub = self.toolbox.current_mut();
        let Some(source) = sub.shared_brush.as_ref() else {
            return false;
        };
        let row = Row {
            name: sub.name.clone(),
            tool: sub.tool,
            id: source.id,
            preset: source.preset.clone(),
        };
        let shelf = &self.brush_work.shared;
        if let Ok(mut original) = row.materialize(&shelf.tips) {
            original.hidden = std::mem::take(&mut sub.hidden);
            *sub = original;
        }
        true
    }
}

pub(crate) fn install(
    paint: &mut SuePaint,
    cx: &mut AppletContext<'_>,
    package: &Package,
) -> Result<Installed, String> {
    if package.rows.is_empty() {
        return Err(invalid());
    }
    paint.load_shared_brushes(cx);
    let folder = crate::colorsets::folder(cx);
    let report = paint
        .brush_work
        .shared
        .add(folder.as_deref(), &mut paint.toolbox, package)?;
    let kept = &paint.brush_work.kept;
    if report.added > 0 && (!kept.defaults.is_empty() || !kept.shapes.is_empty()) {
        paint.brush_work.shared.pin_defaults(kept);
    }
    Ok(report)
}
