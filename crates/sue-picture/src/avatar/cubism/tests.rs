//! Read the actual PSD bytes back through the Photoshop importer. Tests
//! inspect both independent layer records and the compatibility image.

use super::super::model::{Binding, Form, Parameter, Part, Puppet};
use super::encode;
use sue_io::psd::{self, Psd, PsdKind};

fn part(name: &str, [x, y]: [i32; 2], width: u32, colors: &[[u8; 4]]) -> Part {
    let height = colors.len() as u32 / width;
    let (x, y) = (x as f32, y as f32);
    let right = x + width as f32;
    let bottom = y + height as f32;
    Part {
        name: name.to_owned(),
        clip_to: None,
        opacity: 1.0,
        png: sue_io::encode_png_rgba(width, height, colors.as_flattened()).unwrap(),
        // Deliberately start away from the origin.
        vertices: vec![[right, bottom], [x, y], [right, y], [x, bottom]],
        uvs: vec![[1., 1.], [0., 0.], [1., 0.], [0., 1.]],
        triangles: vec![[1, 2, 0], [1, 0, 3]],
        bindings: vec![],
    }
}

fn puppet(parts: Vec<Part>) -> Puppet {
    Puppet {
        name: "Test".into(),
        size: [4, 2],
        parameters: vec![
            Parameter {
                id: "blink_l".into(),
                name: "Blink".into(),
                axis: vec![0., 1.],
                default: 0.,
            },
            Parameter {
                id: "pose".into(),
                name: "Pose".into(),
                axis: vec![-1., 0., 1.],
                default: 0.,
            },
        ],
        parts,
    }
}

fn binding(parameter: usize, opacities: &[f32]) -> Binding {
    Binding {
        parameter,
        forms: opacities
            .iter()
            .map(|&opacity| Form {
                opacity,
                deltas: vec![[12., -5.]; 4],
            })
            .collect(),
    }
}

fn reopen(model: &Puppet) -> Psd {
    let bytes = encode(model).unwrap();
    assert_eq!(&bytes[..6], b"8BPS\0\x01");
    assert_eq!(&bytes[22..26], &[0, 8, 0, 3]); // 8 bits per channel, RGB
    assert_eq!(psd::psd_info(&bytes).unwrap().depth, 8);
    let doc = psd::decode_psd(&bytes).unwrap();
    assert_eq!([doc.width, doc.height], model.size);
    assert!(doc.layers.iter().all(|layer| layer.kind == PsdKind::Pixels
        && layer.blend == *b"norm"
        && !layer.clip
        && !layer.locked
        && !layer.alpha_locked
        && layer.mask.is_none()));
    doc
}

#[test]
fn names_crops_and_straight_rgba_survive_the_psd_reader() {
    let ink = [[4, 20, 40, 0], [240, 151, 11, 37], [1, 2, 3, 255]];
    let model = puppet(vec![
        part("目", [-1, 1], 3, &ink),
        part("Iris", [1, 0], 1, &[[50, 90, 120, 255]]),
        part("  iris\n", [1, 0], 1, &[[17, 29, 75, 255]]),
        part("Iris (2)", [4, -1], 1, &[[8, 9, 20, 255]]),
        part("\0", [7, 6], 1, &[[5, 6, 7, 255]]),
    ]);
    let doc = reopen(&model);
    let names: Vec<_> = doc.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(names[..4], ["目", "Iris", "iris (3)", "Iris (2)"]);
    assert!(!names[4].trim().is_empty());
    let first = &doc.layers[0];
    assert_eq!(
        (first.left, first.top, first.width, first.height),
        (-1, 1, 3, 1)
    );
    assert_eq!(first.pixels, ink.as_flattened());
    assert_eq!(&doc.merged[4..8], &[17, 29, 75, 255]);
    assert_eq!(doc.merged[19], 37);
    assert_eq!(&doc.merged[20..24], &ink[2]);
    assert_eq!(doc.merged[3], 0);
}

