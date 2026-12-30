//! The motion in a file: how its bones stand at each frame. Only curves
//! that move, turn or scale a bone or what it hangs from are read, from
//! the one layer that has the most of them.

use std::collections::HashMap;

use super::read::Node;
use super::rig::Rig;
use super::scene::{self, Object};
use super::transform::{Affine, Placed, World, bad};
use super::{charge, invalid, large};

/// FBX counts time in this many parts of a second.
const TICKS: f64 = 46_186_158_000.;
const MAX_FRAMES: usize = 100_000;
/// Bones times frames.
const MAX_STANDS: usize = 1_400_000;

/// Bones as they stand frame by frame, in metres with Y up.
pub(crate) struct Take {
    /// Seconds a frame.
    pub time: f64,
    /// Each bone's name, its parent and where it is at rest. The first
    /// is the root of all others.
    pub bones: Vec<(String, Option<usize>, [f32; 3])>,
    /// For each frame and bone, where it is.
    pub at: Vec<[f32; 3]>,
    /// For each frame and bone, how it has turned since the rest.
    pub turns: Vec<[[f32; 3]; 3]>,
}

struct Curve {
    /// Its time in seconds, its value, and how the next is reached: its
    /// slope here and there, a straight line or a hold.
    keys: Vec<(f64, f64, Way)>,
}

#[derive(Clone, Copy)]
enum Way {
    Line,
    Hold,
    Bend([f64; 2]),
}

impl Curve {
    fn read(node: &Node<'_>, work: &mut usize) -> Result<Self, String> {
        let list = |key| node.child(key).ok_or_else(invalid)?.array();
        let (times, values) = (list("KeyTime")?, list("KeyValueFloat")?);
        if times.len() != values.len() {
            return Err(invalid());
        }
        charge(work, times.len())?;
        // One set of flags and slopes serves a run of keys.
        let runs = match (node.child("KeyAttrFlags"), node.child("KeyAttrRefCount")) {
            (Some(flags), Some(counts)) => Some((flags.array()?, counts.array()?)),
            _ => None,
        };
        let slopes = node
            .child("KeyAttrDataFloat")
            .and_then(|data| data.array().ok());
        let mut keys: Vec<(f64, f64, Way)> = Vec::with_capacity(times.len());
        let (mut run, mut left) = (0, 0);
        for i in 0..times.len() {
            let mut way = Way::Line;
            if let Some((flags, counts)) = runs {
                while left == 0 && run < counts.len() {
                    left = usize::try_from(counts.index(run)?).map_err(|_| invalid())?;
                    run += 1;
                }
                left = left.saturating_sub(1);
                if run > 0 && run <= flags.len() {
                    let flag = flags.index(run - 1)?;
                    let bend = slopes.and_then(|s| s.vector::<4>(run - 1).ok());
                    if flag & 2 != 0 {
                        way = Way::Hold;
                    } else if flag & 8 != 0
                        && let Some([here, there, ..]) = bend
                        // An automatic slope is left at zero.
                        && (flag & 0x100 == 0 || here != 0. || there != 0.)
                    {
                        way = Way::Bend([here, there]);
                    }
                }
            }
            let time = times.ticks(i)? / TICKS;
            if keys.last().is_some_and(|(last, ..)| time < *last) {
                return Err(invalid());
            }
            let [value] = values.vector::<1>(i)?;
            keys.push((time, value, way));
        }
        Ok(Self { keys })
    }

    fn at(&self, time: f64) -> f64 {
        let next = self.keys.partition_point(|(key, ..)| *key <= time + 1e-6);
        let Some(&(from, value, way)) = next.checked_sub(1).map(|i| &self.keys[i]) else {
            return self.keys[0].1;
        };
        let Some(&(to, target, _)) = self.keys.get(next) else {
            return value;
        };
        let long = to - from;
        let t = ((time - from) / long).clamp(0., 1.);
        match way {
            Way::Hold => value,
            Way::Line => value + (target - value) * t,
            Way::Bend([here, there]) => {
                let (t2, t3) = (t * t, t * t * t);
                (2. * t3 - 3. * t2 + 1.) * value
                    + (t3 - 2. * t2 + t) * long * here
                    + (3. * t2 - 2. * t3) * target
                    + (t3 - t2) * long * there
            }
        }
    }
}

/// What moves one Model: for its place, turn and size, the three axes.
#[derive(Default)]
struct Moves([[Option<Curve>; 3]; 3]);

impl Moves {
    fn count(&self) -> usize {
        self.0.iter().flatten().flatten().count()
    }
}

