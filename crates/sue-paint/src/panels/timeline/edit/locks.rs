//! Check the live exposure and layer tree at the point of the edit. A
//! menu can stay open while the user locks a drawing or one of its parents.

use crate::anim::{self, DropPlace, editing::range};
use crate::doc;
use crate::studio::SuePaint;
use std::ops::Range;
use sue_core::{Arena, EntityId};
use sue_model::picture;

fn drawing_editable(arena: &Arena, picture: EntityId, cel: EntityId) -> bool {
    let editable =
        |id| picture::picture_of(arena, id) == Some(picture) && range::layer_editable(arena, id);
    if !doc::is_folder(arena, cel) {
        return editable(cel);
    }
    // Walk only this drawing's members. Menu state queries should not
    // rebuild the picture's entire layer stack for every folder cel.
    let mut seen = std::collections::HashSet::new();
    let mut pending = vec![cel];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) || !editable(id) {
            return false;
        }
        if doc::is_folder(arena, id) {
            pending.extend(arena.relations().targets(id, doc::MEMBER));
        }
    }
    true
}

impl SuePaint {
    /// The first visible key includes a hold that began before the range.
    /// A key exactly at the far edge belongs to the next exposure.
    pub(crate) fn timing_editable(&self, arena: &Arena, track: usize, frames: Range<u32>) -> bool {
        let Some((picture, sequence, _)) = self.current_timeline(arena) else {
            return false;
        };
        let Some(row) = sequence.tracks.get(track) else {
            return false;
        };
        let owner = anim::track_folder(row).or_else(|| anim::setup::track_layer(row));
        if frames.is_empty()
            || !range::editable(arena, row)
            || !range::layer_editable(arena, owner.unwrap_or(picture))
            || owner.is_some_and(|id| picture::picture_of(arena, id) != Some(picture))
        {
            return false;
        }
        row.kind != anim::CELS
            || anim::visible_keys(row, sequence.rate, frames).all(|(_, cel, _)| {
                cel.is_none_or(|cel| {
                    anim::may_show(arena, sequence, track, cel)
                        && drawing_editable(arena, picture, cel)
                })
            })
    }

    pub(crate) fn clip_editable(&self, arena: &Arena, what: &str) -> bool {
        let (Some(doc), Some((_, sequence, _))) = (self.doc(), self.current_timeline(arena)) else {
            return false;
        };
        let frames = if what == "merge" {
            let picked = self.timeline_selection(arena, sequence);
            picked.start..picked.end
        } else {
            doc.frame..doc.frame.saturating_add(1)
        };
        self.timing_editable(arena, doc.track, frames)
    }

    /// Moving a cel between folders blanks its old exposures as well.
    pub(crate) fn cel_placement_editable(
        &self,
        arena: &Arena,
        track: usize,
        frame: u32,
        placed: EntityId,
    ) -> bool {
        self.current_timeline(arena)
            .is_some_and(|(picture, seq, _)| {
                seq.tracks
                    .get(track)
                    .is_some_and(|row| row.kind == anim::CELS)
                    && self.timing_editable(arena, track, frame..frame.saturating_add(1))
                    && drawing_editable(arena, picture, placed)
            })
    }

    /// Check the entire run before adding its first layer. Only direct
    /// children of an animation folder receive new keys.
    pub(crate) fn landing_editable(
        &self,
        arena: &Arena,
        folder: Option<EntityId>,
        count: usize,
    ) -> bool {
        let Some((picture, sequence, _)) = self.current_timeline(arena) else {
            return true;
        };
        if !range::layer_editable(arena, folder.unwrap_or(picture)) {
            return false;
        }
        let Some(track) = folder.and_then(|id| anim::track_of(sequence, id)) else {
            return true;
        };
        let start = self.doc().map_or(0, |doc| doc.frame);
        count == 0
            || u32::try_from(count)
                .ok()
                .and_then(|count| start.checked_add(count))
                .is_some_and(|end| self.timing_editable(arena, track, start..end))
    }

    pub(crate) fn layer_import_editable(&self, arena: &Arena, count: usize) -> bool {
        let Some((picture, _, _)) = self.current_timeline(arena) else {
            return true;
        };
        // As in doc::landing, without rebuilding the complete order for
        // each image before the importer builds it again.
        let folder = self
            .layer()
            .filter(|&id| picture::picture_of(arena, id) == Some(picture))
            .and_then(|id| {
                if doc::is_folder(arena, id) {
                    Some(id)
                } else {
                    doc::folder_of(arena, id)
                }
            });
        self.landing_editable(arena, folder, count)
    }

    /// Sequence import makes a new folder above the outer animation
    /// folder. The selected row is not itself an import destination.
    pub(crate) fn sequence_import_editable(&self, arena: &Arena) -> bool {
        let Some(picture) = self.picture() else {
            return false;
        };
        let parent =
            anim::outside_animation(arena, self.layer()).and_then(|id| doc::folder_of(arena, id));
        range::layer_editable(arena, parent.unwrap_or(picture))
    }

    pub(crate) fn layer_drop_editable(
        &self,
        arena: &Arena,
        moving: &[EntityId],
        onto: EntityId,
        place: DropPlace,
    ) -> bool {
        let Some((picture, sequence, _)) = self.current_timeline(arena) else {
            return true;
        };
        let folder = if place == DropPlace::Into && doc::is_folder(arena, onto) {
            Some(onto)
        } else {
            doc::folder_of(arena, onto)
        };
        let into_animation =
            folder.is_some_and(|id| anim::track_for_layer(arena, sequence, id).is_some());
        let mut incoming = 0;
        for &layer in moving {
            if layer == onto {
                continue;
            }
            if (into_animation || anim::track_for_layer(arena, sequence, layer).is_some())
                && !drawing_editable(arena, picture, layer)
            {
                return false;
            }
            if doc::folder_of(arena, layer) != folder {
                incoming += 1;
            }
        }
        self.landing_editable(arena, folder, incoming)
    }
}

#[cfg(test)]
mod tests;
