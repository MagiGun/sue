use super::*;
use crate::model3d::{import, sample};
use crate::three::{Placement, paint};
use sue_core::ReversibleTransaction;
use sue_core::codec::Writer;

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut writer = Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

fn pixel(tile: &RasterTile2D, x: usize) -> [u8; 4] {
    tile.bytes().unwrap().as_chunks::<4>().0[64 * 128 + x]
}

/// The lower layer is a green painted model nearer the camera. The
/// ordinary layer compositor puts the red painted model above it.
fn overlaps() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 128,
        height: 128,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let model = import(sample::painted_gltf(false), "Square", "gltf", &|_| None).unwrap();
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        style: 0,
        ..View3D::default()
    };
    let (mut add, near) =
        three::new_layer_viewed(&arena, picture, None, "Near", model, Some(view)).unwrap();
    add.apply(&mut arena).unwrap();
    let (mut copy, top) = doc::duplicate(&arena, picture, near).unwrap();
    copy.apply(&mut arena).unwrap();
    for (layer, color) in [(near, [0, 255, 0]), (top, [255, 0, 0])] {
        let brush = paint::Brush {
            size: 19.,
            hardness: 1.,
            color,
            ..paint::Brush::default()
        };
        let point = |x| paint::Point {
            pos: [x, 64.],
            pressure: 1.,
        };
        let mut stroke = paint::Stroke::start(&arena, layer, 0, brush, point(45.)).unwrap();
        stroke.push(point(82.));
        stroke
            .finish(&arena)
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let raised = Placement {
        position: [0., 0., 0.35],
        ..Placement::default()
    };
    three::set_placement(&arena, near, &raised, "Place")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    (arena, picture, near, top)
}

#[test]
fn nearer_painted_surface_wins_against_layer_order_and_undo_is_exact() {
    let (mut arena, picture, near, top) = overlaps();
    let before = bytes(&arena);
    let copies = sue_core::shared_copies();
    let plan = ScenePlan::new(&arena, picture, top, &[near]).unwrap();
    assert_eq!(sue_core::shared_copies(), copies);
    let snapshot = plan.render(|_| true).unwrap();
    let green = pixel(doc::raster(&arena, near).unwrap(), 64);
    let red = pixel(doc::raster(&arena, top).unwrap(), 64);
    assert!(green[1] > 80 && green[0] == 0 && red[0] > 80 && red[1] == 0);
    assert_eq!(pixel(snapshot.raster(), 64), green);
    let reviewed = snapshot.raster().bytes().unwrap().as_ptr();
    let (mut edit, id) = snapshot.into_edit(&arena, picture, top, &[near]).unwrap();
    assert!(bytes(&arena) == before);
    edit.apply(&mut arena).unwrap();
    assert_eq!(picture::layers(&arena, picture).last(), Some(&id));
    assert_eq!(
        doc::raster(&arena, id).unwrap().bytes().unwrap().as_ptr(),
        reviewed
    );
    for source in [near, top] {
        assert!(!LayerStyle::of(arena.get_by_id(source).unwrap()).visible);
        let model = model_of(&arena, source).unwrap();
        assert!(paint::texture_of(&arena, model, 0).is_some());
    }
    let after = bytes(&arena);
    edit.revert(&mut arena).unwrap();
    assert!(bytes(&arena) == before);
    edit.apply(&mut arena).unwrap();
    assert!(bytes(&arena) == after);
}

#[test]
fn uses_one_camera_preserving_each_layers_own_light_offset_and_fractional_mask() {
    let (mut arena, picture, near, top) = overlaps();
    let red = pixel(doc::raster(&arena, top).unwrap(), 64);
    let other = View3D {
        pan: [2.5, 0.],
        ..View3D::of(arena.get_by_id(top).unwrap())
    };
    three::set_view(&arena, top, &other, "Move camera")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(pixel(doc::raster(&arena, top).unwrap(), 64)[3], 0);
    let dim = View3D {
        ambient: 0.25,
        intensity: 0.,
        ..View3D::of(arena.get_by_id(near).unwrap())
    };
    three::set_view(&arena, near, &dim, "Light")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let green = pixel(doc::raster(&arena, near).unwrap(), 64);
    arena
        .get_by_id_mut(near)
        .unwrap()
        .properties_mut()
        .set(picture::X, 3_i64);
    let (mut mask, _) = doc::new_mask(&arena, near, |x, _| match x {
        64 => 0.,
        67 => 0.5,
        _ => 1.,
    })
    .unwrap();
    mask.apply(&mut arena).unwrap();
    let result = ScenePlan::new(&arena, picture, near, &[top])
        .unwrap()
        .render(|_| true)
        .unwrap();
    assert_eq!(
        pixel(result.raster(), 64),
        red,
        "the hole sees the custom camera's target"
    );
    let [r, g, _, a] = pixel(result.raster(), 67);
    assert!(r.abs_diff(red[0] / 2) <= 1 && g.abs_diff(green[1] / 2) <= 1 && a == 255);
    assert_eq!(pixel(result.raster(), 68), green);
}

