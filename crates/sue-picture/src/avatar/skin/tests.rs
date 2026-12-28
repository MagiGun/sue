use super::super::model::{Binding, Form};
use super::*;

fn puppet(size: [u32; 2], parts: Vec<Part>) -> Puppet {
    Puppet {
        name: String::new(),
        size,
        parameters: vec![],
        parts,
    }
}

fn quad(w: f32, h: f32) -> Part {
    Part {
        name: String::new(),
        clip_to: None,
        opacity: 1.,
        png: vec![],
        vertices: vec![[0., 0.], [w, 0.], [w, h], [0., h]],
        uvs: vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        bindings: vec![],
    }
}

fn solid(rgba: [u8; 4]) -> Texture {
    Texture::new([1, 1], rgba.to_vec())
}

fn form(delta: [f32; 2], opacity: f32) -> Form {
    Form {
        deltas: if delta == [0., 0.] {
            vec![]
        } else {
            vec![delta; 4]
        },
        opacity,
    }
}

#[test]
fn interpolates_nonuniform_stops_and_combines_controls() {
    let mut part = quad(1., 2.);
    part.opacity = 0.8;
    part.bindings.push(Binding {
        parameter: Channel::MouthOpen as usize,
        forms: vec![
            form([0., 0.], 1.),
            form([2., 4.], 0.25),
            form([4., 2.], 0.75),
            form([0., 0.], 1.),
            form([0., 0.], 1.),
        ],
    });
    part.bindings.push(Binding {
        parameter: Channel::Hair as usize,
        forms: vec![
            form([1., -1.], 1.),
            form([0., 0.], 1.),
            form([-2., 2.], 0.5),
        ],
    });
    let axis = Channel::MouthOpen.axis();
    let pose = Pose::default()
        .with(Channel::MouthOpen, (axis[1] + axis[2]) * 0.5)
        .with(Channel::Hair, 0.5);
    let (v, opacity) = pose_part(&part, pose);
    assert!((opacity - 0.3).abs() < 1e-6);
    assert!((v[2][0] - 3.).abs() < 1e-6 && (v[2][1] - 6.).abs() < 1e-6);
    assert_eq!(
        pose_part(&part, Pose::default()),
        (part.vertices.clone(), 0.8)
    );
    let end = Pose::default().with(Channel::Hair, 1.);
    assert_eq!(pose_part(&part, end).0[0], [-2., 2.]);
}

#[test]
fn identity_keeps_low_alpha_rgb_and_shared_edges_exact() {
    let size = [5, 3];
    let tex = Texture::new(
        size,
        (1..=15u8)
            .flat_map(|n| {
                [
                    n * 17,
                    255 - n,
                    n * 5,
                    if n.is_multiple_of(2) { 1 } else { 233 },
                ]
            })
            .collect(),
    );
    let mut part = quad(5., 3.);
    // A nonintegral grid boundary with texture coordinates rounded to f32.
    part.vertices.extend([[5. / 3., 0.], [5. / 3., 3.]]);
    part.uvs.extend([[1. / 3., 0.], [1. / 3., 1.]]);
    part.triangles = vec![[0, 4, 5], [0, 5, 3], [4, 1, 2], [5, 2, 4]];
    let model = puppet(size, vec![part]);
    let image = render(&model, std::slice::from_ref(&tex), Pose::default(), size).unwrap();
    assert_eq!(image, tex.rgba);
    assert!(tex.half.get().is_none());
    render(&model, std::slice::from_ref(&tex), Pose::default(), [2, 1]).unwrap();
    assert!(tex.half.get().is_some());
    assert_eq!(
        render(&model, std::slice::from_ref(&tex), Pose::default(), size).unwrap(),
        image
    );
}

