//! Publish only the selected rows. Each file is created exclusively, and
//! an unsuccessful installation rolls back its own writes. Session brush
//! registrations become visible only once the library has been saved.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sue_core::txn::{Batch, SetProperty, SpawnEntity};
use sue_core::{Arena, EntityId, ReversibleTransaction, UndoStack, Value};
use sue_platform::fs;

use super::super::{FAVORITE_KEY, KIND_KEY, TAGS_KEY, new_material, same_file, scan_pngs, tags_of};
use super::{
    Decision, Installed, Item, Library, MaterialProps, Pack, TIP, changed, invalid, keep, review,
    write_error,
};
use crate::brush::{TipShape, legacy::install_shapes_after};
use crate::vector::BrushPicture;

#[derive(Default)]
struct Brushes {
    tips: Vec<Arc<TipShape>>,
    papers: Vec<(String, BrushPicture)>,
}

impl Brushes {
    fn prepare(&mut self, item: &Item) -> Result<(), String> {
        if item.kind != TIP && !item.paper {
            return Ok(());
        }
        let tile = sue_io::decode_png(&item.png).map_err(|_| invalid())?.tile;
        let (name, pixels) = (item.installed_name(), tile.bytes().ok_or_else(invalid)?);
        let (w, h) = (tile.width(), tile.height());
        if item.kind == TIP {
            let shape = TipShape::from_imported_rgba(name, pixels, w, h).ok_or_else(invalid)?;
            self.tips.push(Arc::new(shape));
        }
        if item.paper {
            let shape = TipShape::from_rgba(name, pixels, w, h).ok_or_else(invalid)?;
            let picture = BrushPicture::of_shape(&shape).ok_or_else(invalid)?;
            self.papers.push((name.to_owned(), picture));
        }
        Ok(())
    }
}

/// Remember only the files we successfully created. If another writer
/// subsequently changed one, it no longer belongs to our rollback.
#[derive(Default)]
struct Created<'a> {
    files: Vec<(PathBuf, &'a Item, bool)>,
}

impl<'a> Created<'a> {
    fn add(&mut self, folder: &Path, item: &'a Item) -> Result<(), String> {
        let dir = keep(&item.kind).ok_or_else(invalid)?.dir();
        let path = folder
            .join(dir)
            .join(format!("{}.png", item.installed_name()));
        let sidecar = MaterialProps::path_for(&path);
        if fs::exists(&sidecar) {
            return Err(changed());
        }
        fs::write_new(&path, &item.png).map_err(write_error)?;
        self.files.push((path, item, false));
        let props = item.props();
        if props != MaterialProps::default() {
            fs::write_new(&sidecar, props.to_text().as_bytes()).map_err(write_error)?;
            self.files.push((sidecar, item, true));
        }
        Ok(())
    }

