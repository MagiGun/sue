//! Feed Sue's normal GLB reader. Index the complete corner (position,
//! transformed normal, UV), not just its control point, to retain seams.
//! Budgets belong to the whole import, including every instance.

use std::collections::{BTreeMap, HashMap, hash_map::Entry};

use serde_json::{Value, json};

use super::rig::{Body, Rig};
use super::transform::Frame;
use super::{GENERATOR, Gltf, MAX_CORNERS, MAX_POINTS, MAX_SHAPED, charge, large};

pub(super) struct Vertex {
    /// The mesh's own number for the point, when something moves it.
    pub from: u32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

impl Vertex {
    fn data(&self) -> [f32; 8] {
        let [x, y, z] = self.point;
        let [a, b, c] = self.normal;
        [x, y, z, a, b, c, self.uv[0], self.uv[1]]
    }

    fn key(&self) -> [u32; 9] {
        let [a, b, c, d, e, f, g, h] = self.data().map(f32::to_bits);
        [self.from, a, b, c, d, e, f, g, h]
    }
}

#[derive(Default)]
pub(super) struct Batch {
    by_corner: HashMap<[u32; 9], u32>,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

const RIGGED: &str = "Sue rigged FBX 1";

pub(super) type Batches = BTreeMap<Option<usize>, Batch>;

pub(super) struct Writer {
    pub work_left: usize,
    pub images: Vec<Option<Vec<u8>>>,
    points_left: usize,
    corners_left: usize,
    primitives_left: usize,
    shaped_left: usize,
    /// A mesh follows the bones.
    rigged: bool,
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    plain: HashMap<usize, usize>,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            work_left: 32_000_000,
            points_left: MAX_POINTS,
            corners_left: MAX_CORNERS,
            primitives_left: 2048,
            shaped_left: MAX_SHAPED,
            rigged: false,
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
            nodes: Vec::new(),
            meshes: Vec::new(),
            materials: Vec::new(),
            images: Vec::new(),
            plain: HashMap::new(),
        }
    }

    pub fn material(
        &mut self,
        name: String,
        [r, g, b]: [f64; 3],
        image: Option<usize>,
        (clear, opacity): (bool, f64),
    ) -> Result<usize, String> {
        if self.materials.len() >= 1024 {
            return Err(large());
        }
        let mut pbr = json!({ "baseColorFactor": [r, g, b, opacity], "metallicFactor": 0.0 });
        if let Some(index) = image {
            pbr["baseColorTexture"] = json!({ "index": index });
        }
        let slot = self.materials.len();
        let mut material = json!({ "name": name, "pbrMetallicRoughness": pbr });
        if clear || opacity < 1. {
            material["alphaMode"] = json!("BLEND");
        }
        self.materials.push(material);
        Ok(slot)
    }

    // A primitive without UVs can share the paint color of a textured
    // material, but must not be required to supply TEXCOORD_0.
    fn slot(&mut self, slot: usize, mapped: bool) -> usize {
        if mapped || self.materials[slot]["pbrMetallicRoughness"]["baseColorTexture"].is_null() {
            return slot;
        }
        *self.plain.entry(slot).or_insert_with(|| {
            let mut plain = self.materials[slot].clone();
            if let Some(pbr) = plain["pbrMetallicRoughness"].as_object_mut() {
                pbr.remove("baseColorTexture");
            }
            let index = self.materials.len();
            self.materials.push(plain);
            index
        })
    }

    pub fn reserve_face(&mut self, n: usize) -> Result<(), String> {
        charge(&mut self.corners_left, n.saturating_sub(2) * 3)
    }