#[test]
fn odd_crop_shares_the_middle_and_preserves_the_last_row_and_column() {
    let mut bytes = [255, 0, 0, 0].repeat(15);
    bytes[28..32].copy_from_slice(&[0, 255, 0, 255]);
    bytes[56..60].copy_from_slice(&[0, 0, 255, 255]);
    let source = Texture::new([5, 3], bytes);
    let half = source.smaller().unwrap();
    assert_eq!(half.size, [2, 1]);
    // One half of the green center texel per side, the entire blue corner
    // on the right. Invisible red cannot contribute to either color.
    assert_eq!(half.rgba, [0, 255, 0, 17, 0, 85, 170, 51]);
    let last = half.smaller().unwrap();
    assert_eq!(last.size, [1, 1]);
    assert_eq!(last.rgba, [0, 128, 128, 34]);
    for size in [[5, 1], [1, 5]] {
        let line = Texture::new(
            size,
            [0, 50, 100, 150, 200].map(|n| [n, 0, 0, 255]).concat(),
        );
        let half = line.smaller().unwrap();
        assert_eq!(half.rgba, [40, 0, 0, 255, 160, 0, 0, 255]);
        assert_eq!(half.smaller().unwrap().rgba, [100, 0, 0, 255]);
    }
}

#[test]
fn one_third_scale_blends_levels_in_premultiplied_space_at_the_same_uv() {
    let row = [[255, 0, 0, 255].repeat(6), [0, 255, 0, 0].repeat(6)].concat();
    let model = puppet([12, 3], vec![quad(12., 3.)]);
    let textures = [Texture::new(model.size, row.repeat(3))];
    let image = render(&model, &textures, Pose::default(), [4, 1]).unwrap();
    // At the two inner centers the half-size alphas are 255 and 0. The
    // quarter-size ones are 175.625 and 80. Blend by log2(3) - 1.
    assert_eq!(
        image,
        [255, 0, 0, 255, 255, 0, 0, 209, 255, 0, 0, 47, 0, 0, 0, 0]
    );
}

#[test]
fn reduced_previews_resolve_stripes_and_pay_for_each_needed_level_only_once() {
    let model = puppet([12, 6], vec![quad(12., 6.)]);
    let stripes = [0, 0, 0, 255, 255, 255, 255, 255].repeat(36);
    let textures = [Texture::new(model.size, stripes)];
    let tex = &textures[0];
    let original = tex.buffer_bytes();
    assert_eq!(original, tex.rgba.capacity());
    let draw = |size| render(&model, &textures, Pose::default(), size).unwrap();
    assert_eq!(draw([6, 3]), [128, 128, 128, 255].repeat(18));
    let first = tex.half.get().unwrap().as_deref().unwrap();
    assert!(first.half.get().is_none());
    assert_eq!(
        tex.buffer_bytes(),
        original + std::mem::size_of::<Texture>() + first.rgba.capacity()
    );
    assert_eq!(draw([4, 2]), [128, 128, 128, 255].repeat(8));
    let second = first.half.get().unwrap().as_deref().unwrap();
    assert_eq!(second.size, [3, 1]);
    assert!(second.half.get().is_none());
    let retained = tex.buffer_bytes();
    assert_eq!(draw([4, 2]), [128, 128, 128, 255].repeat(8));
    assert!(std::ptr::eq(
        tex.smaller().unwrap().smaller().unwrap(),
        second
    ));
    assert_eq!(tex.buffer_bytes(), retained);
}

#[test]
fn minified_mask_uses_averaged_coverage() {
    let mut iris = quad(4., 4.);
    iris.clip_to = Some(0);
    let model = puppet([4, 4], vec![quad(4., 4.), iris]);
    let textures = [
        Texture::new([4, 4], [0, 0, 0, 255, 255, 0, 0, 0].repeat(8)),
        solid([0, 0, 255, 255]),
    ];
    let result = render(&model, &textures, Pose::default(), [2, 2]).unwrap();
    assert_eq!(result, [0, 0, 170, 192].repeat(4));
}

