//! Exchange Digital Time Sheet (XDTS specification, 2026-12-01). A sheet describes
//! timing for existing art. A drawing role belongs to the drawing itself,
//! whereas the two tick symbols belong to a particular frame of a track.

use super::{Names, replace};
use crate::anim::{
    self,
    cels::drawing::{self, Role},
    editing::{self, TrackLabel},
    setup,
};
use std::collections::{BTreeMap, BTreeSet};
use sue_core::{Arena, EntityId};
use sue_model::{Track, picture};

mod cues;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub(in crate::anim) use cues::shift_cues;
pub use cues::{ColumnEdit, CueKind, Cues, arrange_column, check_duration, set_cue, set_heading};
pub use read::{TableInfo, import, import_table, tables};
pub use write::export_with_report;

/// Bound reads in callers too, before loading a file into memory.
pub const MAX_BYTES: usize = super::MAX_SHEET_BYTES;
const MAGIC: &str = "exchangeDigitalTimeSheet Save Data";
const BLANK: &str = "SYMBOL_NULL_CELL";
/// Explicit continuation of the preceding XDTS instruction.
pub const HOLD: &str = "SYMBOL_HYPHEN";
const TICK: &str = "SYMBOL_TICK_1";
const REVERSE: &str = "SYMBOL_TICK_2";
const KEY: &str = "CEL_MARK_1";
const BREAKDOWN: &str = "CEL_MARK_2";

fn local_role(cel: &sue_core::Entity) -> Result<Option<Role>, String> {
    let role = Role::of(cel);
    if role.is_none() && cel.property(drawing::PROPERTY).is_some() {
        return Err(tr!("xdts-local-role", cel = cel.name()));
    }
    Ok(role)
}

// One batch per track. Calling with_track_label on each tick would copy
// the whole sequence for every instruction. Keep unrecognized local marks.
fn local_labels(track: &Track) -> Result<Vec<(u32, &str)>, String> {
    let labels = match track.properties.get(editing::TRACK_LABELS) {
        Some(value) => value.as_str().ok_or_else(|| tr!("xdts-local-label"))?,
        None => "",
    };
    labels
        .split(';')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (at, kind) = pair
                .split_once(':')
                .ok_or_else(|| tr!("xdts-local-label"))?;
            let frame = at.trim().parse().map_err(|_| tr!("xdts-local-label"))?;
            Ok((frame, kind.trim()))
        })
        .collect()
}