    pub fn push(&mut self, batch: &mut Batch, vertex: Vertex) -> Result<(), String> {
        if batch.indices.is_empty() {
            charge(&mut self.primitives_left, 1)?;
        }
        let index = match batch.by_corner.entry(vertex.key()) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                charge(&mut self.points_left, 1)?;
                let next = batch.vertices.len() as u32;
                batch.vertices.push(vertex);
                *e.insert(next)
            }
        };
        batch.indices.push(index);
        Ok(())
    }

    /// A view of packed `values`, `parts` of them for each of `count`
    /// points, and its accessor.
    fn numbers(&mut self, bytes: &[u8], kind: u32, count: usize, shape: &str) -> usize {
        self.accessors.push(json!({
            "bufferView": self.views.len(), "componentType": kind, "count": count, "type": shape
        }));
        self.views.push(json!({
            "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()
        }));
        self.bin.extend_from_slice(bytes);
        self.accessors.len() - 1
    }

    /// The bones and shapes of the points `from` in one primitive.
    fn body(
        &mut self,
        primitive: &mut Value,
        from: &[u32],
        whole: &Frame,
        body: &Body,
    ) -> Result<(), String> {
        if !body.weights.is_empty() {
            self.rigged = true;
            let mine: Vec<_> = from.iter().map(|&at| body.weights[at as usize]).collect();
            for set in 0..2 {
                let of = |k: usize| set * 4 + k;
                if set == 1 && mine.iter().all(|w| w[4].1 <= 0.) {
                    break;
                }
                let joints: Vec<u8> = mine
                    .iter()
                    .flat_map(|w| [0, 1, 2, 3].map(|k| w[of(k)].0.to_le_bytes()))
                    .flatten()
                    .collect();
                let weights: Vec<u8> = mine
                    .iter()
                    .flat_map(|w| [0, 1, 2, 3].map(|k| w[of(k)].1.to_le_bytes()))
                    .flatten()
                    .collect();
                let attributes = &mut primitive["attributes"];
                attributes[format!("JOINTS_{set}")] =
                    json!(self.numbers(&joints, 5123, from.len(), "VEC4"));
                attributes[format!("WEIGHTS_{set}")] =
                    json!(self.numbers(&weights, 5126, from.len(), "VEC4"));
            }
        }
        let mut targets = Vec::with_capacity(body.shapes.len());
        for shape in &body.shapes {
            charge(&mut self.shaped_left, from.len())?;
            let mut moves = Vec::with_capacity(from.len() * 12);
            for at in from {
                let by = match shape.moves.get(at) {
                    Some(&by) => body.frames.get(*at as usize).unwrap_or(whole).along(by)?,
                    None => [0.; 3],
                };
                moves.extend(by.into_iter().flat_map(f32::to_le_bytes));
            }
            targets.push(json!({ "POSITION": self.numbers(&moves, 5126, from.len(), "VEC3") }));
        }
        if !targets.is_empty() {
            primitive["targets"] = Value::Array(targets);
        }
        Ok(())
    }

    pub fn mesh(
        &mut self,
        name: &str,
        batches: Batches,
        mapped: bool,
        whole: &Frame,
        body: &Body,
    ) -> Result<(), String> {
        if self.meshes.len() >= 1024 {
            return Err(large());
        }
        let mut primitives = Vec::with_capacity(batches.len());
        for (slot, batch) in batches {
            let Batch {
                by_corner,
                vertices,
                indices,
            } = batch;
            drop(by_corner);
            let stride = if mapped { 32 } else { 24 };
            let count = vertices.len();
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            let view = self.views.len();
            self.views.push(json!({
                "buffer": 0, "byteOffset": self.bin.len(), "byteLength": count * stride,
                "byteStride": stride, "target": 34962
            }));
            for vertex in &vertices {
                for i in 0..3 {
                    min[i] = min[i].min(vertex.point[i]);
                    max[i] = max[i].max(vertex.point[i]);
                }
                for n in &vertex.data()[..stride / 4] {
                    self.bin.extend_from_slice(&n.to_le_bytes());
                }
            }
            let position = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": view, "componentType": 5126, "count": count, "type": "VEC3",
                "min": min, "max": max
            }));
            self.accessors.push(json!({
                "bufferView": view, "byteOffset": 12, "componentType": 5126, "count": count, "type": "VEC3"
            }));
            let mut attributes = json!({ "POSITION": position, "NORMAL": position + 1 });
            if mapped {
                attributes["TEXCOORD_0"] = json!(self.accessors.len());
                self.accessors.push(json!({
                    "bufferView": view, "byteOffset": 24, "componentType": 5126, "count": count, "type": "VEC2"
                }));
            }
            let index = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": self.views.len(), "componentType": 5125, "count": indices.len(), "type": "SCALAR"
            }));
            self.views.push(json!({
                "buffer": 0, "byteOffset": self.bin.len(), "byteLength": indices.len() * 4, "target": 34963
            }));
            for i in indices {
                self.bin.extend_from_slice(&i.to_le_bytes());
            }
            let mut primitive = json!({ "attributes": attributes, "indices": index });
            if let Some(slot) = slot {
                primitive["material"] = json!(self.slot(slot, mapped));
            }
            let from: Vec<u32> = vertices.iter().map(|vertex| vertex.from).collect();
            self.body(&mut primitive, &from, whole, body)?;
            primitives.push(primitive);
        }
        if !primitives.is_empty() {
            let mut node = json!({ "mesh": self.meshes.len(), "name": name });
            if !body.weights.is_empty() {
                node["skin"] = json!(0);
            }
            self.nodes.push(node);
            let mut mesh = json!({ "primitives": primitives, "name": name });
            if !body.shapes.is_empty() {
                let names: Vec<_> = body.shapes.iter().map(|shape| &shape.name).collect();
                mesh["extras"] = json!({ "targetNames": names });
                mesh["weights"] = body.shapes.iter().map(|shape| shape.rest).collect();
            }
            self.meshes.push(mesh);
        }
        Ok(())
    }

    /// The bones as nodes that only stand somewhere. Each carries a
    /// point from where it is written, so its bind is its place undone.
    fn bones(&mut self, rig: &Rig, roots: &mut Vec<usize>) -> Value {
        let first = self.nodes.len();
        let mut binds = Vec::with_capacity(rig.bones.len() * 64);
        for (index, bone) in rig.bones.iter().enumerate() {
            let above = match bone.parent {
                Some(above) => {
                    let children = &mut self.nodes[first + above]["children"];
                    match children.as_array_mut() {
                        Some(list) => list.push(json!(first + index)),
                        None => *children = json!([first + index]),
                    }
                    rig.bones[above].at
                }
                None => {
                    roots.push(first + index);
                    [0.; 3]
                }
            };
            let by = [0, 1, 2].map(|i| bone.at[i] - above[i]);
            self.nodes
                .push(json!({ "name": bone.name, "translation": by }));
            for column in 0..4 {
                for row in 0..4 {
                    let value = if column == 3 && row < 3 {
                        -bone.at[row]
                    } else if column == row {
                        1.
                    } else {
                        0.
                    };
                    binds.extend(value.to_le_bytes());
                }
            }
        }
        let binds = self.numbers(&binds, 5126, rig.bones.len(), "MAT4");
        let joints: Vec<usize> = (first..self.nodes.len()).collect();
        json!([{ "joints": joints, "inverseBindMatrices": binds }])
    }

    pub fn finish(mut self, rig: &Rig) -> Result<Gltf, String> {
        if self.meshes.is_empty() {
            return Err(tr!("model-fbx-mesh"));
        }
        let mut roots: Vec<usize> = (0..self.nodes.len()).collect();
        let skins = self.rigged.then(|| self.bones(rig, &mut roots));
        // A figure's normals come from its pose, not from the file.
        let generator = if self.rigged { RIGGED } else { GENERATOR };
        let mut json = json!({
            "asset": { "version": "2.0", "generator": generator },
            "buffers": [{ "byteLength": self.bin.len() }],
            "scene": 0, "scenes": [{ "nodes": roots }]
        });
        json["nodes"] = Value::Array(self.nodes);
        json["meshes"] = Value::Array(self.meshes);
        json["accessors"] = Value::Array(self.accessors);
        json["bufferViews"] = Value::Array(self.views);
        if let Some(skins) = skins {
            json["skins"] = skins;
        }
        if !self.materials.is_empty() {
            json["materials"] = Value::Array(self.materials);
        }
        if !self.images.is_empty() {
            json["images"] = Value::Array(vec![json!({}); self.images.len()]);
            json["textures"] = Value::Array(
                (0..self.images.len())
                    .map(|i| json!({ "source": i }))
                    .collect(),
            );
        }
        Ok(Gltf {
            json,
            buffers: vec![self.bin],
            beside: self.images,
        })
    }
}
