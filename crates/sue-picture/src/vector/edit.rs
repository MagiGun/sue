//! What a change of a vector layer's lines keeps to undo it: the lines
//! that changed, not the others, and of the brushes' texts only what was
//! added to them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use sue_core::{Arena, EntityId, ReversibleTransaction, Shared, TxnError};
use sue_model::{AttributeData, Geometry, Run};

use super::index::indexes;
use super::store::{Library, count, library};

/// Lines that changed between two geometries: their places in the one
/// and in the other, either of which may be none.
pub(super) type Hunk = (Range<usize>, Range<usize>);

/// Where the lines of `a` and `b` differ, in order: every line outside
/// the answer is in both. `None` when one of them is not kept in runs.
pub(super) fn diff(a: &Geometry, b: &Geometry) -> Option<Vec<Hunk>> {
    let (a, b) = (a.runs()?, b.runs()?);
    // Runs both share hold the same lines: an edit leaves all but a few.
    let head = a
        .iter()
        .zip(b)
        .take_while(|(a, b)| Arc::ptr_eq(a, b))
        .count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| Arc::ptr_eq(a, b))
        .count();
    let first: usize = a[..head].iter().map(|run| count(run.geometry())).sum();
    let prints = |runs: &[Arc<Run>]| -> Vec<u64> {
        indexes(runs)
            .iter()
            .zip(runs)
            .flat_map(|(index, run)| index.prints(run.geometry()).to_vec())
            .collect()
    };
    let a = prints(&a[head..a.len() - tail]);
    let b = prints(&b[head..b.len() - tail]);
    let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let end = a[same..]
        .iter()
        .rev()
        .zip(b[same..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a_end, b_end) = (a.len() - end, b.len() - end);
    // Between them, each line's next place in the other.
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for (at, print) in b.iter().enumerate().take(b_end).skip(same) {
        places.entry(*print).or_default().push(at);
    }
    let mut out: Vec<Hunk> = Vec::new();
    let (mut from, mut to) = (same, same);
    let mut add = |a: Range<usize>, b: Range<usize>| {
        if !a.is_empty() || !b.is_empty() {
            out.push((
                first + a.start..first + a.end,
                first + b.start..first + b.end,
            ));
        }
    };
    for (at, print) in a.iter().enumerate().take(a_end).skip(same) {
        let Some(found) = places.get(print).and_then(|places| {
            let next = places.partition_point(|place| *place < to);
            places.get(next).copied()
        }) else {
            continue;
        };
        add(from..at, to..found);
        (from, to) = (at + 1, found + 1);
    }
    add(from..a_end, to..b_end);
    Some(out)
}

/// Lines to put back in place of others.
#[derive(Debug)]
struct Swap {
    /// Where the lines to take out begin, in the geometry as it is and in
    /// the one the swap makes.
    here: usize,
    there: usize,
    /// How many to take out.
    out: usize,
    /// The lines to put there.
    put: Geometry,
}

/// How an attribute of the whole (the brushes, their pictures) becomes
/// the other one.
#[derive(Debug)]
enum Whole {
    /// The text ends here.
    Cut(usize),
    /// This goes on after it.
    Add(String),
    /// Another altogether, or none.
    Other(Option<Shared<AttributeData>>),
}

#[derive(Debug)]
enum Change {
    /// All of the lines, when the two have little in common.
    All(Geometry),
    /// Some of them.
    Some {
        swaps: Vec<Swap>,
        wholes: Vec<(String, Whole)>,
        /// The brushes of the other side, read already.
        library: Arc<Library>,
    },
}

/// Swaps lines of a vector layer that changed for the ones from before,
/// and back.
#[derive(Debug)]
pub(super) struct LineEdit {
    layer: EntityId,
    change: Change,
}

impl LineEdit {
    /// What makes `old` again of `now`, the geometry `layer` keeps.
    pub fn new(layer: EntityId, now: &Geometry, old: Geometry) -> Self {
        let change = Self::between(now, &old).unwrap_or(Change::All(old));
        Self { layer, change }
    }

    /// How many bytes of lines the step holds, as a file would.
    #[cfg(test)]
    pub fn held(&self) -> usize {
        use sue_core::ComponentType as _;
        let bytes = |geometry: &Geometry| {
            let mut out = sue_core::codec::Writer::new();
            geometry.encode(&mut out);
            out.into_bytes().len()
        };
        match &self.change {
            Change::All(all) => bytes(all),
            Change::Some { swaps, wholes, .. } => {
                let lines: usize = swaps.iter().map(|swap| bytes(&swap.put)).sum();
                let texts = wholes.iter().map(|(_, whole)| match whole {
                    Whole::Cut(_) | Whole::Other(None) => 0,
                    Whole::Add(text) => text.len(),
                    Whole::Other(Some(data)) => match &**data {
                        AttributeData::Text(all) => all.iter().map(String::len).sum(),
                        _ => 0,
                    },
                });
                lines + texts.sum::<usize>()
            }
        }
    }

