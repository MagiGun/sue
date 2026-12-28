//! Two-bone cutout animation for sibling layers and folders. The upper part
//! owns the bind pose and ordinary animation curves. Reciprocal references
//! prevent a duplicated upper layer from taking over someone else's arm.
//! All geometry is in parent space, so an outer peg or camera still works.

mod draft;
mod keys;
mod solver;
#[cfg(test)]
mod tests;

use super::{CopiedKey, Ease, Edit, graph::Channel, keyframes_on};
use crate::{
    anim::{self, setup},
    composite::{self, FrameView},
    doc, three,
};
use std::sync::Arc;
use sue_core::{Arena, Entity, EntityId, Time, Value};
use sue_model::{Animation, Curve, picture};

pub use draft::Rig;
pub use solver::{Point, Solution, Targets, solve};

const BIND: &str = "anim.limb";
const OWNER: &str = "anim.limb.upper";
const VERSION: i64 = 1;
pub(super) const PREFIX: &str = "layer.limb.";
const CHANNELS: [&str; 6] = [
    "layer.limb.root.x",
    "layer.limb.root.y",
    "layer.limb.goal.x",
    "layer.limb.goal.y",
    "layer.limb.flip",
    "layer.limb.twist",
];
const FLIP: usize = 4;

/// The third part is optional. It rotates about the solved tip and can
/// follow the forearm, or hold its own angle for a planted foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub upper: EntityId,
    pub lower: EntityId,
    pub end: Option<EntityId>,
}

impl Parts {
    fn followers(self) -> impl Iterator<Item = EntityId> {
        [Some(self.lower), self.end].into_iter().flatten()
    }

    fn all(self) -> impl Iterator<Item = EntityId> {
        std::iter::once(self.upper).chain(self.followers())
    }

