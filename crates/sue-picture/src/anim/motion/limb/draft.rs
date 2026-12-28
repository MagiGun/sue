//! A lightweight, undoable draft. No cloning the picture or painting into it.
use super::super::{graph::Tracks, pins, pose};
use super::*;
use crate::anim::cadence::movement::Clock;
use sue_core::txn::SetProperty;

fn locked(arena: &Arena, picture: EntityId, layer: EntityId) -> bool {
    let seq = anim::timeline(arena, picture);
    std::iter::once(layer)
        .chain(doc::folders_around(arena, layer))
        .any(|id| {
            arena.get_by_id(id).map_or(true, picture::is_locked)
                || seq.into_iter().flat_map(|s| &s.tracks).any(|track| {
                    track.locked
                        && (setup::track_layer(track) == Some(id)
                            || anim::track_folder(track) == Some(id))
                })
        })
}

fn disabled(entity: &Entity) -> bool {
    !keyframes_on(entity)
        && entity
            .ext::<Animation>()
            .is_some_and(|a| a.channels().any(|(_, curve)| !curve.keys().is_empty()))
}

fn available(arena: &Arena, picture: EntityId, upper: EntityId, id: EntityId) -> bool {
    if doc::folder_of(arena, id) != doc::folder_of(arena, upper)
        || !compatible(arena, id)
        || locked(arena, picture, id)
    {
        return false;
    }
    if upper == id {
        return true;
    }
    let Ok(entity) = arena.get_by_id(id) else {
        return false;
    };
    entity.property(BIND).is_none()
        && owner(arena, id).is_none_or(|old| old == upper)
        && (entity.property(OWNER).is_none() || backlink(arena, id).is_some())
}

fn check_upper(entity: &Entity) -> Result<(), String> {
    if disabled(entity) {
        return Err(tr!("limb-disabled"));
    }
    if entity.property(BIND).is_none()
        && entity.ext::<Animation>().is_some_and(|a| {
            a.channels()
                .any(|(name, curve)| name.starts_with(PREFIX) && !curve.keys().is_empty())
        })
    {
        return Err(tr!("limb-incompatible"));
    }
    Ok(())
}

/// Bind data and ordinary animation curves for one cutout chain. Changing
/// these values does not touch the document until the returned Edit runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    picture: EntityId,
    size: [u32; 2],
    revision: u64,
    movement: Clock,
    choices: Arc<[EntityId]>,
    before: Option<Binding>,
    pub(super) binding: Binding,
    pub(super) axes: Arc<[Channel; 6]>,
}

impl Rig {
    /// Start at the upper part, or reopen an existing chain from any part.
    pub fn open(arena: &Arena, picture: EntityId, layer: EntityId) -> Result<Self, String> {
        let bad = || tr!("limb-select");
        let size = picture::size(arena.get_by_id(picture).map_err(|_| bad())?).ok_or_else(bad)?;
        let upper = std::iter::once(layer)
            .chain(doc::folders_around(arena, layer))
            .find_map(|id| {
                let entity = arena.get_by_id(id).ok()?;
                entity
                    .property(BIND)
                    .map(|_| id)
                    .or_else(|| owner(arena, id))
            })
            .unwrap_or(layer);
        if picture::picture_of(arena, layer) != Some(picture)
            || picture::picture_of(arena, upper) != Some(picture)
            || !compatible(arena, upper)
        {
            return Err(bad());
        }
        if locked(arena, picture, upper) {
            return Err(tr!("timeline-locked-rows"));
        }
        let entity = arena.get_by_id(upper).map_err(|_| bad())?;
        check_upper(entity)?;
        let before = if entity.property(BIND).is_some() {
            let binding = Binding::read(upper, entity).ok_or_else(|| tr!("limb-incompatible"))?;
            if binding.parts.followers().any(|id| {
                backlink(arena, id) == Some(upper)
                    && picture::picture_of(arena, id) == Some(picture)
                    && locked(arena, picture, id)
            }) {
                return Err(tr!("timeline-locked-rows"));
            }
            Some(binding)
        } else {
            None
        };
        let choices: Arc<[_]> = picture::layers(arena, picture)
            .into_iter()
            .rev()
            .filter(|&id| available(arena, picture, upper, id))
            .collect();
        let binding = if let Some(binding) = before {
            binding
        } else {
            let i = choices.iter().position(|&id| id == upper).ok_or_else(bad)?;
            let lower = *choices
                .get(i + 1)
                .or_else(|| i.checked_sub(1).and_then(|j| choices.get(j)))
                .ok_or_else(|| tr!("limb-parts-needed"))?;
            Binding {
                parts: Parts {
                    upper,
                    lower,
                    end: None,
                },
                activated: false,
                points: [[0.25, 0.5], [0.5, 0.5], [0.75, 0.5]],
                max_bend: 180.,
                follow: true,
            }
        };
        Ok(Self {
            picture,
            size,
            revision: arena.revision(),
            movement: Clock::read(arena, picture, upper)?,
            choices,
            before,
            binding,
            axes: Arc::new(CHANNELS.map(|name| Channel::read(entity, name))),
        })
    }

