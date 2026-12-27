//! Build a review plan from the local library and the file and brush names
//! already in use. This step is read-only, including on a fresh profile.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use sue_platform::fs;

use super::super::same_file;
use super::{Decision, Entry, IMAGE, Item, Library, PATTERN, Source, TIP, file, keep, read};

pub(super) fn merge_tags(tags: &mut Vec<String>, incoming: &[String]) {
    for tag in incoming {
        if !tags.iter().any(|known| known.eq_ignore_ascii_case(tag)) {
            tags.push(tag.clone());
        }
    }
}

fn existing(item: &mut Item, entry: &Entry) {
    item.target = Some(entry.id);
    item.local_name = (item.name != entry.material.name).then(|| entry.material.name.clone());
    let new_tags = item.tags.iter().any(|tag| {
        !entry
            .tags
            .iter()
            .any(|known| known.eq_ignore_ascii_case(tag))
    });
    item.decision = if new_tags || item.favorite && !entry.favorite {
        Decision::Merge
    } else {
        Decision::Duplicate
    };
}

// Device names are reserved even with an extension. Treat them the same
// on every platform so a collection can move freely between profiles.
fn reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
}

#[derive(Default)]
struct Names {
    images: HashSet<String>,
    tips: HashSet<String>,
    paper: HashSet<String>,
}

impl Names {
    fn scan(folder: Option<&Path>) -> Self {
        let mut names = Self::default();
        names.tips.extend(
            crate::brush::shapes()
                .into_iter()
                .map(|(_, name)| name.to_lowercase()),
        );
        names.paper.extend(
            crate::material_props::papers()
                .into_iter()
                .map(|(name, _)| name.to_lowercase()),
        );
        if let Some(folder) = folder {
            for kind in [IMAGE, TIP] {
                let Some(keep) = keep(kind) else { continue };
                let Ok(files) = sue_platform::list_dir(&folder.join(keep.dir()), true) else {
                    continue;
                };
                for entry in files {
                    if let Some(ext) = entry.path.extension()
                        && (ext.eq_ignore_ascii_case("png")
                            || ext.eq_ignore_ascii_case(crate::material_props::EXTENSION))
                        && let Some(stem) = entry.path.file_stem()
                    {
                        names
                            .group(kind)
                            .insert(stem.to_string_lossy().to_lowercase());
                    }
                }
            }
        }
        names
    }

    fn group(&mut self, kind: &str) -> &mut HashSet<String> {
        if kind == TIP {
            &mut self.tips
        } else {
            &mut self.images
        }
    }

    fn reserve(&mut self, item: &Item) -> Decision {
        let base = if reserved(&item.name) {
            format!("_{}", item.name)
        } else {
            item.name.clone()
        };
        for n in 1_u64.. {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            let end = base.floor_char_boundary(file::MAX_TEXT - suffix.len());
            let name = format!("{}{}", &base[..end], suffix);
            let key = name.to_lowercase();
            if item.paper && self.paper.contains(&key)
                || !self.group(&item.kind).insert(key.clone())
            {
                continue;
            }
            if item.paper {
                self.paper.insert(key);
            }
            return if name == item.name {
                Decision::Add
            } else {
                Decision::Rename(name)
            };
        }
        unreachable!("a finite library cannot exhaust every numeric suffix")
    }
}

/// Compare the small set of existing files of the right length first.
/// On reimport this usually finds a match without decoding local images.
/// A namesake with different encoding may still have the same pixels.
fn matches(item: &Item, entry: &Entry, compare_pixels: bool, left: &mut u32) -> bool {
    let Source::File(path) = &entry.material.source else {
        return false;
    };
    if file::local(path).is_err()
        || !file::properties(path).is_ok_and(|props| props == item.props())
    {
        return false;
    }
    if same_file(path, &item.png) {
        return true;
    }
    compare_pixels
        && *left > 0
        && read(path)
            .and_then(|png| file::picture(&png, false, false, left))
            .is_ok_and(|(_, png)| png == *item.png)
}

pub(super) fn plan(items: &mut [Item], library: &Library) {
    let entries = library.entries();
    let mut names = Names::scan(library.folder.as_deref());
    let mut by_size: HashMap<(&str, u64), Vec<&Entry>> = HashMap::new();
    let mut by_name = HashMap::new();
    for entry in &entries {
        let material = &entry.material;
        let kind = material.kind.as_str();
        by_name.insert((kind, material.name.as_str()), entry);
        if keep(kind).is_some()
            && let Source::File(path) = &material.source
        {
            names.group(kind).insert(material.name.to_lowercase());
            if let Ok(meta) = fs::metadata(path) {
                by_size.entry((kind, meta.len())).or_default().push(entry);
            }
        }
    }
    let mut left = file::MAX_PIXELS;
    for item in items {
        item.target = None;
        item.local_name = None;
        item.pattern = None;
        item.decision = Decision::Unsupported;
        let kind = item.kind.as_str();
        let named = by_name.get(&(kind, item.name.as_str())).copied();
        if kind == PATTERN {
            if let Some(entry) = named
                && let Source::Builtin(index) = entry.material.source
            {
                item.pattern = Some(index);
                existing(item, entry);
            }
            continue;
        }
        if keep(kind).is_none() {
            continue;
        }
        let matched = named
            .filter(|entry| matches(item, entry, true, &mut left))
            .or_else(|| {
                by_size
                    .get(&(kind, item.png.len() as u64))?
                    .iter()
                    .copied()
                    .find(|entry| {
                        entry.material.name != item.name && matches(item, entry, false, &mut left)
                    })
            });
        if let Some(entry) = matched {
            existing(item, entry);
        } else {
            item.decision = names.reserve(item);
        }
    }
}
