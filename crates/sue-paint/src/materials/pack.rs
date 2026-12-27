//! Portable collections of registered pictures, brush tips and Sue patterns.
//! The pack holds artwork and the public settings of a material. Its local
//! entity id, paths, use history and any other profile data stay at home.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sue_core::{EntityId, Shared};
use sue_platform::fs;

use super::{Entry, IMAGE, Library, Material, PATTERN, Source, TIP};
use crate::material_props::{Keep, MaterialProps, Order};

mod file;
mod install;
mod review;
#[cfg(test)]
mod tests;

/// File picker extension without the dot.
pub const EXTENSION: &str = "suepack";
/// Maximum length of one encoded pack, including its container.
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
/// Maximum number of material records in a pack.
pub const MAX_ENTRIES: usize = 256;

fn invalid() -> String {
    tr!("material-pack-data-invalid")
}

fn large() -> String {
    tr!("material-pack-data-large")
}

fn changed() -> String {
    tr!("material-pack-data-changed")
}

pub(super) fn write_error(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::AlreadyExists {
        changed()
    } else {
        error.to_string()
    }
}

fn bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    // The web store copies a complete virtual file on open. Check its
    // size first, then also bound streams that grow while we read.
    let meta = fs::metadata(path).map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err(invalid());
    }
    if meta.len() > limit as u64 {
        return Err(large());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    fs::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut data))
        .map_err(|error| error.to_string())?;
    if data.len() > limit {
        return Err(large());
    }
    Ok(data)
}

/// Reads a picked pack, enforcing the size limit before opening it.
///
/// # Errors
/// If the source is missing, oversized or unreadable.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    bounded(path, MAX_BYTES)
}

fn keep(kind: &str) -> Option<Keep> {
    match kind {
        IMAGE => Some(Keep::Images),
        TIP => Some(Keep::BrushTips),
        _ => None,
    }
}

/// Whether this kind and source can be shared in a material pack.
/// A registered picture with tiling or brush paper settings travels
/// with those settings. Built-in patterns are matched by stable name.
#[must_use]
pub fn supported(entry: &Entry) -> bool {
    let material = &entry.material;
    match &material.source {
        Source::File(path) => {
            keep(&material.kind).is_some()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        }
        Source::Builtin(index) => {
            material.kind == PATTERN
                && super::OWN
                    .get(*index)
                    .is_some_and(|(name, kind, _)| *kind == PATTERN && *name == material.name)
        }
    }
}

/// Exports only the selected entries. No profile files are changed.
///
/// # Errors
/// For an empty selection, unsupported material, unreadable picture,
/// invalid metadata or a collection exceeding the resource limits.
pub fn export(entries: &[Entry]) -> Result<Vec<u8>, String> {
    file::encode(entries)
}

/// The result of comparing an item with the receiving profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Install at the original name.
    Add,
    /// Keep the original local file and use this free name.
    Rename(String),
    /// Add tags or favorite status to matching artwork.
    Merge,
    /// This material and its metadata are already present.
    Duplicate,
    /// This build cannot install the material.
    Unsupported,
}

/// One reviewed material. Compressed artwork is shared across views.
#[derive(Clone, Debug)]
pub struct Item {
    /// The exported name, independent of the receiving filename.
    pub name: String,
    /// Material kind id.
    pub kind: String,
    /// Dimensions of the picture. Built-in patterns have no fixed size.
    pub size: [u32; 2],
    /// Repeat the picture when pasting it.
    pub tile: bool,
    /// Also offer this picture as a paper texture.
    pub paper: bool,
    /// Scale to use when pasting.
    pub scale: f32,
    /// Paste at the top of the layer stack.
    pub top: bool,
    /// Favorite in the source library.
    pub favorite: bool,
    /// User tags in source order.
    pub tags: Vec<String>,
    /// The proposed action in this library.
    pub decision: Decision,
    png: Shared<Vec<u8>>,
    target: Option<EntityId>,
    /// Display the matched local item, including renamed duplicates.
    pub local_name: Option<String>,
    pattern: Option<usize>,
}

impl Item {
    /// Whether the receiving profile can use this item.
    #[must_use]
    pub fn selectable(&self) -> bool {
        matches!(
            self.decision,
            Decision::Add | Decision::Rename(_) | Decision::Merge
        )
    }

    /// A small preview, rendered only when a review row needs it.
    #[must_use]
    pub fn thumbnail(&self) -> Option<egui::ColorImage> {
        const SIDE: u32 = 96;
        let tile = if let Some(index) = self.pattern {
            let material = Material {
                name: self.name.clone(),
                kind: PATTERN.to_owned(),
                placement: super::Placement::Cover,
                source: Source::Builtin(index),
            };
            super::picture(&material, [SIDE; 2], [0; 3])?
        } else if !self.png.is_empty() {
            sue_io::decode_png(&self.png).ok()?.tile
        } else {
            return None;
        };
        let from = [tile.width(), tile.height()];
        let longest = from[0].max(from[1]);
        let to = from.map(|n| ((n * SIDE + longest / 2) / longest).max(1));
        let pixels = crate::doc::resize_rgba(tile.bytes()?, from, to);
        Some(egui::ColorImage::from_rgba_unmultiplied(
            to.map(|v| v as usize),
            &pixels,
        ))
    }

    fn props(&self) -> MaterialProps {
        MaterialProps {
            scale: self.scale,
            tile: self.tile,
            paper: self.paper,
            order: if self.top {
                Order::Top
            } else {
                Order::AboveCurrent
            },
            unknown: Vec::new(),
        }
    }

    fn installed_name(&self) -> &str {
        match &self.decision {
            Decision::Rename(name) => name,
            _ => &self.name,
        }
    }
}

/// A validated collection and its proposed changes in one library.
#[derive(Clone, Debug)]
pub struct Pack {
    items: Vec<Item>,
    folder: Option<PathBuf>,
}

/// The changes made by a successful installation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// Newly registered materials, including renamed ones.
    pub added: usize,
    /// Existing materials which gained tags or favorite status.
    pub merged: usize,
    /// Items left untouched, including unchecked rows.
    pub skipped: usize,
    /// Receiving library ids, in pack order.
    pub ids: Vec<EntityId>,
}

impl Pack {
    /// Items in their original order. Repeated artwork with identical
    /// settings in a single group has its tags and favorite combined.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Installs the chosen review rows in a single library update.
    ///
    /// # Errors
    /// For invalid indices, a changed destination or a failed write.
    pub fn install(&self, library: &mut Library, selected: &[usize]) -> Result<Installed, String> {
        install::apply(self, library, selected)
    }
}

/// Checks the pack, its pictures and destination without writing files
/// or registering brush shapes.
///
/// # Errors
/// For damaged content, unsupported versions or exceeded limits.
pub fn inspect(bytes: &[u8], library: &Library) -> Result<Pack, String> {
    let mut items = file::decode(bytes)?;
    review::plan(&mut items, library);
    Ok(Pack {
        items,
        folder: library.folder.clone(),
    })
}
