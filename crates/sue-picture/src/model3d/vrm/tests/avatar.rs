//! A tiny robot with no external assets. Joint names deliberately have
//! no anatomical meaning. The chest control has no direct skin weight.

use serde_json::json;

use super::{Gltf, NAMES};

// The first bone is the left forearm, not the root. Chest (3) is absent.
const SKIN: [usize; 17] = [7, 14, 1, 2, 4, 5, 6, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18];

pub(super) fn scene(old: bool) -> Gltf {
    let mut nodes = vec![json!({"mesh": 0, "skin": 0})];
    let mut node = |offset: [f32; 3], children: &[usize]| {
        let n = nodes.len();
        nodes.push(
            json!({"name": format!("Control {n}"), "translation": offset, "children": children}),
        );
    };
    node([0.16, 1.12, -0.3], &[2, 12, 15]);
    node([0., 0.12, 0.], &[3]);
    node([0., 0.22, 0.], &[4, 6, 9]);
    node([0., 0.21, 0.], &[5]);
    node([0., 0.10, 0.], &[18]);
    for (side, elbow, wrist, length) in [(1., 7, 8, 0.37), (-1., 10, 11, 0.33)] {
        node([side * 0.24, 0.13, 0.], &[elbow]);
        node([side * length, 0., 0.], &[wrist]);
        node([side * 0.29, 0., 0.], &[]);
    }
    for (side, knee, ankle) in [(1., 13, 14), (-1., 16, 17)] {
        node([side * 0.11, -0.07, 0.], &[knee]);
        node([0., -0.49, 0.], &[ankle]);
        node([0., -0.45, 0.], &[]);
    }
    node([0., -0.018, 0.15], &[]);
    node([0.; 3], &[1]);
    if old {
        nodes[19]["rotation"] = json!([0, 1, 0, 0]);
    }
    let roles = NAMES[..17].iter().copied().chain(["jaw"]).enumerate();
    let extensions = if old {
        let bones: Vec<_> = roles
            .map(|(i, bone)| json!({"bone": bone, "node": i+1}))
            .collect();
        json!({"VRM": {"specVersion": "0.0", "meta": {"title": "Probe", "author": "Sue"},
            "humanoid": {"humanBones": bones}}})
    } else {
        let mut bones = json!({});
        for (i, role) in roles {
            bones[role] = json!({"node": i+1});
        }
        json!({"VRMC_vrm": {"specVersion": "1.0", "meta": {"name": "Probe", "authors": ["Sue"]},
            "humanoid": {"humanBones": bones}}})
    };
    let mut mesh = Mesh::default();
    let ink = [0.018, 0.046, 0.084];
    let teal = [0.04, 0.43, 0.53];
    let amber = [1., 0.48, 0.055];
    let white = [0.88, 0.93, 0.96];
    mesh.ball(1, [0.; 3], [0.19, 0.12, 0.13], ink);
    mesh.ball(2, [0., 0.16, 0.], [0.209, 0.26, 0.145], teal);
    mesh.ball(2, [0., 0.22, 0.124], [0.061, 0.061, 0.038], amber);
    mesh.ball(4, [0.; 3], [0.08, 0.13, 0.08], ink);
    mesh.ball(5, [0., 0.08, 0.], [0.196, 0.17, 0.18], white);
    mesh.ball(5, [0., 0.084, 0.132], [0.155, 0.098, 0.072], ink);
    mesh.ball(18, [0., 0., 0.01], [0.047, 0.012, 0.015], amber);
    for (side, arm, leg, length) in [(1., 6, 12, 0.37), (-1., 9, 15, 0.33)] {
        mesh.ball(5, [side * 0.06, 0.09, 0.2], [0.022, 0.037, 0.014], amber);
        mesh.ball(arm, [0.; 3], [0.093; 3], amber);
        mesh.ball(
            arm,
            [side * length * 0.5, 0., 0.],
            [length * 0.52, 0.072, 0.072],
            white,
        );
        mesh.ball(arm + 1, [0.; 3], [0.067; 3], ink);
        mesh.ball(arm + 1, [side * 0.15, 0., 0.], [0.15, 0.074, 0.074], teal);
        mesh.ball(arm + 2, [side * 0.04, 0., 0.], [0.094, 0.081, 0.069], amber);
        mesh.ball(leg, [0., -0.23, 0.], [0.102, 0.27, 0.10], white);
        mesh.ball(leg + 1, [0.; 3], [0.091; 3], ink);
        mesh.ball(leg + 1, [0., -0.23, 0.], [0.095, 0.234, 0.10], teal);
        mesh.ball(leg + 2, [0., -0.035, 0.06], [0.105, 0.077, 0.168], ink);
    }
    let mut views = Vec::new();
    let mut data = Vec::new();
    let mut store = |bytes: Vec<u8>| {
        views.push(json!({"buffer": 0, "byteOffset": data.len(), "byteLength": bytes.len()}));
        data.extend_from_slice(&bytes);
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
    };
    let floats = |rows: &[[f32; 3]]| {
        rows.iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    };
    let n = mesh.points.len();
    store(floats(&mesh.points));
    store(floats(&mesh.colors));
    store(floats(&mesh.delta));
    store(mesh.joints.iter().flat_map(|&i| [i, 0, 0, 0]).collect());
    store([255, 0, 0, 0].repeat(n));
    store(mesh.indices.iter().flat_map(|v| v.to_le_bytes()).collect());
    store(vec![0; n * 8]);
    let tile =
        sue_core::RasterTile2D::from_bytes(2, 2, sue_core::PixelFormat::Rgba8, vec![255; 16])
            .unwrap();
    store(sue_io::encode_png(&tile).unwrap());
    let json = json!({
        "asset": {"version":"2.0"}, "extensions": extensions,
        "extensionsUsed": [if old {"VRM"} else {"VRMC_vrm"}],
        "scene": 0, "scenes": [{"nodes":[0, 19]}], "nodes": nodes,
        "skins": [{"joints":SKIN}], "bufferViews":views,
        "buffers": [{"byteLength":data.len()}],
        "accessors":[
            {"bufferView":0, "componentType":5126, "count":n, "type":"VEC3"},
            {"bufferView":1, "componentType":5126, "count":n, "type":"VEC3"},
            {"bufferView":2, "componentType":5126, "count":n, "type":"VEC3"},
            {"bufferView":3, "componentType":5121, "count":n, "type":"VEC4"},
            {"bufferView":4, "componentType":5121, "count":n, "type":"VEC4", "normalized":true},
            {"bufferView":5, "componentType":5123, "count":mesh.indices.len(), "type":"SCALAR"},
            {"bufferView":6, "componentType":5126, "count":n, "type":"VEC2"}
        ],
        "images":[{"bufferView":7,"mimeType":"image/png"}], "textures":[{"source":0}],
        "materials":[{"name":"Enamel","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0, "COLOR_0":1,
            "JOINTS_0":3, "WEIGHTS_0":4, "TEXCOORD_0":6}, "indices":5, "material":0,
            "targets":[{"POSITION":2}]}], "extras":{"targetNames":["Wide helmet"]}}]
    });
    Gltf {
        json,
        buffers: vec![data],
        beside: Vec::new(),
    }
}

