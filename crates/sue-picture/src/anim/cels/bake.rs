//! A bake removes drawing entities from every take. Change their exposures
//! and retire their rows together, before any row indices can shift.

use std::collections::HashSet;

use sue_core::{Arena, EntityId};
use sue_model::{SequenceEdit, Track};

use crate::anim::{self, Edit, setup};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) enum Bake {
    /// A raster takes one layer's place, including a whole folder's.
    Replace { layer: EntityId, into: EntityId },
    /// Explicitly picked sibling cels become one drawing in their folder.
    CombineCels { folder: EntityId, into: EntityId },
    /// A surviving lower layer keeps its timing. A flattened shot has no
    /// single source whose timing the new raster could inherit.
    Remove,
}

impl Bake {
    // Unlinked rows may expose arbitrary layers. A one-for-one substitution
    // is safe, but never bind a whole composite to a removed child's keys.
    fn drawing(
        self,
        arena: &Arena,
        source: EntityId,
        parent: Option<EntityId>,
    ) -> Result<EntityId, String> {
        let scope = anim::cel_folder(arena, source);
        if parent.is_some() && parent != scope {
            return Err(tr!("only-cels-of-this-animation-folder"));
        }
        match self {
            Self::Replace { layer, into } if layer == source => Ok(into),
            Self::CombineCels { folder, into } if scope == Some(folder) => Ok(into),
            _ => Err(tr!("merge-animation-folder")),
        }
    }

    pub(crate) fn timing(
        self,
        arena: &Arena,
        picture: EntityId,
        gone: &[EntityId],
        mut edit: Edit,
    ) -> Result<Edit, String> {
        if gone.is_empty() || anim::timeline(arena, picture).is_none() {
            return Ok(edit);
        }
        let gone: HashSet<_> = gone.iter().copied().collect();
        let removed = |track: &Track| {
            let layer = match track.kind.as_str() {
                setup::LAYER => setup::track_layer(track),
                setup::CAMERA => anim::track_folder(track),
                _ => None,
            };
            layer.filter(|id| gone.contains(id))
        };
        for entry in setup::timelines(arena, picture) {
            let owner = entry.aside.unwrap_or(picture);
            let sequence =
                anim::timeline(arena, owner).ok_or_else(|| tr!("this-canvas-has-no-timeline"))?;
            let mut output = None;
            for (index, track) in sequence.tracks.iter().enumerate() {
                if track.kind == anim::CELS {
                    let parent = anim::track_folder(track);
                    if parent.is_some_and(|id| gone.contains(&id)) {
                        return Err(tr!("merge-animation-folder"));
                    }
                    for (i, clip) in track.clips().iter().enumerate() {
                        let Some(id) = anim::key_cel(clip).filter(|id| gone.contains(id)) else {
                            continue;
                        };
                        let into = self.drawing(arena, id, parent)?;
                        let out = output.get_or_insert_with(|| sequence.clone());
                        out.tracks[index].clips_mut()[i].source = into;
                    }
                } else if let Some(id) = removed(track) {
                    let out = output.get_or_insert_with(|| sequence.clone());
                    // Only an ordinary layer row can follow its replacement.
                    // Leave foreign clips alone even on a matching row.
                    if let Self::Replace { layer, into } = self
                        && layer == id
                        && track.kind == setup::LAYER
                    {
                        let row = &mut out.tracks[index];
                        row.properties.set(setup::TRACK_LAYER, into);
                        for clip in row.clips_mut() {
                            if clip.source == layer {
                                clip.source = into;
                            }
                        }
                    }
                }
            }
            if let Some(mut out) = output {
                // Rows handed to the replacement no longer name a removed layer.
                out.tracks.retain(|track| removed(track).is_none());
                if let Some(change) =
                    SequenceEdit::between(owner, tr!("edit-track"), sequence, &out)
                {
                    edit = edit.then(change);
                }
            }
        }
        Ok(edit)
    }
}