    fn rollback(self) {
        for (path, item, sidecar) in self.files.into_iter().rev() {
            let owned = if sidecar {
                same_file(&path, item.props().to_text().as_bytes())
            } else {
                same_file(&path, &item.png)
            };
            if owned {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn metadata(changes: &mut Batch<Arena>, library: &Library, id: EntityId, item: &Item) {
    let current = library.arena.get_by_id(id).ok();
    if item.favorite
        && !current
            .and_then(|e| e.property(FAVORITE_KEY))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        changes.push(Box::new(SetProperty::new(
            id,
            FAVORITE_KEY,
            Value::Bool(true),
        )));
    }
    if !item.tags.is_empty() {
        let mut tags = current
            .and_then(|e| e.property(TAGS_KEY))
            .and_then(Value::as_str)
            .map(tags_of)
            .unwrap_or_default();
        let before = tags.len();
        review::merge_tags(&mut tags, &item.tags);
        if tags.len() != before {
            changes.push(Box::new(SetProperty::new(
                id,
                TAGS_KEY,
                Value::Text(tags.join(", ")),
            )));
        }
    }
}

fn publish(
    library: &mut Library,
    folder: &Path,
    selected: &[&Item],
    report: &mut Installed,
) -> Result<(), String> {
    // The web store canonicalizes relative paths when listing a folder.
    // Build the same source keys a fresh Library::scan will use.
    let mut found = HashMap::new();
    let mut scanned = HashSet::new();
    for item in selected.iter().filter(|item| item.target.is_none()) {
        if !scanned.insert(&item.kind) {
            continue;
        }
        let dir = keep(&item.kind).ok_or_else(invalid)?.dir();
        for material in scan_pngs(Some(folder.join(dir)), &item.kind) {
            found.insert((material.kind.clone(), material.name.clone()), material);
        }
    }
    let label = tr!("material-pack-data-history");
    let mut additions = Batch::new(&label);
    let mut changes = Batch::new(label);
    let mut registered = Vec::new();
    for item in selected {
        let id = if let Some(id) = item.target {
            report.merged += 1;
            id
        } else {
            let key = (item.kind.clone(), item.installed_name().to_owned());
            let material = found.remove(&key).ok_or_else(changed)?;
            let entity =
                new_material(&material, material.key()).with_property(KIND_KEY, item.kind.clone());
            let id = entity.id();
            additions.push(Box::new(SpawnEntity::new(entity)));
            registered.push((id, material));
            report.added += 1;
            id
        };
        metadata(&mut changes, library, id, item);
        report.ids.push(id);
    }

    // Like a normal scan, durable files own their local identities.
    // Undo concerns tags and favorites, never deletion of user files.
    let mut pending = UndoStack::new();
    if !additions.is_empty() {
        pending
            .apply(&mut library.arena, additions)
            .map_err(|e| e.to_string())?;
    }
    if let Err(error) = changes.apply(&mut library.arena) {
        let _ = pending.undo(&mut library.arena);
        return Err(error.to_string());
    }
    if let Err(error) = library.save() {
        let _ = changes.revert(&mut library.arena);
        let _ = pending.undo(&mut library.arena);
        return Err(error);
    }
    library.materials.extend(registered);
    if !changes.is_empty() {
        library.history.record(changes);
    }
    Ok(())
}

pub(super) fn apply(
    pack: &Pack,
    library: &mut Library,
    selected: &[usize],
) -> Result<Installed, String> {
    let mut report = Installed {
        skipped: pack.items.len(),
        ..Installed::default()
    };
    let mut wanted = vec![false; pack.items.len()];
    for &index in selected {
        *wanted.get_mut(index).ok_or_else(invalid)? = true;
    }
    if !pack
        .items
        .iter()
        .enumerate()
        .any(|(i, item)| wanted[i] && item.selectable())
    {
        return Ok(report);
    }
    if library.folder != pack.folder {
        return Err(changed());
    }
    let folder = library
        .folder
        .clone()
        .ok_or_else(|| tr!("material-pack-data-folder"))?;
    let mut current = pack.items.clone();
    review::plan(&mut current, library);
    let mut rows = Vec::new();
    let mut brushes = Brushes::default();
    for (i, item) in pack.items.iter().enumerate() {
        if !wanted[i] || !item.selectable() || current[i].decision == Decision::Duplicate {
            continue;
        }
        if current[i].decision != item.decision || current[i].target != item.target {
            return Err(changed());
        }
        if item.target.is_none() {
            brushes.prepare(item)?;
        }
        rows.push(item);
    }
    if rows.is_empty() {
        return Ok(report);
    }

    let mut created = Created::default();
    let result = install_shapes_after(
        &brushes.tips,
        |_| changed(),
        || {
            for item in &rows {
                if item.target.is_none() {
                    created.add(&folder, item)?;
                }
            }
            publish(library, &folder, &rows, &mut report)
        },
    );
    if let Err(error) = result {
        created.rollback();
        return Err(error);
    }
    for (name, picture) in brushes.papers {
        crate::material_props::install_brush_picture(&name, picture.hash(), &picture, true);
    }
    report.skipped -= report.ids.len();
    Ok(report)
}