    #[must_use]
    pub fn picture(&self) -> EntityId {
        self.picture
    }

    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    #[must_use]
    pub fn saved(&self) -> bool {
        self.before.is_some()
    }

    #[must_use]
    pub fn parts(&self) -> Parts {
        self.binding.parts
    }

    /// Eligible sibling layers, in palette order. Missing references are
    /// left unassigned until the artist picks their replacements.
    #[must_use]
    pub fn choices(&self) -> &[EntityId] {
        &self.choices
    }

    #[must_use]
    pub fn linked(&self) -> bool {
        self.parts().distinct() && self.parts().all().all(|id| self.choices.contains(&id))
    }

    pub fn assign(&mut self, arena: &Arena, parts: Parts) -> Result<(), String> {
        self.validate(arena)?;
        if !parts.distinct()
            || (self.saved() && parts.upper != self.parts().upper)
            || parts
                .all()
                .any(|id| !self.choices.contains(&id) && !self.parts().all().any(|old| old == id))
        {
            return Err(tr!("limb-select"));
        }
        check_upper(
            arena
                .get_by_id(parts.upper)
                .map_err(|_| tr!("limb-stale"))?,
        )?;
        if parts.upper != self.parts().upper {
            self.movement = Clock::read(arena, self.picture, parts.upper)?;
        }
        self.binding.parts = parts;
        Ok(())
    }

    /// The upper part owns the pose. Followers may have different timing
    /// for their own local transforms.
    #[must_use]
    pub fn movement_frame(&self, frame: u32) -> u32 {
        self.movement.frame(frame)
    }

    #[must_use]
    pub fn rest(&self) -> [Point; 3] {
        self.binding.rest(self.size)
    }

    /// Place one of the three rest joints in parent coordinates. Temporary
    /// coincident points are allowed while placing, never when committing.
    pub fn bind(&mut self, index: usize, at: Point) -> bool {
        let Some(point) = self.binding.points.get_mut(index) else {
            return false;
        };
        let p = std::array::from_fn(|i| at[i] / f64::from(self.size[i]));
        if !p.iter().all(|v| (-4.0..=5.).contains(v)) {
            return false;
        }
        *point = p;
        true
    }

    #[must_use]
    pub fn max_bend(&self) -> f64 {
        self.binding.max_bend
    }

    pub fn set_max_bend(&mut self, value: f64) -> bool {
        if !(0.0..=180.).contains(&value) {
            return false;
        }
        self.binding.max_bend = value;
        true
    }

    #[must_use]
    pub fn follow(&self) -> bool {
        self.binding.follow
    }

    pub fn set_follow(&mut self, follow: bool) {
        self.binding.follow = follow;
    }

    #[must_use]
    pub fn solved(&self, time: Time) -> Option<Solution> {
        solve(
            self.rest(),
            self.targets(time),
            self.max_bend(),
            self.follow(),
        )
    }

    fn validate(&self, arena: &Arena) -> Result<(), String> {
        if self.revision != arena.revision() {
            return Err(tr!("limb-stale"));
        }
        Ok(())
    }

    /// Start from the ordinary timeline view. Restore just this rig's
    /// previously linked layers to their local animation, then replace
    /// the saved pose with the draft. Pass the playhead time so each part
    /// samples its own movement. Keep camera, pins and other rigs.
    pub fn preview(&self, arena: &Arena, view: &mut FrameView, time: Time, rest: bool) {
        if let Some(binding) = self.before {
            let upper = binding.parts.upper;
            for id in binding
                .parts
                .all()
                .filter(|&id| id == upper || peer(arena, upper, id))
            {
                view.moves.retain(|(layer, _)| *layer != id);
                if let Some(local) = pose(arena, id, time, self.size).filter(|p| !p.is_still()) {
                    view.moves.push((id, local.map()));
                }
            }
        }
        if !rest
            && self.linked()
            && self.has_keys()
            && let Some(placement) = self
                .binding
                .placement(self.size, self.targets(self.movement.at(time)))
        {
            placement.apply(&mut view.moves);
        }
    }

