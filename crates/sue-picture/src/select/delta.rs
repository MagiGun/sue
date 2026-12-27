//! Reversible coverage changes for moving a lasso with the artwork.
//! Store only changed strips. Large empty regions and unchanged feathering
//! cost nothing in the undo stack.

use super::Selection;

const STRIP: usize = 65536;

#[derive(Debug)]
struct Strip {
    offset: usize,
    bytes: Vec<u8>,
}

/// An in-memory difference between two identically sized selections.
/// Applying it twice restores the original mask, including fractional values.
#[derive(Debug)]
pub struct SelectionDelta {
    size: [u32; 2],
    changes: Vec<Strip>,
}

impl SelectionDelta {
    /// A selection entirely outside the sheet is represented by no mask.
    #[must_use]
    pub fn between(before: &Selection, after: Option<&Selection>) -> Option<Self> {
        if after.is_some_and(|next| before.size() != next.size()) {
            return None;
        }
        let mut changes = Vec::new();
        let mut scratch = Vec::new();
        for (i, row) in before.mask.chunks(STRIP).enumerate() {
            let offset = i * STRIP;
            let end = offset + row.len();
            let next = after.map(|s| &s.mask[offset..end]);
            scratch.clear();
            if let Some(next) = next {
                if row == next {
                    continue;
                }
                scratch.extend(row.iter().zip(next).map(|(a, b)| a ^ b));
            } else {
                if row.iter().all(|v| *v == 0) {
                    continue;
                }
                scratch.extend_from_slice(row);
            }
            let bytes = miniz_oxide::deflate::compress_to_vec(&scratch, 1);
            changes.push(Strip { offset, bytes });
        }
        (!changes.is_empty()).then_some(Self {
            size: before.size(),
            changes,
        })
    }

    /// Return the other end of this edit. A zero mask is returned intact
    /// so a detached or resized canvas can be distinguished from deselection.
    #[must_use]
    pub fn other(&self, current: Option<&Selection>, size: [u32; 2]) -> Option<Selection> {
        if size != self.size || current.is_some_and(|s| s.size() != size) {
            return None;
        }
        let mut out = current
            .cloned()
            .unwrap_or_else(|| Selection::new(size[0], size[1]));
        for change in &self.changes {
            let bytes =
                miniz_oxide::inflate::decompress_to_vec_with_limit(&change.bytes, STRIP).ok()?;
            let dest = out
                .mask
                .get_mut(change.offset..change.offset.checked_add(bytes.len())?)?;
            for (alpha, delta) in dest.iter_mut().zip(bytes) {
                *alpha ^= delta;
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_cross_strip_changes_are_exact_in_both_directions_and_require_matching_size() {
        let mut from = Selection::new(256, 901);
        from.mask[25] = 255;
        from.mask[STRIP - 1] = 128;
        from.mask[STRIP * 3 + 8] = 7;
        let mut to = from.clone();
        to.mask[STRIP - 1] = 0;
        to.mask[STRIP] = 32;
        assert!(SelectionDelta::between(&from, Some(&from)).is_none());
        let change = SelectionDelta::between(&from, Some(&to)).unwrap();
        assert_eq!(change.changes.len(), 2);
        assert_eq!(change.other(Some(&from), from.size()).as_ref(), Some(&to));
        assert_eq!(change.other(Some(&to), from.size()).as_ref(), Some(&from));
        assert!(change.other(Some(&to), [256, 900]).is_none());
        let lost = SelectionDelta::between(&to, None).unwrap();
        assert!(lost.other(Some(&to), to.size()).unwrap().is_empty());
        assert_eq!(lost.other(None, to.size()), Some(to));
    }
}
