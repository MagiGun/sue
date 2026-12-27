//! Rigid links between members of one camera. The layer stack, the
//! camera relation and each model's own placement remain independent.

#[cfg(test)]
mod tests;
mod transform;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use sue_core::txn::{Relate, Unrelate};
use sue_core::{Arena, EntityId, Relation, Value};

use super::{CAMERA, Placement, check_member, direct_owner, member};
use crate::anim::{self, motion};
use crate::composite::FrameView;
use crate::doc::Edit;
use crate::figure;
use transform::{Axes, Transform};

type Point = [f32; 3];
const LINK: &str = "sue.paint.world_parent";
const JOINT: &str = "figure.joint";
const NAME: &str = "figure.joint_name";
const COUNT: &str = "figure.joint_count";
const ABOVE: &str = "figure.joint_parent";

/// A direct member's origin, or a joint of its posed figure. A joint
/// number is an index in [`figure::Body::joints`], including imported rigs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parent {
    /// Direct member of the same World Space camera.
    pub member: EntityId,
    /// None follows the member's origin independently of its model.
    pub joint: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    Link,
    Cycle,
    Joint,
    Transform,
}

impl Fault {
    fn message(self) -> String {
        match self {
            Self::Link => tr!("world-parent-missing"),
            Self::Cycle => tr!("world-parent-cycle"),
            Self::Joint => tr!("world-parent-joint"),
            Self::Transform => tr!("world-model-transform"),
        }
    }
}

fn edge(arena: &Arena, id: EntityId) -> Result<Option<Relation>, Fault> {
    let links = arena.relations();
    match links.targets(id, LINK).as_slice() {
        [] => Ok(None),
        [target] => links.get(id, LINK, *target).map(Some).ok_or(Fault::Link),
        _ => Err(Fault::Link),
    }
}

fn target(link: &Relation) -> Result<Parent, Fault> {
    let joint = match link.properties.get(JOINT) {
        Some(value) => Some(
            value
                .as_i64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or(Fault::Joint)?,
        ),
        None if link.properties.is_empty() => None,
        None => return Err(Fault::Joint),
    };
    Ok(Parent {
        member: link.to,
        joint,
    })
}

/// The recorded link, including a joint that has since disappeared.
/// [`parent_valid`] checks whether the full chain still resolves.
#[must_use]
pub fn parent(arena: &Arena, child: EntityId) -> Option<Parent> {
    let link = edge(arena, member(arena, child)).ok()??;
    target(&link).ok()
}

/// True even for damaged or ambiguous links that can only be released.
#[must_use]
pub fn has_parent(arena: &Arena, child: EntityId) -> bool {
    !arena
        .relations()
        .targets(member(arena, child), LINK)
        .is_empty()
}

/// Direct children in stable entity order, including hidden members.
#[must_use]
pub fn children(arena: &Arena, id: EntityId) -> Vec<EntityId> {
    arena.relations().sources(member(arena, id), LINK)
}

pub(super) fn linked(arena: &Arena, id: EntityId) -> bool {
    !arena.relations().targets(id, LINK).is_empty()
        || !arena.relations().sources(id, LINK).is_empty()
}

// A relation edit increments the arena revision but neither layer's.
// Include the endpoints and all data affecting joint resolution.
pub(crate) fn parent_stamp(arena: &Arena, child: EntityId) -> Option<(EntityId, u64)> {
    let link = edge(arena, child).ok()??;
    let mut hash = DefaultHasher::new();
    link.from.hash(&mut hash);
    link.to.hash(&mut hash);
    direct_owner(arena, link.to).hash(&mut hash);
    link.properties.len().hash(&mut hash);
    for key in [JOINT, COUNT, ABOVE] {
        link.properties
            .get(key)
            .and_then(Value::as_i64)
            .hash(&mut hash);
    }
    for key in [NAME, figure::KIND] {
        link.properties
            .get(key)
            .and_then(Value::as_str)
            .hash(&mut hash);
    }
    Some((link.to, hash.finish()))
}

// Do not store the imported rig's cache key. It changes with material
// edits. These fields also survive a duplicate with a new model id.
struct Rig {
    kind: &'static str,
    joints: Vec<figure::Joint>,
    frames: Vec<(Point, Axes)>,
    scale: f32,
}

impl Rig {
    fn load(arena: &Arena, layer: EntityId, frame: Option<&FrameView>) -> Option<Self> {
        let model = arena.get_by_id(figure::of_layer(arena, layer)?).ok()?;
        let (body, pose) = crate::three::figure_at(model, frame.and_then(|f| f.figure(layer)));
        Some(Self {
            kind: body.kind.key(),
            joints: body.joints(),
            frames: figure::solve(&pose, &body),
            scale: body.place.scale,
        })
    }