    /// Return one reversible edit for the whole session, preserving unrelated
    /// animation channels and the artist's existing keyframe setting.
    pub fn edit(&self, arena: &Arena) -> Result<Option<Edit>, String> {
        self.validate(arena)?;
        if !self.linked() {
            return Err(tr!("limb-unlinked"));
        }
        if self.solved(Time::ZERO).is_none() {
            return Err(tr!("limb-short"));
        }
        self.write(arena, Some(self.binding))
    }

    /// Remove only this chain, its reciprocal links, and its own curves.
    pub fn unbind(&self, arena: &Arena) -> Result<Option<Edit>, String> {
        self.validate(arena)?;
        if self.before.is_none() {
            return Ok(None);
        }
        self.write(arena, None)
    }

    fn write(&self, arena: &Arena, mut binding: Option<Binding>) -> Result<Option<Edit>, String> {
        let upper = self.parts().upper;
        let entity = arena.get_by_id(upper).map_err(|_| tr!("limb-stale"))?;
        let animated = binding.is_some() && self.has_keys();
        let active = animated && (self.binding.activated || !keyframes_on(entity));
        if let Some(after) = binding.as_mut() {
            after.activated = active;
        }
        let mut tracks = Tracks::new(arena, upper);
        let mut changed = false;
        for (i, name) in CHANNELS.iter().enumerate() {
            let axis = &self.axes[i];
            let old = Channel::read(entity, name);
            if binding.is_none() || axis.curve.keys().is_empty() {
                if !old.curve.keys().is_empty() || !old.manual.is_empty() {
                    tracks.remove(name);
                    changed = true;
                }
            } else if *axis != old {
                tracks.update(name, |data| {
                    *data = axis.clone();
                    true
                });
                changed = true;
            }
        }
        let missing_track = binding.is_some()
            && anim::timeline(arena, self.picture)
                .is_none_or(|s| setup::track_of_layer(s, upper).is_none());
        if !changed && binding == self.before && !missing_track {
            return Ok(None);
        }
        let mut edit = if changed {
            tracks.finish(arena, upper, tr!("limb-title"))
        } else {
            Edit::new(tr!("limb-title"))
        };
        if animated && !keyframes_on(entity) {
            edit = edit.then(SetProperty::new(upper, super::super::KEYFRAMES, true));
        } else if !animated
            && self.binding.activated
            && keyframes_on(entity)
            && entity.ext::<Animation>().is_none_or(|a| {
                a.channels()
                    .all(|(name, curve)| CHANNELS.contains(&name) || curve.keys().is_empty())
            })
        {
            edit = edit.then(SetProperty::remove(upper, super::super::KEYFRAMES));
        }
        if let Some(before) = self.before {
            for id in before.parts.followers() {
                if !binding.is_some_and(|next| next.parts.followers().any(|p| p == id))
                    && backlink(arena, id) == Some(upper)
                    && picture::picture_of(arena, id) == Some(self.picture)
                {
                    edit = edit.then(SetProperty::remove(id, OWNER));
                }
            }
        }
        if let Some(next) = binding {
            for id in next.parts.followers() {
                if backlink(arena, id) != Some(upper) {
                    edit = edit.then(SetProperty::new(id, OWNER, Value::Entity(upper)));
                }
            }
            if self.before != binding {
                edit = edit.then(SetProperty::new(upper, BIND, next.value()));
            }
            if anim::timeline(arena, self.picture).is_none() {
                edit = edit.then(setup::create_timeline(
                    arena,
                    self.picture,
                    pins::START_FPS,
                    pins::START_LENGTH,
                    &setup::Settings::named(tr!("timeline-1")),
                ));
            } else {
                edit = setup::with_layer_track(arena, self.picture, upper, edit);
            }
        } else {
            edit = edit.then(SetProperty::remove(upper, BIND));
        }
        Ok(Some(edit))
    }
}