#[test]
fn neutral_exposure_leaves_replacement_art_ready_and_geometry_unposed() {
    let backdrop = part("Face", [1, 1], 1, &[[0, 0, 0, 255]]);
    let mut eye = part("Open", [1, 1], 1, &[[255, 0, 0, 255]]);
    eye.opacity = 0.5;
    eye.bindings = vec![binding(0, &[1., 0.]), binding(1, &[1., 0.5, 1.])];
    let mut shut = part("Closed", [1, 1], 1, &[[0, 255, 0, 255]]);
    shut.opacity = 0.75;
    shut.bindings.push(binding(0, &[0., 1.]));
    let doc = reopen(&puppet(vec![backdrop, eye, shut]));
    assert_eq!(doc.layers.len(), 3);
    let open = &doc.layers[1];
    assert!(open.visible);
    assert_eq!((open.left, open.top, open.opacity), (1, 1, 64));
    let alternate = &doc.layers[2];
    assert!(!alternate.visible);
    assert_eq!(alternate.opacity, 191);
    assert_eq!(alternate.pixels, [0, 255, 0, 255]);
    assert_eq!(doc.merged[20..24], [64, 0, 0, 255]);
}

#[test]
fn cropped_mask_and_full_source_coexist_without_moving_later_references() {
    let white = part("Sclera", [1, 0], 2, &[[255; 4], [255, 255, 255, 128]]);
    let intervening = part("Iris [full]", [3, 0], 1, &[[0, 255, 0, 255]]);
    let ink = [[201, 80, 17, 128]; 4];
    let mut iris = part("Iris", [0, 0], 4, &ink);
    iris.clip_to = Some(0);
    let lip = part("Lip", [1, 1], 1, &[[10, 14, 15, 255]]);
    let mut teeth = part("Teeth", [1, 1], 1, &[[235, 250, 244, 255]]);
    teeth.clip_to = Some(3);
    let doc = reopen(&puppet(vec![white, intervening, iris, lip, teeth]));
    assert_eq!(doc.layers.len(), 6);
    let applied = &doc.layers[2];
    assert_eq!(applied.name, "Iris");
    assert!(applied.visible);
    assert_eq!(&applied.pixels[4..8], &ink[1]);
    assert_eq!(&applied.pixels[8..12], &[201, 80, 17, 64]);
    assert_eq!((applied.pixels[3], applied.pixels[15]), (0, 0));
    let full = &doc.layers[3];
    assert!(!full.visible);
    assert_eq!(full.name, "Iris [full] (2)");
    assert_eq!(full.pixels, ink.as_flattened());
    assert_eq!(doc.merged[3], 0);
    assert_eq!(doc.merged[4..8], [228, 167, 136, 255]);
    assert_eq!(doc.merged[11], 160);
    assert_eq!(doc.merged[12..16], [0, 255, 0, 255]);
    assert_eq!(doc.merged[20..24], [235, 250, 244, 255]);
}

#[test]
fn hidden_base_and_empty_intersection_keep_recoverable_drawings() {
    let mut white = part("Eye", [2, 0], 1, &[[255; 4]]);
    white.opacity = 0.5;
    white.bindings.push(binding(0, &[0., 1.]));
    let mut iris = part("Iris", [2, 0], 1, &[[70, 80, 120, 255]]);
    iris.opacity = 0.5;
    iris.clip_to = Some(0);
    let mut glint = part("Highlight", [2, 1], 1, &[[255; 4]]);
    glint.clip_to = Some(0);
    let doc = reopen(&puppet(vec![white, iris, glint]));
    assert_eq!(doc.layers.len(), 4);
    assert!(doc.layers.iter().all(|layer| !layer.visible));
    assert_eq!(doc.layers[1].opacity, 64);
    assert_eq!(doc.layers[2].opacity, 128);
    assert_eq!(doc.layers[3].name, "Highlight");
    assert_eq!(doc.layers[3].pixels, [255; 4]);
    assert!(doc.merged.iter().all(|&value| value == 0));
}

#[test]
fn corrupt_or_unplaceable_parts_return_errors() {
    let mut model = puppet(vec![part("Eye", [0, 0], 1, &[[255; 4]])]);
    model.parts[0].clip_to = Some(0);
    assert!(encode(&model).is_err());
    model.parts[0].clip_to = None;
    model.parts[0].bindings.push(binding(0, &[1.]));
    assert!(encode(&model).is_err());
    model.parts[0].bindings.clear();
    model.parts[0].vertices[0][0] = f32::NAN;
    assert!(encode(&model).is_err());
    model.parts[0].vertices[0][0] = 1.;
    model.size = [30_000; 2];
    assert!(encode(&model).is_err()); // over the decoded pixel budget
    model.size = [4, 2];
    model.parts[0].png.truncate(10);
    assert!(encode(&model).is_err());
}