    fn describe(&self, link: &mut Relation, index: usize) -> Result<(), Fault> {
        let joint = self.joints.get(index).ok_or(Fault::Joint)?;
        link.properties.set(JOINT, index as i64);
        link.properties.set(NAME, joint.name);
        link.properties.set(figure::KIND, self.kind);
        link.properties.set(COUNT, self.joints.len() as i64);
        link.properties
            .set(ABOVE, joint.parent.map_or(-1, |i| i as i64));
        Ok(())
    }

    fn at(&self, index: usize, saved: Option<&Relation>) -> Result<Transform, Fault> {
        if let Some(saved) = saved {
            let mut current = Relation::new(saved.from, LINK, saved.to);
            self.describe(&mut current, index)?;
            if current.properties != saved.properties {
                return Err(Fault::Joint);
            }
        }
        // solve already applies the intrinsic model placement to joint
        // origins and axes. Its scale still applies to offsets from there.
        let &(position, axes) = self.frames.get(index).ok_or(Fault::Joint)?;
        let joint = Transform {
            position,
            axes,
            scale: self.scale,
        };
        joint.valid().then_some(joint).ok_or(Fault::Joint)
    }
}

// One resolver per shot, including probes. Each ancestor transform and
// each posed skeleton is evaluated at most once per shot.
pub(super) struct Resolver<'a> {
    arena: &'a Arena,
    world: EntityId,
    frame: Option<&'a FrameView>,
    ready: HashMap<EntityId, Result<Transform, Fault>>,
    rigs: HashMap<EntityId, Option<Rig>>,
}

impl<'a> Resolver<'a> {
    pub(super) fn new(arena: &'a Arena, world: EntityId, frame: Option<&'a FrameView>) -> Self {
        Self {
            arena,
            world,
            frame,
            ready: HashMap::new(),
            rigs: HashMap::new(),
        }
    }

    fn local(&self, id: EntityId) -> Option<Placement> {
        if direct_owner(self.arena, id) != Some(self.world) {
            return None;
        }
        let layer = self.arena.get_by_id(id).ok()?;
        Some(
            self.frame
                .and_then(|f| f.world_placement(id))
                .filter(|at| {
                    Placement::SCALES.contains(&at.scale)
                        && at.values().iter().all(|(_, v)| v.is_finite())
                })
                .unwrap_or_else(|| Placement::of(layer)),
        )
    }

    fn rig(&mut self, id: EntityId) -> Result<&Rig, Fault> {
        self.rigs
            .entry(id)
            .or_insert_with(|| Rig::load(self.arena, id, self.frame))
            .as_ref()
            .ok_or(Fault::Joint)
    }

    fn anchor(
        &mut self,
        base: Transform,
        parent: Parent,
        link: Option<&Relation>,
    ) -> Result<Transform, Fault> {
        let Some(index) = parent.joint else {
            return Ok(base);
        };
        let offset = self.rig(parent.member)?.at(index, link)?;
        base.compose(offset).ok_or(Fault::Transform)
    }

    // Iterative traversal bounds stack usage even on a malformed file.
    fn evaluate(&mut self, id: EntityId) -> Result<Transform, Fault> {
        let mut cursor = id;
        let mut seen = HashSet::new();
        let mut path = Vec::new();
        let mut result = loop {
            if let Some(found) = self.ready.get(&cursor) {
                break *found;
            }
            if !seen.insert(cursor) {
                break Err(Fault::Cycle);
            }
            if self.arena.relations().targets(cursor, CAMERA) != [self.world] {
                break Err(Fault::Link);
            }
            let Some(at) = self.local(cursor) else {
                break Err(Fault::Link);
            };
            let local = Transform::of(at);
            match edge(self.arena, cursor) {
                Ok(None) => {
                    self.ready.insert(cursor, Ok(local));
                    break Ok(local);
                }
                Ok(Some(link)) => {
                    cursor = link.to;
                    path.push((link, local));
                }
                Err(error) => break Err(error),
            }
        };
        while let Some((link, local)) = path.pop() {
            result = result.and_then(|base| {
                self.anchor(base, target(&link)?, Some(&link))?
                    .compose(local)
                    .ok_or(Fault::Transform)
            });
            self.ready.insert(link.from, result);
        }
        result
    }

    pub(super) fn placement(&mut self, id: EntityId) -> Option<Placement> {
        let id = member(self.arena, id);
        let local = self.local(id)?;
        if self.arena.relations().targets(id, LINK).is_empty() {
            return Some(local);
        }
        // A stale link must not make the layer disappear or skip a shot.
        Some(
            self.evaluate(id)
                .map_or(local, |at| at.placement(local.turn)),
        )
    }
}

