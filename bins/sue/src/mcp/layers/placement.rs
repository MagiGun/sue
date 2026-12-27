//! Folder membership and picture order are separate relations. Plan
//! both before committing either so a failed placement leaves no edits.
use super::*;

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
        let mut block = HashSet::new();
        let mut pending = vec![(id, depth)];
        while let Some((layer, depth)) = pending.pop() {
            if !block.insert(layer) || depth > DEPTH {
                return Err("Cyclic or excessively deep layer folders.".into());
            }
            self.editable(layer)?;
            if !anim::setup::standalone_layer(self.arena, layer)
                || three::world::is_world(self.arena, layer)
                || three::world::owner(self.arena, layer).is_some()
            {
                return Err("Move cels and World Space members with their dedicated tools.".into());
            }
            let children = self.arena.relations().targets(layer, doc::MEMBER);
            pending.extend(children.into_iter().map(|child| (child, depth + 1)));
        }
        // A timeline can also expose a drawing without a folder.
        if anim::timeline(self.arena, self.picture).is_some_and(|sequence| {
            sequence
                .tracks
                .iter()
                .filter(|t| anim::setup::is_cel_track(t))
                .any(|t| {
                    t.clips().iter().any(|clip| block.contains(&clip.source))
                        || anim::track_folder(t).is_some_and(|folder| block.contains(&folder))
                })
        }) {
            return Err("The selection contains an animation track or exposed drawing.".into());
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