    fn distinct(self) -> bool {
        self.upper != self.lower
            && self
                .end
                .is_none_or(|end| end != self.upper && end != self.lower)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Binding {
    parts: Parts,
    activated: bool,
    // Fractions of picture width and height keep binds and keys aligned
    // when the artist resamples the whole picture.
    points: [Point; 3],
    max_bend: f64,
    follow: bool,
}

impl Binding {
    fn read(upper: EntityId, entity: &Entity) -> Option<Self> {
        let Value::List(fields) = entity.property(BIND)? else {
            return None;
        };
        let [
            Value::Int(VERSION),
            Value::Bool(activated),
            Value::Entity(lower),
            Value::Vec2(a),
            Value::Vec2(b),
            Value::Vec2(c),
            Value::Float(max_bend),
            Value::Bool(follow),
            tail @ ..,
        ] = fields.as_slice()
        else {
            return None;
        };
        let end = match tail {
            [] => None,
            [Value::Entity(end)] => Some(*end),
            _ => return None,
        };
        let parts = Parts {
            upper,
            lower: *lower,
            end,
        };
        let points = [*a, *b, *c];
        if !parts.distinct()
            || parts.all().any(|id| id.is_nil())
            || !points.iter().flatten().all(|n| (-4.0..=5.).contains(n))
            || !(0.0..=180.).contains(max_bend)
        {
            return None;
        }
        Some(Self {
            parts,
            activated: *activated,
            points,
            max_bend: *max_bend,
            follow: *follow,
        })
    }

    fn value(self) -> Value {
        let [a, b, c] = self.points;
        let mut list = vec![
            Value::Int(VERSION),
            Value::Bool(self.activated),
            Value::Entity(self.parts.lower),
            Value::Vec2(a),
            Value::Vec2(b),
            Value::Vec2(c),
            Value::Float(self.max_bend),
            Value::Bool(self.follow),
        ];
        if let Some(end) = self.parts.end {
            list.push(Value::Entity(end));
        }
        Value::List(list)
    }

    fn rest(self, size: [u32; 2]) -> [Point; 3] {
        self.points
            .map(|p| std::array::from_fn(|i| p[i] * f64::from(size[i])))
    }

    fn placement(self, size: [u32; 2], targets: Targets) -> Option<Placement> {
        let points = self.rest(size);
        let solution = solve(points, targets, self.max_bend, self.follow)?;
        Some(Placement {
            parts: self.parts,
            points,
            solution,
        })
    }
}

fn backlink(arena: &Arena, id: EntityId) -> Option<EntityId> {
    match arena.get_by_id(id).ok()?.property(OWNER)? {
        Value::Entity(owner) => Some(*owner),
        _ => None,
    }
}

fn owner(arena: &Arena, id: EntityId) -> Option<EntityId> {
    let upper = backlink(arena, id)?;
    let binding = Binding::read(upper, arena.get_by_id(upper).ok()?)?;
    binding
        .parts
        .followers()
        .any(|part| part == id)
        .then_some(upper)
}

fn compatible(arena: &Arena, id: EntityId) -> bool {
    let Ok(entity) = arena.get_by_id(id) else {
        return false;
    };
    (picture::LayerKind::of(entity) == picture::LayerKind::Raster
        || crate::vector::is_vector(arena, id)
        || doc::is_folder(arena, id))
        && !crate::camera::is_camera(arena, id)
        && !three::is_3d(arena, id)
        && three::world::owner(arena, id).is_none()
        && setup::standalone_layer(arena, id)
}

fn peer(arena: &Arena, upper: EntityId, id: EntityId) -> bool {
    backlink(arena, id) == Some(upper)
        && picture::picture_of(arena, id) == picture::picture_of(arena, upper)
        && doc::folder_of(arena, id) == doc::folder_of(arena, upper)
        && arena
            .get_by_id(id)
            .is_ok_and(|e| e.property(BIND).is_none())
        && compatible(arena, id)
}

pub(super) fn channels(arena: &Arena, layer: EntityId) -> impl Iterator<Item = String> {
    let bound = arena
        .get_by_id(layer)
        .ok()
        .and_then(|e| Binding::read(layer, e))
        .is_some();
    CHANNELS
        .into_iter()
        .filter(move |_| bound)
        .map(str::to_owned)
}

pub(super) fn accepts(arena: &Arena, layer: EntityId, keys: &[CopiedKey]) -> bool {
    let mut bound = None;
    keys.iter().all(|key| {
        !key.channel.starts_with(PREFIX)
            || (CHANNELS.contains(&key.channel.as_str())
                && *bound.get_or_insert_with(|| channels(arena, layer).next().is_some()))
    })
}

pub(super) struct Placement {
    parts: Parts,
    points: [Point; 3],
    solution: Solution,
}

impl Placement {
    pub(super) fn apply(&self, moves: &mut Vec<(EntityId, [f32; 6])>) {
        for (i, id) in self.parts.all().enumerate() {
            let Some(map) = self.solution.map(self.points[i], i) else {
                continue;
            };
            if let Some((_, local)) = moves.iter_mut().find(|(layer, _)| *layer == id) {
                *local = composite::compose(map, *local);
            } else {
                moves.push((id, map));
            }
        }
    }
}

/// Called once per enabled, animated layer. No document scans or key copies
/// in the playback path. A detached lower part suspends the whole chain.
pub(super) fn sample(
    arena: &Arena,
    upper: EntityId,
    entity: &Entity,
    time: Time,
    size: [u32; 2],
) -> Option<Placement> {
    let mut binding = Binding::read(upper, entity)?;
    if !compatible(arena, upper) || !peer(arena, upper, binding.parts.lower) {
        return None;
    }
    binding.parts.end = binding.parts.end.filter(|&end| peer(arena, upper, end));
    let anim = entity.ext::<Animation>()?;
    let axes = CHANNELS.map(|name| anim.channel(name));
    if !axes.iter().flatten().any(|curve| !curve.keys().is_empty()) {
        return None;
    }
    let targets = keys::read(binding.rest(size), size, time, |i| axes[i]);
    binding.placement(size, targets)
}

/// Duplicate Layers copies each top-level root separately. When several
/// selected siblings belong to one chain, join their copies to each other.
/// Whole folders already remap their descendants in a single block.
pub(crate) fn relink_copies(
    arena: &Arena,
    originals: &[EntityId],
    copies: &[EntityId],
    mut edit: Edit,
) -> Edit {
    use sue_core::txn::SetProperty;
    if originals.len() < 2 {
        return edit;
    }
    for (&id, &copied) in originals.iter().zip(copies) {
        let Some(mut binding) = arena.get_by_id(id).ok().and_then(|e| Binding::read(id, e)) else {
            continue;
        };
        let remap = |part| {
            if !peer(arena, id, part) {
                return None;
            }
            let i = originals.iter().position(|&old| old == part)?;
            copies.get(i).copied()
        };
        let Some(lower) = remap(binding.parts.lower) else {
            continue;
        };
        binding.parts = Parts {
            upper: copied,
            lower,
            end: binding.parts.end.and_then(remap),
        };
        edit = edit.then(SetProperty::new(copied, BIND, binding.value()));
        for part in binding.parts.followers() {
            edit = edit.then(SetProperty::new(part, OWNER, Value::Entity(copied)));
        }
    }
    edit
}
