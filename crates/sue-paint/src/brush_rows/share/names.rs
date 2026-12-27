//! A tool layout identifies rows by their painting tool and display
//! label, even after they move to a different palette slot.

use super::{Row, Tool, valid_name};
use crate::studio::SuePaint;
use crate::tools::Toolbox;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

fn key(tool: Tool, name: &str) -> String {
    super::super::default_name(tool, &name.trim().to_lowercase())
}

fn reserved() -> BTreeSet<String> {
    // A removed built-in returns when a fresh toolbox is constructed.
    // Reserve the whole catalogue, including tools absent from the layout.
    static STOCK: OnceLock<BTreeSet<String>> = OnceLock::new();
    STOCK
        .get_or_init(|| {
            Toolbox::catalogue()
                .slots()
                .iter()
                .flat_map(|slot| slot.subs())
                .map(|sub| key(sub.tool, &sub.name))
                .collect()
        })
        .clone()
}

fn numbered(used: &mut BTreeSet<String>, tool: Tool, name: &str) -> String {
    // Keep the suffix within the file's byte limit, including UTF-8.
    for n in 2.. {
        let suffix = format!(" {n}");
        let mut end = name.len().min(256 - suffix.len());
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        let next = format!("{}{suffix}", name[..end].trim_end());
        if used.insert(key(tool, &next)) {
            return next;
        }
    }
    unreachable!()
}

impl SuePaint {
    /// Call before duplicating or renaming. `index` is the row within
    /// `slot`, not the index in its group. None leaves the row unchanged.
    pub(crate) fn available_sub_tool_name(
        &self,
        slot: usize,
        index: usize,
        requested: &str,
        duplicate: bool,
    ) -> Option<String> {
        let target = self.toolbox.slots().get(slot)?.subs().get(index)?;
        let name = requested.trim();
        if !valid_name(name) {
            return None;
        }
        if !duplicate && name == target.name {
            return Some(name.to_owned());
        }
        let mut used = reserved();
        for sub in self.toolbox.slots().iter().flat_map(|slot| slot.subs()) {
            if duplicate || !std::ptr::eq(target, sub) {
                used.insert(key(sub.tool, &sub.name));
            }
        }
        if used.contains(&key(target.tool, name)) {
            Some(numbered(&mut used, target.tool, name))
        } else {
            Some(name.to_owned())
        }
    }
}

/// Repair legacy collisions and bypasses of the naming dialog. An
/// unchanged row keeps its label even if a duplicate moved above it.
/// Reserve the other free names before generating any numbered labels.
pub(super) fn repair(tools: &Toolbox, prior: &[Row], rows: &mut [Row]) {
    let mut used = reserved();
    for sub in tools.slots().iter().flat_map(|slot| slot.subs()) {
        if sub.shared_brush.is_none() {
            used.insert(key(sub.tool, &sub.name));
        }
    }
    let originals: BTreeMap<_, _> = prior.iter().map(|row| (row.id, &row.name)).collect();
    let mut pending = Vec::new();
    for (index, row) in rows.iter_mut().enumerate() {
        let original = originals.get(&row.id).copied();
        if !valid_name(&row.name) {
            row.name.clone_from(original.unwrap_or(&row.preset.name));
        }
        if original != Some(&row.name) || !used.insert(key(row.tool, &row.name)) {
            pending.push(index);
        }
    }
    pending.retain(|&index| !used.insert(key(rows[index].tool, &rows[index].name)));
    for index in pending {
        let row = &mut rows[index];
        row.name = numbered(&mut used, row.tool, &row.name);
    }
}
