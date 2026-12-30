//! Resolve connections by ID. Models define material order and placement;
//! several models can display the same geometry with different settings.

use std::collections::HashMap;

use super::glb::Writer;
use super::mesh::Mesh;
use super::read::{Node, Value};
use super::rig::{Rig, Shown};
use super::transform::{Affine, Frame, World, bad};
use super::{Gltf, MAX_DEPTH, MAX_FILE, charge, invalid, large};

const MAX_OBJECTS: usize = 40_000;

pub(super) struct Object<'a> {
    pub node: &'a Node<'a>,
    // Parent Model, Material's diffuse Texture, Texture's Video, or the
    // bone of a Cluster.
    pub source: Option<usize>,
    // Instances for a Geometry, material slots for a Model, the parts of
    // a Deformer.
    pub links: Vec<usize>,
    // The skins and blend shapes of a Geometry.
    pub deformers: Vec<usize>,
    // A Material whose picture's clear parts are holes.
    clear: bool,
    pub world: Option<(World, usize)>,
    pub geometric: Affine,
}

fn objects<'a>(tree: &'a Node<'a>) -> Result<Vec<Object<'a>>, String> {
    let nodes = &tree.child("Objects").ok_or_else(invalid)?.children;
    if nodes.len() > MAX_OBJECTS {
        return Err(large());
    }
    let mut objects = Vec::with_capacity(nodes.len());
    let mut ids = HashMap::with_capacity(nodes.len());
    for node in nodes {
        match (node.key, node.string(2)) {
            // A rig's handles are curves. Without a mesh beside them the
            // file has nothing to show, which the writer says.
            ("Geometry", Some("Mesh" | "Shape" | "NurbsCurve" | "Line")) => {}
            ("Geometry", _) => return Err(tr!("model-fbx-mesh")),
            _ => {}
        }
        let id = node.integer(0)?;
        if id == 0 || ids.insert(id, objects.len()).is_some() {
            return Err(invalid());
        }
        objects.push(Object {
            node,
            source: None,
            links: Vec::new(),
            deformers: Vec::new(),
            clear: false,
            world: None,
            geometric: Affine::IDENTITY,
        });
    }
    if let Some(connections) = tree.child("Connections") {
        for c in connections.children.iter().filter(|c| c.key == "C") {
            let kind = c.string(0).ok_or_else(invalid)?;
            let child = c.integer(1)?;
            let parent = c.integer(2)?;
            let Some(&from) = ids.get(&child) else {
                continue;
            };
            let key = objects[from].node.key;
            let Some(&to) = ids.get(&parent) else {
                if parent != 0 && kind == "OO" && matches!(key, "Model" | "Geometry") {
                    return Err(bad());
                }
                continue;
            };
            match (kind, key, objects[to].node.key) {
                ("OO", "Model", "Model") => {
                    if objects[from].source.replace(to).is_some() {
                        return Err(bad());
                    }
                }
                ("OO", "Geometry", "Model") => objects[from].links.push(to),
                ("OO", "Material", "Model") => objects[to].links.push(from),
                ("OO", "Deformer", "Geometry") => objects[to].deformers.push(from),
                ("OO", "Deformer" | "Geometry", "Deformer") => objects[to].links.push(from),
                ("OO", "Model", "Deformer") => objects[to].source = Some(from),
                ("OO", "Video", "Texture") => objects[to].source = Some(from),
                ("OP", "Texture", "Material")
                    if matches!(c.string(3), Some("DiffuseColor" | "Diffuse" | "BaseColor")) =>
                {
                    objects[to].source.get_or_insert(from);
                }
                ("OP", "Texture", "Material")
                    if matches!(c.string(3), Some("TransparentColor" | "TransparencyFactor")) =>
                {
                    objects[to].clear = true;
                }
                ("OO", "Texture", "Material") => {
                    objects[to].source.get_or_insert(from);
                }
                _ => {}
            }
        }
    }
    Ok(objects)
}

