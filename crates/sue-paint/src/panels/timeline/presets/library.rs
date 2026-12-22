//! The local library has its own one-step undo. Saving or renaming a
//! reusable motion does not dirty the drawing or change its history.

use super::*;
use crate::anim::motion::presets::{self, FILE_LIMIT, LIBRARY_LIMIT};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use sue_platform::fs;

const FILE: &str = "motion_presets.suemotions";

pub(super) struct Change {
    pub(super) before: Option<Preset>,
    pub(super) after: Option<Preset>,
}

impl Change {
    pub(super) fn add(preset: Preset) -> Self {
        Self {
            before: None,
            after: Some(preset),
        }
    }

    pub(super) fn name(&self) -> String {
        self.after
            .as_ref()
            .or(self.before.as_ref())
            .map(|preset| preset.name.clone())
            .unwrap_or_default()
    }

    fn apply(&self, library: &mut PresetLibrary) -> Result<(), String> {
        if self
            .before
            .as_ref()
            .is_some_and(|old| library.get(&old.target, &old.name) != Some(old))
        {
            return Err(tr!("motion-library-changed"));
        }
        if self
            .after
            .as_ref()
            .is_some_and(|new| library.get(&new.target, &new.name).is_some())
        {
            return Err(tr!("motion-name-taken"));
        }
        if let Some(old) = &self.before {
            library.remove(&old.target, &old.name);
        }
        if let Some(new) = &self.after {
            library.add(new.clone());
        }
        Ok(())
    }

    fn reverse(self) -> Self {
        Self {
            before: self.after,
            after: self.before,
        }
    }
}

fn path(cx: &AppletContext<'_>) -> Result<PathBuf, String> {
    crate::colorsets::folder(cx)
        .map(|folder| folder.join(FILE))
        .ok_or_else(|| tr!("sue-paint-has-no-data-folder"))
}

fn bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read(path: &Path) -> Result<PresetLibrary, String> {
    match bounded(path, LIBRARY_LIMIT) {
        Ok(bytes) => presets::read_library(&bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PresetLibrary::new()),
        Err(error) => Err(tr!("motion-file-error", error = error.to_string())),
    }
}

pub(super) fn load(cx: &AppletContext<'_>) -> Result<PresetLibrary, String> {
    read(&path(cx)?)
}

/// Reload just before writing. Keep unrelated presets added since the
/// dialog opened and reject edits to an entry another instance changed.
fn update(path: &Path, change: &Change) -> Result<(), String> {
    let mut library = read(path)?;
    change.apply(&mut library)?;
    let bytes = presets::library_bytes(&library)?;
    fs::write_atomic(path, &bytes)
        .map_err(|error| tr!("motion-file-error", error = error.to_string()))
}

pub(super) fn commit(cx: &AppletContext<'_>, change: &Change) -> Result<(), String> {
    update(&path(cx)?, change)
}

pub(super) fn available(library: &PresetLibrary, target: &str, proposed: &str) -> String {
    let base: String = proposed
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let base = if base.trim().is_empty() {
        tr!("motion-default")
    } else {
        base.trim().to_owned()
    };
    let mut name = base.clone();
    let mut n = 2;
    while library.get(target, &name).is_some() {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

pub(super) fn filename(name: &str) -> String {
    let stem: String = name
        .chars()
        .take(48)
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == ' ' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!("motion-{stem}.suemotion")
}

impl SuePaint {
    pub(super) fn update_library(
        &mut self,
        cx: &mut AppletContext<'_>,
        change: Change,
    ) -> Result<(), String> {
        commit(cx, &change)?;
        self.anim_ui.motion.last = change
            .after
            .as_ref()
            .map(|p| (p.target.clone(), p.name.clone()));
        if let Some(preset) = &change.after {
            if preset.target == Motion::target(true) {
                cx.notify(tr!("motion-saved-camera", name = preset.name.clone()));
            } else {
                cx.notify(tr!("motion-saved-layer", name = preset.name.clone()));
            }
        } else {
            cx.notify(tr!("motion-removed", name = change.name()));
        }
        self.anim_ui.motion.undo = Some(change.reverse());
        Ok(())
    }

    pub(crate) fn import_motion(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let read_one = || -> Result<Preset, String> {
            let bytes = bounded(path, FILE_LIMIT)
                .map_err(|error| tr!("motion-file-error", error = error.to_string()))?;
            let mut preset = presets::decode(&bytes)?;
            let library = load(cx)?;
            if library.get(&preset.target, &preset.name).is_some() {
                preset.name = available(&library, &preset.target, &preset.name);
            }
            Ok(preset)
        };
        match read_one().and_then(|preset| self.update_library(cx, Change::add(preset))) {
            Ok(()) => self.last_dir = path.parent().map(Path::to_owned),
            Err(error) => cx.fail(error),
        }
    }

    pub(crate) fn export_motion(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(bytes) = self.anim_ui.motion.export.take() else {
            return;
        };
        match fs::write_atomic(path, &bytes) {
            Ok(()) => {
                self.last_dir = path.parent().map(Path::to_owned);
                cx.saved(path, tr!("kib", value = bytes.len().div_ceil(1024)));
            }
            Err(error) => cx.fail(tr!("motion-file-error", error = error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::Properties;

    fn preset(name: &str) -> Preset {
        Preset::new(name, Motion::target(false), Properties::new())
    }

    #[test]
    fn renaming_and_undoing_do_not_replace_another_motion() {
        let mut library = PresetLibrary::new();
        library.add(preset("Float"));
        library.add(preset("Turn"));
        let rename = Change {
            before: Some(preset("Turn")),
            after: Some(preset("Float")),
        };
        let before = library.clone();
        assert!(rename.apply(&mut library).is_err());
        assert_eq!(library, before);
        let rename = Change {
            before: Some(preset("Turn")),
            after: Some(preset("Spin")),
        };
        rename.apply(&mut library).unwrap();
        assert!(rename.apply(&mut library).is_err());
        rename.reverse().apply(&mut library).unwrap();
        assert_eq!(library, before);
        assert_eq!(available(&library, Motion::target(false), "Turn"), "Turn 2");
        assert_eq!(available(&library, Motion::target(true), "Turn"), "Turn");
        assert!(!filename("../abc\\/def").contains(['/', '\\']));
    }
}