/// Whether an existing link, its joint and all ancestors still resolve.
#[must_use]
pub fn parent_valid(arena: &Arena, child: EntityId) -> bool {
    let id = member(arena, child);
    direct_owner(arena, id).is_some_and(|world| {
        parent(arena, id).is_some() && Resolver::new(arena, world, None).evaluate(id).is_ok()
    })
}

/// Evaluated layer placement, including parent motion and live previews.
/// A broken chain falls back to this member's own placement.
#[must_use]
pub fn resolved(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    frame: Option<&FrameView>,
) -> Option<Placement> {
    Resolver::new(arena, world, frame).placement(id)
}

/// The proposed parent origin or posed joint frame in world space.
#[must_use]
pub fn socket(
    arena: &Arena,
    world: EntityId,
    parent: Parent,
    frame: Option<&FrameView>,
) -> Option<Placement> {
    let mut resolver = Resolver::new(arena, world, frame);
    let base = resolver.evaluate(parent.member).ok()?;
    let near = resolver.local(parent.member)?.turn;
    Some(resolver.anchor(base, parent, None).ok()?.placement(near))
}

/// A frozen attachment frame. Preparing this once at pointer-down keeps
/// the ancestry traversal and figure solve out of each drag event.
#[derive(Clone, Copy, Debug)]
pub struct PlacementFrame {
    /// Authored values at the playhead.
    pub local: Placement,
    /// Transform displayed at the same instant.
    pub displayed: Placement,
    anchor: Option<Transform>,
}

impl PlacementFrame {
    /// Convert a proposed world transform into editable local channels,
    /// preserving the exact values of unaffected channels.
    #[must_use]
    pub fn to_local(&self, world_at: Placement) -> Option<Placement> {
        let desired = Transform::of(world_at);
        if !desired.valid() {
            return None;
        }
        let Some(anchor) = self.anchor else {
            return Placement::SCALES
                .contains(&world_at.scale)
                .then_some(world_at);
        };
        let before = self.displayed;
        let local = self.local;
        let near = [0, 1, 2].map(|i| local.turn[i] + (world_at.turn[i] - before.turn[i]));
        let mut result = anchor.relative(desired, near)?;
        if world_at.turn == before.turn {
            result.turn = local.turn;
        }
        if world_at.scale == before.scale {
            result.scale = local.scale;
        }
        if world_at.position == before.position {
            result.position = local.position;
        }
        Some(result)
    }
}

/// The member's placement and attachment at a frame, for a gesture.
#[must_use]
pub fn placement_frame(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    frame: Option<&FrameView>,
) -> Option<PlacementFrame> {
    let mut resolver = Resolver::new(arena, world, frame);
    let id = member(arena, id);
    let local = resolver.local(id)?;
    let Some(link) = edge(arena, id).ok()? else {
        return Some(PlacementFrame {
            local,
            displayed: local,
            anchor: None,
        });
    };
    let displayed = resolver.evaluate(id).ok()?.placement(local.turn);
    let base = resolver.evaluate(link.to).ok()?;
    let anchor = resolver
        .anchor(base, target(&link).ok()?, Some(&link))
        .ok()?;
    Some(PlacementFrame {
        local,
        displayed,
        anchor: Some(anchor),
    })
}

/// Convert a world-space gesture to the authored placement to preview,
/// key or commit. Use the same frame as at the start of the gesture.
#[must_use]
pub fn to_local(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    world_at: Placement,
    frame: Option<&FrameView>,
) -> Option<Placement> {
    placement_frame(arena, world, id, frame)?.to_local(world_at)
}

