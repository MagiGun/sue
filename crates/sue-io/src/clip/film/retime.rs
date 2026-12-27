//! Move only the samples in a verified ImageCelName Frame array. Preserve
//! string indices, value maps, tangents, tags and per-clip defaults exactly.

use super::tree::{Data, Node};
use super::{ClipCel, ClipDocument, rows};
use crate::clip::Columns;
use crate::sqlite::Value;
use std::collections::HashSet;

pub(super) fn absent(doc: &ClipDocument) -> bool {
    if doc.foreign.tables.len() > 4096
        || doc.foreign.tables.iter().any(|table| {
            (table.name.eq_ignore_ascii_case("TimeLine")
                || table.name.eq_ignore_ascii_case("Track"))
                && !table.rows.is_empty()
        })
    {
        return false;
    }
    // New documents from Sue have no bank. Their first write creates an
    // empty, disabled bank even for an illustration with no animation.
    if !doc
        .foreign
        .tables
        .iter()
        .any(|table| table.name.eq_ignore_ascii_case("AnimationCutBank"))
    {
        return true;
    }
    rows(doc, "AnimationCutBank", 1).is_some_and(|bank| {
        bank.first()
            .is_some_and(|row| row.int("Enable") == Some(0) && row.int("FirstTimeLine") == Some(0))
    })
}

pub(super) struct Layout {
    rate: f64,
    offset: usize,
    count: usize,
}

impl Layout {
    // Follow the same named path as the decoder. Searching for a byte
    // pattern can also match a slope array, a value array or a string.
    pub fn of(root: &Node<'_>) -> Option<Self> {
        let action = root.child("General")?.child("ActionNodeClip")?;
        let rate = action.child("TimeInfo")?.number("Rate")?;
        let frame = action.child("AnimInfo")?.child("FCurve")?.child("Frame")?;
        let Data::Numbers(values, offset) = &frame.value else {
            return None;
        };
        Some(Self {
            rate,
            offset: *offset,
            count: values.len(),
        })
    }

    pub fn move_keys(
        self,
        raw: &mut [u8],
        wide: bool,
        fps: f64,
        old: &[ClipCel],
        new: &[ClipCel],
    ) -> Option<()> {
        if old.len() != new.len() || new.first()?.frame != 0 {
            return None;
        }
        let stride = if wide { 8 } else { 4 };
        let bytes = raw.get_mut(self.offset..self.offset + self.count * stride)?;
        for (i, (before, after)) in old.iter().zip(new).enumerate() {
            if before == after {
                continue;
            }
            // A final blank comes from the mixer endpoint outside the array.
            if before.child != after.child || after.child.is_none() || i >= self.count {
                return None;
            }
            let at = f64::from(after.frame) * self.rate / fps;
            let slot = &mut bytes[i * stride..(i + 1) * stride];
            if wide {
                slot.copy_from_slice(&at.to_le_bytes());
            } else {
                slot.copy_from_slice(&(at as f32).to_le_bytes());
            }
        }
        // Both supported CMT variants cover the whole tree after byte 16.
        let checksum = sue_core::codec::crc32(raw.get(16..)?);
        raw.get_mut(12..16)?
            .copy_from_slice(&checksum.to_le_bytes());
        Some(())
    }
}

pub(super) struct Replacement {
    pub index: usize,
    pub data: Vec<u8>,
}

impl Replacement {
    pub fn new(index: usize, id: &[u8], packed: &[u8]) -> Self {
        // The chunk id and the uncompressed size in Track are unchanged.
        // The outer writer will recalculate ExternalChunk offsets.
        let mut data = Vec::with_capacity(60 + packed.len());
        data.extend_from_slice(&40_u64.to_be_bytes());
        data.extend_from_slice(id);
        data.extend_from_slice(&((packed.len() + 4) as u64).to_be_bytes());
        data.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        data.extend_from_slice(packed);
        Self { index, data }
    }
}

// Updating a shared chunk in place would silently retime another track
// or replace someone else's foreign data. Every changed id must have one
// reference, the mixer column already validated by the track walker.
pub(super) fn exclusive(doc: &ClipDocument, changes: &[Replacement]) -> bool {
    let ids: HashSet<&[u8]> = changes.iter().map(|change| &change.data[8..48]).collect();
    if ids.len() != changes.len() || ids.iter().any(|id| !id.is_ascii()) {
        return false;
    }
    let used = |value: &Value| {
        value
            .bytes()
            .is_some_and(|id| id.len() == 40 && ids.contains(id))
    };
    let references = doc
        .foreign
        .tables
        .iter()
        .flat_map(|table| &table.rows)
        .flat_map(|(_, values)| values)
        .filter(|value| used(value))
        .count();
    let linked = |columns: &Columns| columns.iter().any(|(_, value)| used(value));
    if references != ids.len()
        || linked(&doc.canvas_columns)
        || doc.foreign.rows.iter().any(|row| linked(&row.columns))
    {
        return false;
    }
    for layer in std::iter::once(&doc.root).chain(doc.all_layers()) {
        if linked(&layer.columns) {
            return false;
        }
        for bitmap in [
            layer.pixels.as_ref(),
            layer.mask.as_ref().map(|mask| &mask.bitmap),
        ]
        .into_iter()
        .flatten()
        {
            if ids.contains(bitmap.external.as_bytes()) || bitmap.rows.iter().any(linked) {
                return false;
            }
        }
    }
    true
}
