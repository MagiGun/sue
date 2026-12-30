//! Bones, skin clusters and blend shapes. A cluster's matrix carries a
//! point from the mesh into one bone. The bones stand as the file has
//! them now, so what is written is the model in its own rest pose, each
//! bone a place without a turn: Sue poses from there.

use std::collections::HashMap;

use super::read::Node;
use super::scene::Object;
use super::transform::{Affine, Frame, bad};
use super::{charge, invalid, large};

/// The most bones one point follows, as in glTF's two sets of four.
pub(super) const MOST: usize = 8;
pub(super) type Weights = [(u16, f32); MOST];

pub(super) struct Bone {
    /// Which object of the file it is.
    pub model: usize,
    pub name: String,
    pub parent: Option<usize>,
    /// Where it is in the finished model.
    pub at: [f32; 3],
}

/// The skeleton of a file, parents before children.
#[derive(Default)]
pub(super) struct Rig {
    pub bones: Vec<Bone>,
    of: HashMap<usize, u16>,
}

fn is_limb(node: &Node<'_>) -> bool {
    node.key == "Model" && matches!(node.string(2), Some("LimbNode" | "Limb" | "Root"))
}

/// The deformers of `kind` that act on `geometry`.
fn deformers<'a, 'b>(
    objects: &'a [Object<'b>],
    geometry: &'a Object<'b>,
    kind: &'static str,
) -> impl Iterator<Item = &'a Object<'b>> {
    geometry
        .deformers
        .iter()
        .map(|&i| &objects[i])
        .filter(move |o| o.node.string(2) == Some(kind))
}