fn frame_time(tree: &Node<'_>) -> Result<f64, String> {
    let mut mode = 0.;
    let mut own = 0.;
    if let Some(settings) = tree.child("GlobalSettings") {
        mode = settings.scalar("TimeMode", 0.)?;
        own = settings.scalar("CustomFrameRate", 0.)?;
    }
    let rate = match mode as i32 {
        1 => 120.,
        2 => 100.,
        3 => 60.,
        4 => 50.,
        5 => 48.,
        8 | 9 => 30_000. / 1001.,
        10 => 25.,
        11 => 24.,
        13 => 24_000. / 1001.,
        14 if (1. ..=1000.).contains(&own) => own,
        15 => 96.,
        16 => 72.,
        17 => 60_000. / 1001.,
        _ => 30.,
    };
    Ok(1. / rate)
}

/// The curves of the layer that moves the most of `wanted`.
fn moves(
    tree: &Node<'_>,
    objects: &[Object<'_>],
    wanted: &[bool],
    work: &mut usize,
) -> Result<HashMap<usize, Moves>, String> {
    let ids: HashMap<i64, usize> = objects
        .iter()
        .enumerate()
        .map(|(at, object)| Ok((object.node.integer(0)?, at)))
        .collect::<Result<_, String>>()?;
    // Curves on a node's axes, nodes on a Model's place, and their layer.
    let mut curves: HashMap<usize, [Option<usize>; 3]> = HashMap::new();
    let mut nodes: Vec<(usize, usize, usize)> = Vec::new();
    let mut layers: HashMap<usize, usize> = HashMap::new();
    let links = tree.child("Connections").ok_or_else(invalid)?;
    for link in links.children.iter().filter(|c| c.key == "C") {
        let (Some(&from), Some(&to)) = (ids.get(&link.integer(1)?), ids.get(&link.integer(2)?))
        else {
            continue;
        };
        match (objects[from].node.key, objects[to].node.key) {
            ("AnimationCurve", "AnimationCurveNode") => {
                let axis = ["d|X", "d|Y", "d|Z"]
                    .into_iter()
                    .position(|axis| link.string(3) == Some(axis));
                if let Some(axis) = axis {
                    curves.entry(to).or_default()[axis] = Some(from);
                }
            }
            ("AnimationCurveNode", "Model") if wanted[to] => {
                let what = ["Lcl Translation", "Lcl Rotation", "Lcl Scaling"]
                    .into_iter()
                    .position(|what| link.string(3) == Some(what));
                if let Some(what) = what {
                    nodes.push((from, to, what));
                }
            }
            ("AnimationCurveNode", "AnimationLayer") => {
                layers.insert(from, to);
            }
            _ => {}
        }
    }
    nodes.retain(|(node, ..)| curves.contains_key(node));
    let mut busy: HashMap<Option<usize>, usize> = HashMap::new();
    for (node, ..) in &nodes {
        *busy.entry(layers.get(node).copied()).or_default() += 1;
    }
    let most = busy
        .into_iter()
        .max_by_key(|&(layer, count)| (count, std::cmp::Reverse(layer)))
        .map(|(layer, _)| layer);
    let mut out: HashMap<usize, Moves> = HashMap::new();
    for (node, model, what) in nodes {
        if Some(layers.get(&node).copied()) != most {
            continue;
        }
        for (axis, curve) in curves[&node].iter().enumerate() {
            if let Some(curve) = curve {
                let curve = Curve::read(objects[*curve].node, work)?;
                if !curve.keys.is_empty() {
                    out.entry(model).or_default().0[what][axis] = Some(curve);
                }
            }
        }
    }
    Ok(out)
}

/// How each bone stands when the mesh is bound to it, or in the file's
/// own pose where nothing says so.
fn rest(objects: &[Object<'_>], bones: &[(usize, Option<usize>)]) -> Result<Vec<Affine>, String> {
    let mut bound: HashMap<i64, Affine> = HashMap::new();
    let matrix = |node: &Node<'_>| Ok::<_, String>(Affine::matrix(&node.array()?.vector::<16>(0)?));
    for object in objects {
        if object.node.key == "Pose" {
            for place in object.node.children.iter().filter(|n| n.key == "PoseNode") {
                if let (Some(id), Some(at)) = (place.child("Node"), place.child("Matrix")) {
                    bound.insert(id.integer(0)?, matrix(at)?);
                }
            }
        }
    }
    for object in objects {
        if let (Some("Cluster"), Some(bone), Some(at)) = (
            object.node.string(2),
            object.source,
            object.node.child("TransformLink"),
        ) {
            bound.insert(objects[bone].node.integer(0)?, matrix(at)?);
        }
    }
    let mut out: Vec<Affine> = Vec::with_capacity(bones.len());
    for &(model, parent) in bones {
        let still = |model: usize| {
            let (world, _) = objects[model].world.ok_or_else(bad)?;
            Ok::<_, String>(world.pose)
        };
        let place = match (bound.get(&objects[model].node.integer(0)?), parent) {
            (Some(at), _) => *at,
            (None, Some(parent)) => out[parent]
                .compose(still(bones[parent].0)?.inverse()?)
                .compose(still(model)?),
            (None, None) => still(model)?,
        };
        out.push(place);
    }
    Ok(out)
}

pub(super) fn read(tree: &Node<'_>) -> Result<Take, String> {
    let nothing = || tr!("model-fbx-still");
    let axes = Affine::axes(tree)?;
    let objects = scene::models(tree)?;
    let rig = Rig::read(&objects, axes)?;
    // The skeleton with the most bones, without loose controls.
    let mut root = Vec::with_capacity(rig.bones.len());
    let mut size = vec![0_usize; rig.bones.len()];
    for (at, bone) in rig.bones.iter().enumerate() {
        root.push(bone.parent.map_or(at, |parent| root[parent]));
        size[root[at]] += 1;
    }
    let main = (0..size.len())
        .max_by_key(|&at| (size[at], std::cmp::Reverse(at)))
        .ok_or_else(nothing)?;
    let mut place = vec![0; rig.bones.len()];
    let mut bones: Vec<(usize, Option<usize>)> = Vec::with_capacity(size[main]);
    for (at, bone) in rig.bones.iter().enumerate() {
        if root[at] == main {
            place[at] = bones.len();
            bones.push((bone.model, bone.parent.map(|parent| place[parent])));
        }
    }
    // Everything a bone hangs from can move it.
    let mut wanted = vec![false; objects.len()];
    for &(model, _) in &bones {
        let mut next = Some(model);
        while let Some(at) = next.filter(|&at| !wanted[at]) {
            wanted[at] = true;
            next = objects[at].source;
        }
    }
    let mut work = 8_000_000;
    let moves = moves(tree, &objects, &wanted, &mut work)?;
    let spans = moves
        .values()
        .flat_map(|moves| moves.0.iter().flatten().flatten())
        .map(|curve| (curve.keys[0].0, curve.keys[curve.keys.len() - 1].0));
    let (start, end) = spans
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        .filter(|_| moves.values().any(|moves| moves.count() > 0))
        .ok_or_else(nothing)?;
    let time = frame_time(tree)?;
    let frames = ((end - start) / time).round() + 1.;
    if frames > MAX_FRAMES as f64 || frames * bones.len() as f64 > MAX_STANDS as f64 {
        return Err(large());
    }
    let frames = frames as usize;
    let rest = rest(&objects, &bones)?;
    // Parents first, as `models` counted them.
    let mut order: Vec<usize> = (0..objects.len()).filter(|&at| wanted[at]).collect();
    order.sort_by_key(|&at| objects[at].world.map_or(0, |(_, depth)| depth));
    let mut placed: Vec<(usize, Placed)> = order
        .into_iter()
        .map(|at| Ok((at, Placed::read(objects[at].node)?)))
        .collect::<Result<_, String>>()?;
    let mut now = vec![World::ROOT; objects.len()];
    let mut take = Take {
        time,
        bones: Vec::with_capacity(bones.len()),
        at: Vec::with_capacity(frames * bones.len()),
        turns: Vec::with_capacity(frames * bones.len()),
    };
    for (&(model, parent), rest) in bones.iter().zip(&rest) {
        take.bones.push((
            objects[model].node.label(),
            parent,
            axes.compose(*rest).origin()?,
        ));
    }
    for frame in 0..frames {
        let second = start + frame as f64 * time;
        for (at, placed) in &mut placed {
            if let Some(Moves(moves)) = moves.get(at) {
                for (to, curves) in placed.moving().into_iter().zip(moves) {
                    for (to, curve) in to.iter_mut().zip(curves) {
                        if let Some(curve) = curve {
                            *to = curve.at(second);
                        }
                    }
                }
            }
            let above = objects[*at]
                .source
                .map_or(World::ROOT, |parent| now[parent]);
            now[*at] = above.placed(placed)?;
        }
        for (&(model, _), rest) in bones.iter().zip(&rest) {
            take.at.push(axes.compose(now[model].pose).origin()?);
            take.turns.push(now[model].pose.turned_since(rest, &axes)?);
        }
    }
    Ok(take)
}