#[test]
fn hidden_parts_and_malformed_inputs_do_not_allocate_reduced_pixels() {
    let mut model = puppet([4, 4], vec![quad(4., 4.), quad(4., 4.)]);
    let mut textures = [
        Texture::new([4, 4], vec![255; 64]),
        Texture::new([u32::MAX; 2], vec![]),
    ];
    assert!(render(&model, &textures, Pose::default(), [1, 1]).is_err());
    assert!(textures[0].half.get().is_none());
    textures[1] = solid([0; 4]);
    model.parts[0].opacity = 0.;
    assert_eq!(
        render(&model, &textures, Pose::default(), [1, 1]).unwrap(),
        [0; 4]
    );
    assert!(textures.iter().all(|tex| tex.half.get().is_none()));
}

#[test]
fn half_open_edges_include_top_left_once_even_with_reversed_winding() {
    let mut part = quad(2., 2.);
    for p in &mut part.vertices {
        p[0] += 0.5;
        p[1] += 0.5;
    }
    part.triangles[1].reverse();
    let ink = [20, 80, 96, 128];
    let image = render(
        &puppet([3, 3], vec![part]),
        &[solid(ink)],
        Pose::default(),
        [3, 3],
    )
    .unwrap();
    let z = [0; 4];
    assert_eq!(image, [ink, ink, z, ink, ink, z, z, z, z].concat());
}

#[test]
fn an_exact_center_on_a_sloping_left_edge_belongs_to_the_triangle() {
    let mut part = quad(29., 7.);
    part.triangles.truncate(1);
    let img = render(
        &puppet([29, 7], vec![part]),
        &[solid([255; 4])],
        Pose::default(),
        [29, 7],
    )
    .unwrap();
    // The left edge crosses precisely (14.5, 3.5). Rounding a slope early
    // could send the first covered center to the next column.
    assert_eq!(img[4 * (3 * 29 + 13) + 3], 0);
    assert_eq!(img[4 * (3 * 29 + 14) + 3], 255);
}

#[test]
fn four_tap_sampling_ignores_hidden_color_and_clamps_to_texture_edge() {
    let hidden = [255, 0, 0, 0];
    let blue = [0, 30, 255, 255];
    let texture = Texture::new([2, 2], [blue, hidden, hidden, hidden].concat());
    let model = puppet([2, 2], vec![quad(2., 2.)]);
    let textures = [texture];
    let small = render(&model, &textures, Pose::default(), [1, 1]).unwrap();
    assert_eq!(small, [0, 30, 255, 64]);
    let big = render(&model, &textures, Pose::default(), [4, 4]).unwrap();
    assert_eq!(big[..4], blue);
    assert_eq!(big[4..8], [0, 30, 255, 191]);
    assert_eq!(big[60..], [0; 4]);
}