fn resolve(objects: &mut [Object<'_>], index: usize) -> Result<(), String> {
    let mut path = Vec::new();
    let mut next = Some(index);
    let mut parent = World::ROOT;
    let mut depth = 0;
    while let Some(i) = next {
        if let Some((found, above)) = objects[i].world {
            parent = found;
            depth = above;
            break;
        }
        if path.len() >= MAX_DEPTH {
            return Err(large());
        }
        if path.contains(&i) {
            return Err(bad());
        }
        path.push(i);
        next = objects[i].source;
    }
    for i in path.into_iter().rev() {
        depth += 1;
        if depth > MAX_DEPTH {
            return Err(large());
        }
        let model = &mut objects[i];
        parent = parent.child(model.node)?;
        model.world = Some((parent, depth));
        model.geometric = Affine::geometric(model.node)?;
    }
    Ok(())
}

fn texture_error() -> String {
    tr!("model-fbx-texture")
}

struct Images {
    bytes_left: usize,
    pixels_left: usize,
    by_video: HashMap<usize, Option<usize>>,
}

impl Images {
    fn image(
        &mut self,
        objects: &[Object<'_>],
        texture: usize,
        out: &mut Writer,
    ) -> Result<Option<usize>, String> {
        let video = objects[texture].source.unwrap_or(texture);
        if let Some(&slot) = self.by_video.get(&video) {
            return Ok(slot);
        }
        // A FileName, RelativeFilename or URI is never an image source.
        let image = match objects[video].node.child("Content") {
            Some(data) if !data.values.is_empty() => self.embedded(data, out)?,
            _ => None,
        };
        self.by_video.insert(video, image);
        Ok(image)
    }

    fn embedded(&mut self, content: &Node<'_>, out: &mut Writer) -> Result<Option<usize>, String> {
        let bytes = match content.values.as_slice() {
            [Value::Blob(bytes)] => {
                charge(&mut self.bytes_left, bytes.len())?;
                bytes.to_vec()
            }
            parts => {
                let mut text = String::new();
                for part in parts {
                    let Value::Text(part) = part else {
                        return Err(texture_error());
                    };
                    if text.len() + part.len() > self.bytes_left * 2 + 8 {
                        return Err(large());
                    }
                    text.push_str(std::str::from_utf8(part).map_err(|_| texture_error())?);
                }
                let bytes = super::super::base64(&text);
                charge(&mut self.bytes_left, bytes.len())?;
                bytes
            }
        };
        if bytes.is_empty() {
            return Ok(None);
        }
        if out.images.len() >= 64 {
            return Err(large());
        }
        let [w, h] = super::super::vrm::dimensions(&bytes).ok_or_else(texture_error)?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(texture_error());
        }
        charge(&mut self.pixels_left, (w * h) as usize)?;
        let image = out.images.len();
        out.images.push(Some(bytes));
        Ok(Some(image))
    }
}

fn materials(objects: &mut [Object<'_>], out: &mut Writer) -> Result<(), String> {
    let mut images = Images {
        bytes_left: MAX_FILE,
        pixels_left: MAX_FILE,
        by_video: HashMap::new(),
    };
    let mut slots = vec![None; objects.len()];
    for (at, object) in objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.node.key == "Material")
    {
        let node = object.node;
        let diffuse = node.vector("DiffuseColor", node.vector("Diffuse", [0.8; 3])?)?;
        let factor = node.scalar("DiffuseFactor", 1.)?;
        let tint = diffuse.map(|n| (n * factor).clamp(0., 1.));
        let image = object
            .source
            .map(|tex| images.image(objects, tex, out))
            .transpose()?
            .flatten();
        // No one ships a material nobody can see: zero is a leftover.
        let opacity = node.scalar("Opacity", 1.)?;
        let opacity = if opacity > 0. { opacity.min(1.) } else { 1. };
        slots[at] = Some(out.material(node.label(), tint, image, (object.clear, opacity))?);
    }
    for model in objects.iter_mut().filter(|o| o.node.key == "Model") {
        for slot in &mut model.links {
            *slot = slots[*slot].ok_or_else(invalid)?;
        }
    }
    Ok(())
}

/// The file's objects, each Model where it stands.
pub(super) fn models<'a>(tree: &'a Node<'a>) -> Result<Vec<Object<'a>>, String> {
    let mut objects = objects(tree)?;
    for i in 0..objects.len() {
        if objects[i].node.key == "Model" {
            resolve(&mut objects, i)?;
        }
    }
    Ok(objects)
}

pub(super) fn convert(tree: &Node<'_>) -> Result<Gltf, String> {
    let axes = Affine::axes(tree)?;
    let mut objects = models(tree)?;
    let mut out = Writer::new();
    materials(&mut objects, &mut out)?;
    let rig = Rig::read(&objects, axes)?;
    let mut instances = 1024;
    for geometry in objects
        .iter()
        .filter(|o| o.node.key == "Geometry" && o.node.string(2) == Some("Mesh"))
    {
        charge(&mut instances, geometry.links.len().max(1))?;
        let mesh = Mesh::read(geometry.node)?;
        let shown = Shown {
            objects: &objects,
            rig: &rig,
            axes,
            geometry,
            count: mesh.count(),
        };
        if geometry.links.is_empty() {
            let body = shown.body(None, axes, &mut out.work_left)?;
            let name = geometry.node.label();
            mesh.write(&mut out, &name, Frame::new(axes)?, &body, &[])?;
        }
        for &index in &geometry.links {
            let model = &objects[index];
            let (world, _) = model.world.ok_or_else(bad)?;
            let pose = axes.compose(world.pose).compose(model.geometric);
            let body = shown.body(Some(index), pose, &mut out.work_left)?;
            let name = model.node.label();
            mesh.write(&mut out, &name, Frame::new(pose)?, &body, &model.links)?;
            // Bones place it, wherever it is shown.
            if !body.frames.is_empty() {
                break;
            }
        }
    }
    out.finish(&rig)
}
