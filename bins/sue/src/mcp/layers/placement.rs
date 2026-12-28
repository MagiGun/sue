//! Folder membership and picture order are separate relations. Plan
//! both before committing either so a failed placement leaves no edits.
use super::*;

mod guards;
#[cfg(test)]
mod tests;

fn folder(a: &Json) -> Result<Option<EntityId>, String> {
    match a["folder"].as_str() {
        None | Some("root") => Ok(None),
        Some(_) => uuid(a, "folder").map(Some),
    }
}

impl Stack<'_> {
    /// Return the depth of a new child. An animation folder's children
    /// are exposure targets, including folders that act as a single cel.
    fn destination(&self, parent: Option<EntityId>) -> Result<usize, String> {
        let Some(id) = parent else {
            if self.locked(&[])? {
                return Err("The picture is locked.".into());
            }
            return Ok(0);
        };
        if !doc::is_folder(self.arena, id) {
            return Err("Choose a folder or root.".into());
        }
        let path = self.editable(id)?;
        if !anim::setup::standalone_layer(self.arena, id) {
            return Err("Use timeline tools to add drawings to animation folders.".into());
        }
        if path.len() > DEPTH {
            return Err("That folder is too deep for another layer.".into());
        }
        Ok(path.len())
    }

    pub(super) fn new_folder(&self, a: &Json) -> Result<(doc::Edit, EntityId), String> {
        let parent = folder(a)?;
        self.destination(parent)?;
        let (mut edit, id) = doc::new_folder(self.arena, self.picture, parent, false);
        if let Some(name) = a["name"].as_str() {
            edit = edit.then(Rename::new(id, name.trim()));
        }
        Ok((
            anim::setup::with_layer_track(self.arena, self.picture, id, edit),
            id,
        ))
    }

    /// Check every member, including children hidden by collapsed folders.
    /// Walking the outgoing edges also catches foreign or multiply owned
    /// children that a scan of this picture alone would miss.
    fn moving(&self, id: EntityId, depth: usize) -> Result<HashSet<EntityId>, String> {
        let animation = anim::is_animation_folder(self.arena, id);
        let mut block = HashSet::new();
        let mut pending = vec![(id, depth)];
        while let Some((layer, depth)) = pending.pop() {
            if !block.insert(layer) || depth > DEPTH {
                return Err("Cyclic or excessively deep layer folders.".into());
            }
            self.editable(layer)?;
            if three::world::is_world(self.arena, layer)
                || three::world::owner(self.arena, layer).is_some()
            {
                return Err("Move World Space members with sue_world.".into());
            }
            if animation {
                if camera::is_camera(self.arena, layer)
                    || (layer != id && anim::is_animation_folder(self.arena, layer))
                {
                    return Err(
                        "An animation folder cannot contain another animation or camera track."
                            .into(),
                    );
                }
                if let Some(mask) = doc::mask_of(self.arena, layer)
                    && self.locked(&[mask])?
                {
                    return Err("A mask in the animation folder is locked.".into());
                }
            } else if !anim::setup::standalone_layer(self.arena, layer) {
                return Err(
                    "Move a whole animation folder. Use sue_cel to change individual assignments."
                        .into(),
                );
            }
            let children = self.arena.relations().targets(layer, doc::MEMBER);
            pending.extend(children.into_iter().map(|child| (child, depth + 1)));
        }
        Ok(block)
    }

    pub(super) fn move_layer(&self, id: EntityId, a: &Json) -> Result<doc::Edit, String> {
        let above = a.get("above").map(|_| uuid(a, "above")).transpose()?;
        let mut parent = folder(a)?;
        if let Some(anchor) = above {
            let sibling = self.chain(anchor)?.get(1).copied();
            if a.get("folder").is_some() && sibling != parent {
                return Err("Choose a sibling in the destination folder for above.".into());
            }
            parent = sibling;
        } else if a.get("folder").is_none() {
            return Err("Supply folder, above or both for move.".into());
        }
        let depth = self.destination(parent)?;
        let moving = self.moving(id, depth)?;
        if [above, parent]
            .into_iter()
            .flatten()
            .any(|target| moving.contains(&target))
        {
            return Err("A layer cannot move into or above itself or its descendants.".into());
        }
        self.check_takes(id, parent, &moving)?;

        let (block, rest): (Vec<_>, Vec<_>) = self
            .rows
            .iter()
            .map(|l| l.id)
            .partition(|l| moving.contains(l));
        if block.len() != moving.len() || block.last() != Some(&id) {
            return Err("The folder and its layers are out of order.".into());
        }
        // The folder row is immediately over its topmost member. Positions
        // refer to the stack with the moving block taken out.
        let at = match (above, parent) {
            (Some(anchor), _) => rest.iter().position(|&l| l == anchor).map(|i| i + 1),
            (_, Some(folder)) => rest.iter().position(|&l| l == folder),
            _ => Some(rest.len()),
        }
        .ok_or("The destination is outside this picture.")?;
        self.check_clipping(id, parent, &block, &rest, at)?;
        let mut edit = doc::Edit::new(sue_lang::tr!("paint", "move-layer"));
        if !self.rows[at..at + block.len()]
            .iter()
            .map(|l| l.id)
            .eq(block.iter().copied())
        {
            let low = at.checked_sub(1).map(|i| rest[i]);
            let order = doc::move_block(self.arena, self.picture, &block, low)
                .ok_or("The destination has ambiguous stacking order.")?;
            edit = edit.then(order);
        }
        if let Some(join) = doc::set_folder(self.arena, id, parent) {
            edit = edit.then(join);
        }
        Ok(edit)
    }
}