#[test]
fn cancel_stale_paint_and_selection_changes_never_publish_a_partial_render() {
    let (mut arena, picture, near, top) = overlaps();
    let plan = |arena: &Arena| ScenePlan::new(arena, picture, top, &[near]).unwrap();
    let before = bytes(&arena);
    assert!(plan(&arena).render(|fraction| fraction < 0.4).is_err());
    let snapshot = plan(&arena).render(|_| true).unwrap();
    assert!(snapshot.into_edit(&arena, picture, near, &[top]).is_err());
    assert!(bytes(&arena) == before);
    let pending = plan(&arena);
    let texture = paint::texture_of(&arena, model_of(&arena, near).unwrap(), 0).unwrap();
    doc::raster_mut(&mut arena, texture)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(0);
    let edited = bytes(&arena);
    let snapshot = pending.render(|_| true).unwrap();
    assert_eq!(
        pixel(snapshot.raster(), 64),
        pixel(doc::raster(&arena, near).unwrap(), 64)
    );
    assert!(snapshot.into_edit(&arena, picture, top, &[near]).is_err());
    assert!(bytes(&arena) == edited);
}

#[test]
fn rejects_interleaved_or_unsupported_layers_and_over_budget_renders_before_work() {
    assert!(fits([640, 480], 2, 0));
    assert!(!fits([4096, 4096], 2, 0));
    assert!(!fits([1, 1], 17, 0));
    assert!(!fits([u32::MAX, u32::MAX], 2, 0));
    assert!(!fits([128, 128], 2, BUDGET));
    assert!(!fits([1280, 1024], 16, 0), "the fragment pool counts");
    let (mut arena, picture, near, top) = overlaps();
    let (mut copy, above) = doc::duplicate(&arena, picture, top).unwrap();
    copy.apply(&mut arena).unwrap();
    assert!(ScenePlan::new(&arena, picture, above, &[near]).is_err());
    copy.revert(&mut arena).unwrap();
    for key in [
        picture::CLIP,
        picture::DRAFT,
        picture::LOCKED,
        effects::BORDER,
        anim::motion::KEYFRAMES,
    ] {
        let mut set = SetProperty::new(top, key, true);
        set.apply(&mut arena).unwrap();
        let before = bytes(&arena);
        assert!(ScenePlan::new(&arena, picture, top, &[near]).is_err());
        assert!(bytes(&arena) == before);
        set.revert(&mut arena).unwrap();
    }
    let mut lines = SetProperty::new(top, three::STYLE, 1_i64);
    lines.apply(&mut arena).unwrap();
    assert!(ScenePlan::new(&arena, picture, top, &[near]).is_err());
}

#[test]
fn equal_depth_respects_stack_order_and_a_half_transparent_layer_reveals_the_rest() {
    let pass = |color: [u8; 4], depth: f32, opacity: f32| Pass {
        style: LayerStyle {
            opacity,
            ..LayerStyle::default()
        },
        color: RasterTile2D::from_bytes(1, 1, PixelFormat::Rgba8, color.to_vec()).unwrap(),
        depth: vec![depth],
        mask: None,
    };
    let mut scratch = [Fragment::default(); MAX_MODELS];
    let layers = [
        pass([255, 0, 0, 255], 3., 1.),
        pass([0, 255, 0, 255], 3., 1.),
    ];
    assert_eq!(resolve(&layers, 0, 0, &mut scratch), [255, 0, 0, 255]);
    let mixed = [
        pass([0, 0, 255, 255], 4., 1.),
        pass([255, 0, 0, 255], 2., 0.5),
        pass([0, 255, 0, 255], 3., 0.5),
    ];
    assert_eq!(resolve(&mixed, 0, 0, &mut scratch), [128, 64, 64, 255]);
    assert_eq!(resolve(&mixed, 1, 0, &mut scratch), [0; 4]);
}

#[test]
fn silhouettes_inherit_surface_depth_without_lifting_floor_shadows() {
    let size = [5, 1];
    let infinity = f32::INFINITY;
    let buffers = three::Buffers {
        size,
        depth: vec![infinity, 2., infinity, infinity, infinity],
        normal: vec![[0.; 3]; 5],
        light: vec![1.; 5],
        fog: vec![],
        cover: vec![],
        faint: vec![],
        guide: vec![],
        floor: vec![0., 0., 0., 1., 0.],
        color: vec![],
        region: [0, 0, 5, 1],
    };
    let mut color = vec![0; 20];
    color[3] = 180;
    color[7] = 255;
    color[11] = 180;
    color[15] = 97;
    let tile = RasterTile2D::from_bytes(5, 1, PixelFormat::Rgba8, color).unwrap();
    let depth = outline_depth(buffers, &tile, &View3D::default());
    assert_eq!(depth, [2., 2., 2., infinity, infinity]);
}
