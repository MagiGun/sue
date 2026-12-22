//! Encode the small synthetic scene in each binary layout, including
//! Blender-style packed normals, 64-bit IDs, nested records and raw media.

use super::{TRI, never_read};
use crate::model3d::fbx::read::{Budget, Node, Value};
use crate::model3d::fbx::{ascii, binary, large, read};
use crate::model3d::{Gltf, Materials, file_of, import, parse, sample};

fn blob(out: &mut Vec<u8>, tag: u8, data: &[u8]) {
    out.push(tag);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

fn put(out: &mut Vec<u8>, node: &Node<'_>, width: usize, zipped: bool, picture: Option<&[u8]>) {
    let start = out.len();
    out.resize(start + width * 3, 0);
    out.push(node.key.len() as u8);
    out.extend_from_slice(node.key.as_bytes());
    let at = out.len();
    for value in &node.values {
        match value {
            Value::Integer(n) => {
                out.push(b'L');
                out.extend_from_slice(&n.to_le_bytes());
            }
            Value::Real(n) => {
                out.push(b'D');
                out.extend_from_slice(&n.to_le_bytes());
            }
            Value::Text(text) => blob(out, b'S', text),
            Value::Blob(bytes) => blob(out, b'R', bytes),
            Value::Array(a) => {
                let (kind, data) = if node.key.ends_with("Index") {
                    (
                        b'i',
                        (0..a.len())
                            .flat_map(|i| a.index(i).unwrap().to_le_bytes())
                            .collect::<Vec<_>>(),
                    )
                } else if node.key == "Normals" {
                    (
                        b'f',
                        a.vector::<3>(0)
                            .unwrap()
                            .into_iter()
                            .flat_map(|v| (v as f32).to_le_bytes())
                            .collect(),
                    )
                } else {
                    (b'd', a.data.to_vec())
                };
                out.push(kind);
                let bytes = if zipped {
                    miniz_oxide::deflate::compress_to_vec_zlib(&data, 4)
                } else {
                    data
                };
                for n in [a.len() as u32, u32::from(zipped), bytes.len() as u32] {
                    out.extend_from_slice(&n.to_le_bytes());
                }
                out.extend_from_slice(&bytes);
            }
        }
    }
    let span = out.len() - at;
    for child in &node.children {
        put(out, child, width, zipped, picture);
    }
    if node.key == "Video"
        && let Some(bytes) = picture
    {
        put(
            out,
            &Node {
                key: "Content",
                values: vec![Value::Blob(bytes)],
                children: Vec::new(),
            },
            width,
            zipped,
            None,
        );
    }
    if !node.children.is_empty() {
        out.resize(out.len() + width * 3 + 1, 0);
    }
    for (i, value) in [out.len(), node.values.len(), span].into_iter().enumerate() {
        let offset = start + width * i;
        out[offset..offset + width].copy_from_slice(&(value as u64).to_le_bytes()[..width]);
    }
}

fn file(version: u32, zipped: bool, picture: Option<&[u8]>) -> Vec<u8> {
    let text = TRI.replace("7400", &version.to_string());
    let root = ascii::read(text.as_bytes(), &mut Budget::new()).unwrap();
    let mut out = binary::MAGIC.to_vec();
    out.extend_from_slice(&version.to_le_bytes());
    let width = if version >= 7500 { 8 } else { 4 };
    for child in &root.children {
        put(&mut out, child, width, zipped, picture);
    }
    out.resize(out.len() + width * 3 + 1, 0);
    out
}

#[test]
fn both_binary_headers_accept_zlib_and_packed_arrays_plus_embedded_png() {
    let picture = sample::four_colors_png();
    assert!(!picture.is_empty());
    for version in [7400, 7500] {
        for zipped in [false, true] {
            let bytes = file(version, zipped, Some(&picture));
            let entity = import(bytes, "Badge", "fbx", &never_read).unwrap();
            let paint = Materials::of(&entity).unwrap();
            assert_eq!(paint.slots()[0].picture, Some([2, 2]));
            assert_eq!(paint.uv_of(0), Some([[1., 1.], [0., 0.], [0., 1.]]));
            let gltf = Gltf::read(file_of(&entity).unwrap().0, &never_read).unwrap();
            assert_eq!(&*gltf.image(0).unwrap(), picture.as_slice());
            assert_eq!(parse(&gltf).unwrap().points[0], [1., 0., 0.]);
            assert_eq!(
                gltf.json["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"],
                serde_json::json!([0.25, 0.5, 1.0, 1.0])
            );
        }
    }
}

#[test]
fn reject_invalid_offsets_truncation_and_changed_array_sizes_before_expansion() {
    for version in [7400, 7500] {
        let bytes = file(version, true, None);
        let start = binary::MAGIC.len() + 4;
        let width = if version == 7500 { 8 } else { 4 };
        for cut in [
            0,
            start - 1,
            start + width,
            bytes.len() / 2,
            bytes.len() - 1,
        ] {
            assert!(read(&bytes[..cut]).is_err());
        }
        for offset in [0, width, width * 2] {
            let mut broken = bytes.clone();
            broken[start + offset..start + offset + width].fill(0xff);
            assert!(read(&broken).is_err());
        }
        let array = bytes
            .windows(9)
            .position(|s| s == b"d\x09\0\0\0\x01\0\0\0")
            .unwrap();
        for (offset, value) in [(1, 8u32), (1, 10), (5, 42), (9, u32::MAX), (13, 0)] {
            let mut broken = bytes.clone();
            broken[array + offset..array + offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(read(&broken).is_err());
        }
        let mut huge = bytes.clone();
        huge[array + 1..array + 5].fill(0xff);
        assert_eq!(read(&huge).err(), Some(large()));
    }
}

#[test]
fn embedded_image_and_aggregate_array_limits_precede_decoding() {
    let mut picture = sample::four_colors_png();
    picture[16..20].copy_from_slice(&4097u32.to_be_bytes());
    let bytes = file(7500, true, Some(&picture));
    assert_eq!(read(&bytes).err(), Some(tr!("model-fbx-texture")));
    let mut corrupt = sample::four_colors_png();
    corrupt.truncate(24);
    let bytes = file(7400, false, Some(&corrupt));
    assert_eq!(
        import(bytes, "Badge", "fbx", &never_read).err(),
        Some(tr!("model-fbx-texture"))
    );
    let mut budget = Budget::new();
    let chunk = 4 * 1024 * 1024;
    assert_eq!(budget.array(chunk, 8), Ok(chunk * 8));
    assert_eq!(budget.array(chunk, 8), Ok(chunk * 8));
    assert_eq!(budget.array(chunk, 8), Err(large()));
    assert_eq!(budget.array(usize::MAX, 8), Err(large()));
}