impl Rig {
    pub fn read(objects: &[Object<'_>], axes: Affine) -> Result<Self, String> {
        let mut bone = vec![false; objects.len()];
        for (at, object) in objects.iter().enumerate() {
            bone[at] |= is_limb(object.node);
            if object.node.string(2) == Some("Cluster")
                && let Some(model) = object.source
            {
                bone[model] = true;
            }
        }
        let mut rig = Self::default();
        let mut waiting: Vec<(usize, usize)> = (0..objects.len())
            .filter(|&i| bone[i])
            .map(|i| Ok((objects[i].world.ok_or_else(bad)?.1, i)))
            .collect::<Result<_, String>>()?;
        // Nearer the root first, then as they stand in the file.
        waiting.sort_unstable();
        for (_, index) in waiting {
            let (world, _) = objects[index].world.ok_or_else(bad)?;
            let parent = rig.nearest(objects, objects[index].source);
            let next = u16::try_from(rig.bones.len()).map_err(|_| large())?;
            rig.of.insert(index, next);
            rig.bones.push(Bone {
                model: index,
                name: objects[index].node.label(),
                parent: parent.map(usize::from),
                at: axes.compose(world.pose).origin()?,
            });
        }
        Ok(rig)
    }

    /// The bone model `from` is, or the nearest one it hangs from.
    pub fn nearest(&self, objects: &[Object<'_>], mut from: Option<usize>) -> Option<u16> {
        // `resolve` has already refused a ring of parents.
        while let Some(at) = from {
            if let Some(&bone) = self.of.get(&at) {
                return Some(bone);
            }
            from = objects[at].source;
        }
        None
    }
}

/// What moves a mesh point by point.
#[derive(Default)]
pub(super) struct Body {
    /// Where each point goes; empty for a mesh that is placed whole.
    pub frames: Vec<Frame>,
    /// The bones of each point; empty when none moves the mesh.
    pub weights: Vec<Weights>,
    pub shapes: Vec<Shape>,
}

/// A blend shape: how far it carries some of the points.
pub(super) struct Shape {
    pub name: String,
    pub rest: f32,
    pub moves: HashMap<u32, [f64; 3]>,
}

/// A mesh of `count` points among the file's other objects.
pub(super) struct Shown<'a, 'b> {
    pub objects: &'a [Object<'b>],
    pub rig: &'a Rig,
    pub axes: Affine,
    pub geometry: &'a Object<'b>,
    pub count: usize,
}

impl Shown<'_, '_> {
    /// What moves the mesh where `model` shows it, whose own place is
    /// `whole`.
    pub fn body(
        &self,
        model: Option<usize>,
        whole: Affine,
        work: &mut usize,
    ) -> Result<Body, String> {
        let Self {
            objects,
            rig,
            axes,
            geometry,
            count,
        } = *self;
        let mut body = Body {
            shapes: shapes(objects, geometry, count, work)?,
            ..Body::default()
        };
        let mut pulls: Vec<Vec<(u16, f32, Affine)>> = Vec::new();
        let geometric = model.map_or(Affine::IDENTITY, |at| objects[at].geometric);
        for skin in deformers(objects, geometry, "Skin") {
            for cluster in skin.links.iter().map(|&i| &objects[i]) {
                let (Some(bone), Some(points)) = (cluster.source, cluster.node.child("Indexes"))
                else {
                    continue;
                };
                let (points, weights) = (
                    points.array()?,
                    cluster.node.child("Weights").ok_or_else(invalid)?.array()?,
                );
                if points.len() != weights.len() {
                    return Err(invalid());
                }
                charge(work, points.len())?;
                let bind = cluster.node.child("Transform").ok_or_else(bad)?;
                let bind = Affine::matrix(&bind.array()?.vector::<16>(0)?);
                let (world, _) = objects[bone].world.ok_or_else(bad)?;
                let carry = axes.compose(world.pose).compose(bind).compose(geometric);
                let bone = *rig.of.get(&bone).ok_or_else(bad)?;
                pulls.resize(count, Vec::new());
                for i in 0..points.len() {
                    let at = usize::try_from(points.index(i)?).map_err(|_| invalid())?;
                    let [weight] = weights.vector::<1>(i)?;
                    // Some programs leave points the mesh no longer has.
                    if weight > 0.
                        && let Some(pull) = pulls.get_mut(at)
                    {
                        pull.push((bone, weight as f32, carry));
                    }
                }
            }
        }
        if pulls.is_empty() {
            // A rigid piece turns with the bone it hangs from.
            if let Some(bone) = rig.nearest(objects, model) {
                let mut only = [(0, 0.); MOST];
                only[0] = (bone, 1.);
                body.weights = vec![only; count];
            }
            return Ok(body);
        }
        // A point no bone holds stays with the skeleton's root.
        let mut root = pulls
            .iter()
            .flatten()
            .next()
            .map_or(0, |pull| usize::from(pull.0));
        while let Some(above) = rig.bones[root].parent {
            root = above;
        }
        for mut pull in pulls {
            pull.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            pull.truncate(MOST);
            let total: f32 = pull.iter().map(|pull| pull.1).sum();
            let mut mine = [(0, 0.); MOST];
            if total <= 0. {
                mine[0] = (root as u16, 1.);
                body.frames.push(Frame::new(whole)?);
            } else {
                for (slot, (bone, weight, _)) in mine.iter_mut().zip(&pull) {
                    *slot = (*bone, weight / total);
                }
                let mixed = Affine::mixed(
                    pull.iter()
                        .map(|(_, weight, carry)| (f64::from(weight / total), *carry)),
                );
                // Bones that turn a point inside out leave it flat.
                body.frames
                    .push(Frame::new(mixed).or_else(|_| Frame::new(whole))?);
            }
            body.weights.push(mine);
        }
        Ok(body)
    }
}

fn shapes(
    objects: &[Object<'_>],
    geometry: &Object<'_>,
    count: usize,
    work: &mut usize,
) -> Result<Vec<Shape>, String> {
    let mut out = Vec::new();
    for channel in deformers(objects, geometry, "BlendShape")
        .flat_map(|blend| &blend.links)
        .map(|&i| &objects[i])
    {
        // Steps on the way come before the whole shape.
        let Some(shape) = channel.links.last().map(|&i| objects[i].node) else {
            continue;
        };
        let (Some(points), Some(moves)) = (shape.child("Indexes"), shape.child("Vertices")) else {
            continue;
        };
        let (points, moves) = (points.array()?, moves.array()?);
        if moves.len() != points.len() * 3 {
            return Err(invalid());
        }
        charge(work, points.len())?;
        let mut by_point = HashMap::with_capacity(points.len());
        for i in 0..points.len() {
            let at = usize::try_from(points.index(i)?).map_err(|_| invalid())?;
            let by = moves.vector::<3>(i)?;
            if at < count && by != [0.; 3] {
                by_point.insert(at as u32, by);
            }
        }
        // Maya writes the shape's node before its name.
        let name = channel.node.label();
        let name = name.rsplit('.').next().unwrap_or_default().trim();
        out.push(Shape {
            name: if name.is_empty() {
                format!("Shape {}", out.len() + 1)
            } else {
                name.to_owned()
            },
            rest: (channel.node.scalar("DeformPercent", 0.)? / 100.).clamp(0., 1.) as f32,
            moves: by_point,
        });
    }
    Ok(out)
}