#[derive(Default)]
struct Mesh {
    points: Vec<[f32; 3]>,
    colors: Vec<[f32; 3]>,
    delta: Vec<[f32; 3]>,
    joints: Vec<u8>,
    indices: Vec<u16>,
}

impl Mesh {
    fn ball(&mut self, bone: usize, center: [f32; 3], radius: [f32; 3], color: [f32; 3]) {
        let first = self.points.len() as u16;
        let joint = SKIN.iter().position(|&i| i == bone).unwrap() as u8;
        for row in 0..=8_u16 {
            let (s, y) = (std::f32::consts::PI * f32::from(row) / 8.).sin_cos();
            for col in 0..16_u16 {
                let (z, x) = (std::f32::consts::TAU * f32::from(col) / 16.).sin_cos();
                let v = [x * s, y, z * s];
                let p = [0, 1, 2].map(|i| center[i] + radius[i] * v[i]);
                self.points.push(p);
                self.joints.push(joint);
                self.colors.push(color);
                self.delta.push(if bone == 5 {
                    [p[0] * 0.6, 0., 0.]
                } else {
                    [0.; 3]
                });
                let a = first + row * 16 + col;
                let b = first + row * 16 + (col + 1) % 16;
                if (1..=7).contains(&row) {
                    self.indices.extend([a, b, a + 16]);
                }
                if row < 7 {
                    self.indices.extend([b, b + 16, a + 16]);
                }
            }
        }
    }
}
