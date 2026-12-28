//! The order and parent links are shared by all takes. Validate those
//! links before building an edit. No timeline needs rewriting.
use super::*;
use std::collections::HashMap;
use sue_paint::anim::{editing::range, setup};

impl Stack<'_> {
    pub(super) fn check_takes(
        &self,
        id: EntityId,
        parent: Option<EntityId>,
        block: &HashSet<EntityId>,
    ) -> Result<(), String> {
        let arena = self.arena;
        let animation = anim::is_animation_folder(arena, id);
        let mut parents = self.chain(id)?;
        parents.remove(0);
        if let Some(target) = parent {
            parents.extend(self.chain(target)?);
        }
        if parents.iter().any(|&folder| {
            anim::is_animation_folder(arena, folder)
                || three::world::is_world(arena, folder)
                || three::world::owner(arena, folder).is_some()
        }) {
            return Err("Choose root, an ordinary folder or a 2D camera outside animation and World Space folders.".into());
        }

        let affected = |layer| block.contains(&layer) || parents.contains(&layer);
        let mut active = false;
        for entry in setup::timelines(arena, self.picture) {
            let owner = entry.aside.unwrap_or(self.picture);
            let take = anim::timeline(arena, owner).ok_or("Invalid project timeline.")?;
            let mut linked = false;
            for row in &take.tracks {
                let folder = anim::track_folder(row);
                let layer = setup::track_layer(row);
                if row.locked && (layer.is_some_and(affected) || folder.is_some_and(affected)) {
                    return Err(
                        "A timeline locks the layer, an enclosing folder or its contents.".into(),
                    );
                }
                if !setup::is_cel_track(row) {
                    if animation
                        && (layer == Some(id) || folder.is_some_and(|f| block.contains(&f)))
                    {
                        return Err("A second track controls part of this animation folder.".into());
                    }
                    continue;
                }
                let ours = animation && folder == Some(id);
                if ours {
                    if linked || !range::editable(arena, row) {
                        return Err(
                            "Expected one unlocked row per take for this animation folder.".into(),
                        );
                    }
                    linked = true;
                    active |= entry.aside.is_none();
                } else if folder.is_some_and(affected) {
                    return Err(
                        "Move the animation folder itself, outside any other animation track."
                            .into(),
                    );
                }
                // A blank or planned exposure can use the picture as a
                // placeholder. Only real drawing references bind the stack.
                for (_, cel, _) in anim::visible_keys(row, take.rate, 0..u32::MAX) {
                    let Some(cel) = cel else { continue };
                    if ours {
                        if !block.contains(&cel) || anim::cel_folder(arena, cel) != Some(id) {
                            return Err(
                                "A take exposes a drawing outside this animation folder.".into()
                            );
                        }
                    } else if affected(cel) {
                        return Err(
                            "Another animation track exposes this layer or part of its folder."
                                .into(),
                        );
                    }
                }
            }
        }
        if animation && !active {
            return Err("Choose an animation folder linked to the active timeline.".into());
        }
        Ok(())
    }

    /// Check the nearest unclipped sibling in each folder against the
    /// proposed order. This catches both lifting a base away from its
    /// clips and inserting a folder between somebody else's clips.
    pub(super) fn check_clipping(
        &self,
        id: EntityId,
        parent: Option<EntityId>,
        block: &[EntityId],
        rest: &[EntityId],
        at: usize,
    ) -> Result<(), String> {
        if !self.rows.iter().any(|row| row.style.clip) {
            return Ok(());
        }
        let mut bases = HashMap::new();
        let mut clipped = HashMap::new();
        for row in &self.rows {
            let folder = doc::folder_of(self.arena, row.id);
            if row.style.clip {
                clipped.insert(row.id, bases.get(&folder).copied());
            } else {
                bases.insert(folder, row.id);
            }
        }
        bases.clear();
        for &layer in rest[..at].iter().chain(block).chain(&rest[at..]) {
            let folder = if layer == id {
                parent
            } else {
                doc::folder_of(self.arena, layer)
            };
            if let Some(before) = clipped.get(&layer) {
                if bases.get(&folder) != before.as_ref() {
                    return Err("Moving here would change a clipping base. Keep the group together or unclip it first.".into());
                }
            } else {
                bases.insert(folder, layer);
            }
        }
        Ok(())
    }
}