    fn between(now: &Geometry, old: &Geometry) -> Option<Change> {
        let kinds = |run: &Run| {
            let kind = |data: &AttributeData| match data {
                AttributeData::Float { width, .. } => (0, *width),
                AttributeData::Int { width, .. } => (1, *width),
                AttributeData::Text(_) => (2, 1),
            };
            run.geometry()
                .attributes()
                .map(|(domain, name, data)| (domain, name.to_owned(), kind(data)))
                .collect::<Vec<_>>()
        };
        if kinds(now.runs()?.first()?) != kinds(old.runs()?.first()?) {
            return None;
        }
        let swaps = diff(now, old)?
            .into_iter()
            .map(|(here, there)| {
                let put = if there.is_empty() {
                    Geometry::new()
                } else {
                    old.slice(there.clone())?
                };
                Some(Swap {
                    here: here.start,
                    there: there.start,
                    out: here.len(),
                    put,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let mut names: Vec<&str> = now.detail_names().chain(old.detail_names()).collect();
        names.sort_unstable();
        names.dedup();
        let wholes = names
            .into_iter()
            .filter_map(|name| {
                let (now, old) = (now.detail(name), old.detail(name));
                let same = match (&now, &old) {
                    (Some(now), Some(old)) => Shared::ptr_eq(now, old) || **now == **old,
                    (None, None) => true,
                    _ => false,
                };
                (!same).then(|| (name.to_owned(), Whole::between(now, old)))
            })
            .collect();
        Some(Change::Some {
            swaps,
            wholes,
            library: library(old),
        })
    }

    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.layer)?;
        let slot = entity
            .ext_mut::<Geometry>()
            .ok_or_else(|| TxnError::new("the layer keeps no lines"))?;
        match &mut self.change {
            Change::All(other) => std::mem::swap(slot, other),
            Change::Some {
                swaps,
                wholes,
                library: brushes,
            } => {
                // On a copy (a few handles), so a refusal changes nothing.
                let mut made = slot.clone();
                let refused = || TxnError::new("the lines are not the ones that were edited");
                let mut taken = Vec::with_capacity(swaps.len());
                for swap in swaps.iter().rev() {
                    let range = swap.here..swap.here + swap.out;
                    let out = made.slice(range.clone()).ok_or_else(refused)?;
                    if !made.splice(range, &swap.put) {
                        return Err(refused());
                    }
                    taken.push(out);
                }
                for (swap, out) in swaps.iter_mut().rev().zip(taken) {
                    std::mem::swap(&mut swap.here, &mut swap.there);
                    swap.out = count(&swap.put);
                    swap.put = out;
                }
                if !wholes.is_empty() {
                    let had = library(slot);
                    // The one handle left: a text is cut where it is.
                    *slot = Geometry::new();
                    for (name, whole) in wholes.iter_mut() {
                        whole.swap(&mut made, name);
                    }
                    made.set_note(std::mem::replace(brushes, had));
                }
                *slot = made;
            }
        }
        Ok(())
    }
}

impl Whole {
    /// What makes `old` of `now`.
    fn between(now: Option<Shared<AttributeData>>, old: Option<Shared<AttributeData>>) -> Self {
        fn text(data: Option<&AttributeData>) -> Option<&str> {
            match data? {
                AttributeData::Text(values) if values.len() == 1 => Some(&values[0]),
                _ => None,
            }
        }
        if let (Some(now), Some(before)) = (text(now.as_deref()), text(old.as_deref())) {
            if now.starts_with(before) {
                return Self::Cut(before.len());
            }
            if let Some(more) = before.strip_prefix(now) {
                return Self::Add(more.to_owned());
            }
        }
        Self::Other(old)
    }

    fn swap(&mut self, geometry: &mut Geometry, name: &str) {
        *self = match std::mem::replace(self, Self::Other(None)) {
            Self::Cut(len) => match geometry.detail_text_mut(name) {
                Some(text) if text.is_char_boundary(len) => Self::Add(text.split_off(len)),
                _ => Self::Cut(len),
            },
            Self::Add(more) => match geometry.detail_text_mut(name) {
                Some(text) => {
                    let len = text.len();
                    text.push_str(&more);
                    Self::Cut(len)
                }
                None => Self::Add(more),
            },
            Self::Other(data) => Self::Other(geometry.swap_detail(name, data)),
        };
    }
}

impl ReversibleTransaction<Arena> for LineEdit {
    fn label(&self) -> String {
        "Edit lines".to_owned()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}