fn writable(arena: &Arena, world: EntityId, id: EntityId, visible: bool) -> Result<(), String> {
    check_member(arena, world, id, visible)?;
    if arena.relations().targets(id, CAMERA) != [world] {
        return Err(Fault::Link.message());
    }
    if let Some(picture) = sue_model::picture::picture_of(arena, id)
        && let Some(sequence) = anim::timeline(arena, picture)
        && let Some(row) = anim::setup::track_of_layer(sequence, id)
            .or_else(|| anim::track_for_layer(arena, sequence, id))
        && !anim::editing::range::editable(arena, &sequence.tracks[row])
    {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(())
}

fn remove(arena: &Arena, child: EntityId, mut edit: Edit) -> Edit {
    for old in arena.relations().targets(child, LINK) {
        edit = edit.then(Unrelate::new(child, LINK, old));
    }
    edit
}

/// Link or reparent a member at its current world position and orientation.
/// Pass the playhead frame when the parent or any ancestor is animated.
///
/// # Errors
/// Rejects invalid links, locks, existing child placement curves and local
/// scales that cannot represent the current appearance.
pub fn bind(
    arena: &Arena,
    world: EntityId,
    child: EntityId,
    parent: Parent,
    frame: Option<&FrameView>,
) -> Result<Edit, String> {
    link_at(arena, world, child, parent, frame, false)
}

/// Like [`bind`], placing the child's origin exactly at the joint or
/// member origin while preserving world orientation and size.
///
/// # Errors
/// Same as [`bind`].
pub fn snap(
    arena: &Arena,
    world: EntityId,
    child: EntityId,
    parent: Parent,
    frame: Option<&FrameView>,
) -> Result<Edit, String> {
    link_at(arena, world, child, parent, frame, true)
}

fn link_at(
    arena: &Arena,
    world: EntityId,
    child: EntityId,
    parent: Parent,
    frame: Option<&FrameView>,
    snap: bool,
) -> Result<Edit, String> {
    writable(arena, world, child, true)?;
    writable(arena, world, parent.member, false)?;
    if motion::placement_keyed(arena, child) {
        return Err(tr!("world-parent-keys"));
    }
    if let Some(old) = edge(arena, child).map_err(Fault::message)? {
        writable(arena, world, old.to, false)?;
    }
    let mut seen = HashSet::from([child]);
    let mut cursor = parent.member;
    loop {
        if !seen.insert(cursor) {
            return Err(Fault::Cycle.message());
        }
        let Some(link) = edge(arena, cursor).map_err(Fault::message)? else {
            break;
        };
        cursor = link.to;
    }

    let mut resolver = Resolver::new(arena, world, frame);
    let mut desired = resolver.evaluate(child).map_err(Fault::message)?;
    let base = resolver.evaluate(parent.member).map_err(Fault::message)?;
    let anchor = resolver
        .anchor(base, parent, None)
        .map_err(Fault::message)?;
    let mut link = Relation::new(child, LINK, parent.member);
    if let Some(index) = parent.joint {
        resolver
            .rig(parent.member)
            .map_err(Fault::message)?
            .describe(&mut link, index)
            .map_err(Fault::message)?;
    }
    if snap {
        desired.position = anchor.position;
    }
    let near = resolver
        .local(child)
        .ok_or_else(|| Fault::Link.message())?
        .turn;
    let at = anchor
        .relative(desired, near)
        .ok_or_else(|| Fault::Transform.message())?;
    let name = if snap {
        tr!("world-parent-snap")
    } else {
        tr!("world-parent-bind")
    };
    Ok(remove(arena, child, Edit::new(name))
        .then(Relate::new(link))
        .then(super::place(arena, world, child, &at)?))
}

/// Stop following and retain the current world placement. A stale link
/// already displays the local placement, so removing it needs no rewrite.
///
/// # Errors
/// Missing link, protected member, existing local placement keys or a
/// resulting world scale outside the editable range.
pub fn release(
    arena: &Arena,
    world: EntityId,
    child: EntityId,
    frame: Option<&FrameView>,
) -> Result<Edit, String> {
    writable(arena, world, child, false)?;
    if arena.relations().targets(child, LINK).is_empty() {
        return Err(Fault::Link.message());
    }
    let mut edit = remove(arena, child, Edit::new(tr!("world-parent-release")));
    let mut resolver = Resolver::new(arena, world, frame);
    if let Ok(at) = resolver.evaluate(child) {
        let old = parent(arena, child).ok_or_else(|| Fault::Link.message())?;
        writable(arena, world, old.member, false)?;
        if motion::placement_keyed(arena, child) {
            return Err(tr!("world-parent-keys"));
        }
        let near = resolver
            .local(child)
            .ok_or_else(|| Fault::Link.message())?
            .turn;
        let at = Transform::of(Placement::default())
            .relative(at, near)
            .ok_or_else(|| Fault::Transform.message())?;
        for set in at.edits(child) {
            edit = edit.then(set);
        }
    }
    Ok(edit)
}

// Cel conversion moves the direct member's identity to the exposure
// folder. Keep both its parent and all of its children on the same track.
pub(super) fn transfer(arena: &Arena, from: EntityId, to: EntityId, mut edit: Edit) -> Edit {
    for mut link in arena.relations().involving(from) {
        if link.kind != LINK {
            continue;
        }
        edit = edit.then(Unrelate::new(link.from, LINK, link.to));
        if link.from == from {
            link.from = to;
        }
        if link.to == from {
            link.to = to;
        }
        edit = edit.then(Relate::new(link));
    }
    edit
}
