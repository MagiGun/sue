//! Feed Sue's normal GLB reader. Index the complete corner (position,
//! transformed normal, UV), not just its control point, to retain seams.
//! Budgets belong to the whole import, including every instance.

use std::collections::{BTreeMap, HashMap, hash_map::Entry};

use serde_json::{Value, json};

use super::{GENERATOR, Gltf, MAX_CORNERS, MAX_POINTS, charge, large};

pub(super) struct Vertex {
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
}

#[derive(Default)]
pub(super) struct Batch {
    by_corner: HashMap<[u32; 8], u32>,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

pub(super) type Batches = BTreeMap<Option<usize>, Batch>;

pub(super) struct Writer {
    pub work_left: usize,
    pub images: Vec<Option<Vec<u8>>>,
    points_left: usize,
    corners_left: usize,
    primitives_left: usize,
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
    ) -> Result<usize, String> {
        if self.materials.len() >= 1024 {
            return Err(large());
        }
        let mut pbr = json!({ "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0 });
        if let Some(index) = image {
            pbr["baseColorTexture"] = json!({ "index": index });
        }
        let slot = self.materials.len();
        self.materials
            .push(json!({ "name": name, "pbrMetallicRoughness": pbr }));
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
        let key = vertex.data().map(f32::to_bits);
        let index = match batch.by_corner.entry(key) {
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

    pub fn mesh(&mut self, name: &str, batches: Batches, mapped: bool) -> Result<(), String> {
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
            for vertex in vertices {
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
            primitives.push(primitive);
        }
        if !primitives.is_empty() {
            self.nodes
                .push(json!({ "mesh": self.meshes.len(), "name": name }));
            self.meshes
                .push(json!({ "primitives": primitives, "name": name }));
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Gltf, String> {
        if self.meshes.is_empty() {
            return Err(tr!("model-fbx-mesh"));
        }
        let roots: Vec<usize> = (0..self.nodes.len()).collect();
        let mut json = json!({
            "asset": { "version": "2.0", "generator": GENERATOR },
            "buffers": [{ "byteLength": self.bin.len() }],
            "scene": 0, "scenes": [{ "nodes": roots }]
        });
        json["nodes"] = Value::Array(self.nodes);
        json["meshes"] = Value::Array(self.meshes);
        json["accessors"] = Value::Array(self.accessors);
        json["bufferViews"] = Value::Array(self.views);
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