#[test]
fn moved_crop_uses_picture_coordinates_and_clips_to_frame() {
    let mut part = quad(2., 1.);
    part.bindings.push(Binding {
        parameter: Channel::Breath as usize,
        forms: vec![form([0., 0.], 1.), form([-1., 0.], 0.5)],
    });
    let texture = Texture::new([2, 1], vec![255, 0, 0, 255, 0, 255, 0, 255]);
    let model = puppet([3, 1], vec![part]);
    let pose = Pose::default().with(Channel::Breath, 1.);
    assert_eq!(
        render(&model, &[texture], pose, [3, 1]).unwrap(),
        [0, 255, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}

#[test]
fn sheared_mesh_samples_the_original_texture_at_each_moved_center() {
    let mut part = quad(2., 2.);
    part.bindings.push(Binding {
        parameter: Channel::Breath as usize,
        forms: vec![
            form([0., 0.], 1.),
            Form {
                deltas: vec![[0., 0.], [0., 0.], [1., 0.], [1., 0.]],
                opacity: 1.,
            },
        ],
    });
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let tex = Texture::new([2, 1], [red, blue].concat());
    let pose = Pose::default().with(Channel::Breath, 1.);
    let image = render(&puppet([3, 2], vec![part]), &[tex], pose, [3, 2]).unwrap();
    assert_eq!(
        image,
        [
            red,
            [64, 0, 191, 255],
            [0; 4],
            [0; 4],
            [191, 0, 64, 255],
            blue
        ]
        .concat()
    );
}

#[test]
fn soft_mask_is_the_named_base_not_the_accumulated_canvas() {
    let mut parts: Vec<_> = (0..4).map(|_| quad(1., 1.)).collect();
    parts[0].opacity = 0.5;
    parts[2].clip_to = Some(0);
    parts[3].clip_to = Some(0);
    let textures = [
        solid([255, 255, 255, 128]),
        solid([0, 0, 255, 255]),
        solid([0, 255, 0, 255]),
        solid([255, 0, 0, 255]),
    ];
    let result = render(&puppet([1, 1], parts), &textures, Pose::default(), [1, 1]).unwrap();
    // Both clipped layers use alpha 64/255, unaffected by the opaque blue layer.
    assert_eq!(result, [64, 48, 143, 255]);
}

#[test]
fn interleaved_masks_remain_independent_and_reused_storage_is_cleared() {
    let mut parts: Vec<_> = (0..6).map(|_| quad(1., 1.)).collect();
    parts[2].clip_to = Some(0);
    parts[3].opacity = 0.;
    parts[4].clip_to = Some(1);
    parts[5].clip_to = Some(3);
    assert_eq!(masks(&parts).unwrap().1, 2);
    let textures = [
        solid([255, 0, 0, 128]),
        solid([0; 4]),
        solid([0, 0, 255, 255]),
        solid([255; 4]),
        solid([0, 255, 0, 255]),
        solid([255; 4]),
    ];
    let result = render(&puppet([1, 1], parts), &textures, Pose::default(), [1, 1]).unwrap();
    assert_eq!(result, [85, 0, 170, 192]);
}

#[test]
fn strips_crossing_scanlines_do_not_lose_or_duplicate_pixels() {
    let part = quad(7., 5.);
    let tex = solid([25, 60, 231, 93]);
    let mesh = raster::Mesh::new(&part, &tex, Pose::default(), [1., 1.]).unwrap();
    let mut bytes = vec![0; 35 * 4];
    for (i, dst) in bytes.chunks_mut(4 * 4).enumerate() {
        let mut pixels = vec![[0.; 4]; dst.len() / 4];
        mesh.draw(7, i * 4, &mut pixels, raster::Coverage::Plain);
        raster::finish(&pixels, dst);
    }
    assert_eq!(bytes, tex.rgba.repeat(35));
}

#[test]
fn rejects_invalid_data_before_sampling() {
    let mut model = puppet([1, 1], vec![quad(1., 1.)]);
    let mut textures = [solid([255; 4])];
    let pose = Pose::default();
    let size = model.size;
    assert!(render(&model, &textures, pose, [0, 1]).is_err());
    assert!(render(&model, &textures, pose, [4096, 4097]).is_err());
    assert!(render(&model, &[], pose, size).is_err());
    model.parts[0].clip_to = Some(0);
    assert!(render(&model, &textures, pose, size).is_err());
    model.parts[0].clip_to = None;
    model.parts[0].triangles[0][2] = 14;
    assert!(render(&model, &textures, pose, size).is_err());
    model.parts[0].triangles[0][2] = 2;
    model.parts[0].vertices[0][0] = f32::NAN;
    assert!(render(&model, &textures, pose, size).is_err());
    model.parts[0].vertices[0][0] = 0.;
    model.parts[0].bindings.push(Binding {
        parameter: usize::MAX,
        forms: vec![],
    });
    assert!(render(&model, &textures, pose, size).is_err());
    model.parts[0].bindings.clear();
    textures[0].rgba.pop();
    assert!(render(&model, &textures, pose, size).is_err());
}
