//! A sequence and a set of cels share the same delivery rules. Only the
//! exact file chosen in Save As may be replaced. Generated names are new.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use sue_io::zip::ZipWriter;
use sue_platform::fs;

use super::super::forms::valid_component;
use super::{Done, Staged, Steps};
use crate::studio::exports::{cannot, write_file};

#[cfg(test)]
mod tests;

pub(super) struct Pictures {
    /// The exact path chosen in Save As. Its picker may own only this path.
    pub archive: Option<PathBuf>,
    /// Relative inside a ZIP, otherwise complete paths on disk.
    pub targets: Vec<PathBuf>,
}

type SendImage<'a> = dyn FnMut(usize, &[u8]) -> Result<(), String> + 'a;

impl Pictures {
    pub fn first(&self) -> Option<PathBuf> {
        let first = self.targets.first()?;
        Some(self.archive.as_ref().unwrap_or(first).clone())
    }

    /// Generated names are never written over a file that is there.
    pub fn check_free(&self) -> Result<(), String> {
        let taken = self.targets.iter().find(|path| fs::exists(path));
        match taken.filter(|_| self.archive.is_none()) {
            Some(path) => Err(tr!("animation-file-exists", name = path.display())),
            None => Ok(()),
        }
    }

    pub fn write(
        &self,
        steps: Steps<'_>,
        encode: impl FnOnce(&mut SendImage<'_>) -> Result<(), String>,
    ) -> Result<Done, String> {
        let Some(first) = self.targets.first() else {
            return Ok(Done::default());
        };
        steps.go_on()?;
        if let Some(path) = &self.archive {
            // Web keeps the complete output in its in-memory file store.
            // Native pickers can stream right up to the ordinary ZIP limit.
            let limit = if sue_platform::OsFamily::current() == sue_platform::OsFamily::Web {
                128 << 20
            } else {
                u32::MAX as usize - 1
            };
            let mut bytes = 0;
            write_file(path, steps, |out| {
                bytes = self.write_zip(out, limit, encode)?;
                Ok(())
            })
            .map_err(|error| cannot(&error))?;
            return Ok(Done {
                files: 1,
                frames: self.targets.len(),
                bytes,
            });
        }

        // Check the entire set before rendering. Also require exclusive
        // creation of both temporary and final files in case a name is
        // taken while the worker runs.
        self.check_free()?;
        let mut staged = Staged::default();
        encode(&mut |index, bytes| {
            let path = &self.targets[index];
            if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                staged.folder(dir)?;
            }
            staged.write_new(path, bytes)
        })?;
        let files = staged.finish_new(first, steps)?;
        Ok(Done {
            files,
            frames: files,
            bytes: 0,
        })
    }

    fn write_zip(
        &self,
        out: &mut dyn Write,
        limit: usize,
        encode: impl FnOnce(&mut SendImage<'_>) -> Result<(), String>,
    ) -> Result<usize, String> {
        if self.targets.len() >= usize::from(u16::MAX) {
            return Err(tr!("animation-zip-limit"));
        }
        let mut zip = ZipWriter::new();
        // End record plus the local and central headers for each stored
        // image. Drain after each frame so only one image is buffered.
        let mut total = 22_usize;
        encode(&mut |index, bytes| {
            let name = zip_name(&self.targets[index])?;
            total = total
                .saturating_add(76 + 2 * name.len())
                .saturating_add(bytes.len());
            if total > limit {
                return Err(tr!("animation-zip-limit"));
            }
            zip.add(&name, bytes, true);
            zip.drain_to(out)?;
            Ok(())
        })?;
        zip.finish_to(out)
    }
}

fn zip_name(path: &Path) -> Result<String, String> {
    let mut name = String::new();
    for component in path.components() {
        let Component::Normal(part) = component else {
            return Err(tr!("sequence-invalid-prefix"));
        };
        let part = part.to_string_lossy();
        if !valid_component(&part) {
            return Err(tr!("sequence-invalid-prefix"));
        }
        if !name.is_empty() {
            name.push('/');
        }
        name.push_str(&part);
    }
    if name.is_empty() || name.len() > usize::from(u16::MAX) {
        return Err(tr!("animation-zip-limit"));
    }
    Ok(name)
}
