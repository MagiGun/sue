//! Keep a deletion review tied to the files it actually described.

use super::{Entry, IMAGE, Library, MaterialKinds, Source, Stamp, TIP};
use crate::material_props::MaterialProps;
use std::path::{Path, PathBuf};
use sue_core::{
    EntityId, ReversibleTransaction,
    txn::{Batch, DespawnEntity},
};
use sue_platform::fs;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Removal {
    pub entries: Vec<Entry>,
    pub labels: Vec<String>,
    files: Vec<(PathBuf, Option<Stamp>)>,
}

fn fingerprint(path: &Path) -> Result<Option<Stamp>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::project::Destination::capture(path)
            .and_then(|file| file.fingerprint(path, || Ok(())))
            .map_err(|e| e.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        match fs::read(path) {
            Ok(buf) => Ok(Some(Stamp::of_bytes(&buf))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

fn changed() -> String {
    tr!("material-pick-again")
}

impl Removal {
    pub(crate) fn review(entries: Vec<Entry>, kinds: &MaterialKinds) -> Result<Self, String> {
        let mut files = Vec::new();
        let mut labels = Vec::new();
        if entries.is_empty() {
            return Err(changed());
        }
        for entry in &entries {
            let mat = &entry.material;
            let Source::File(path) = &mat.source else {
                return Err(changed());
            };
            let stamp = fingerprint(path)?.ok_or_else(changed)?;
            files.push((path.clone(), Some(stamp)));
            if matches!(mat.kind.as_str(), IMAGE | TIP)
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                let props = MaterialProps::path_for(path);
                let stamp = fingerprint(&props)?;
                files.push((props, stamp));
            }
            let kind = kinds
                .get(&mat.kind)
                .map_or_else(|| mat.kind.clone(), |k| crate::localize(&k.name));
            labels.push(format!("{kind} / {}", mat.name));
        }
        Ok(Self {
            entries,
            labels,
            files,
        })
    }

    /// Recheck after the dialog and move the files aside only while
    /// committing the library change. A competing writer cancels both.
    pub(crate) fn apply(&self, library: &mut Library) -> Result<(), String> {
        for (path, stamp) in &self.files {
            if &fingerprint(path)? != stamp {
                return Err(changed());
            }
        }
        let mut changes = Batch::new(tr!("material-pack-data-history"));
        for entry in &self.entries {
            if library.material(entry.id) != Some(&entry.material) {
                return Err(changed());
            }
            changes.push(Box::new(DespawnEntity::new(entry.id)));
        }
        let mut moved = Vec::new();
        let commit = (|| {
            for (path, stamp) in &self.files {
                if stamp.is_none() {
                    continue;
                }
                let temp = path.with_file_name(format!(".sue-remove-{}.pending", EntityId::new()));
                if fs::exists(&temp) {
                    return Err(changed());
                }
                fs::rename(path, &temp).map_err(|e| e.to_string())?;
                moved.push((path, temp));
            }
            changes
                .apply(&mut library.arena)
                .map_err(|e| e.to_string())?;
            if let Err(error) = library.save() {
                let _ = changes.revert(&mut library.arena);
                return Err(error);
            }
            Ok(())
        })();
        if let Err(error) = commit {
            let mut failed = None;
            for (path, temp) in moved.into_iter().rev() {
                if fs::exists(path) || fs::rename(&temp, path).is_err() {
                    failed = Some(temp);
                }
            }
            return Err(failed.map_or(error, |path| {
                tr!("material-kept-copy", name = path.display().to_string())
            }));
        }
        library
            .materials
            .retain(|(id, _)| !self.entries.iter().any(|e| e.id == *id));
        library.history = sue_core::UndoStack::new();
        let mut failed = None;
        for (_, temp) in moved {
            if fs::remove_file(&temp).is_err() {
                failed = Some(temp);
            }
        }
        if let Some(path) = failed {
            return Err(tr!("material-kept-copy", name = path.display().to_string()));
        }
        Ok(())
    }
}
