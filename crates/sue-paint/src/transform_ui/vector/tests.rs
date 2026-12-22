use super::*;
use crate::brush::Tip;
use crate::select::{Op, Selection};
use crate::studio::Gesture;
use crate::transform::Mode;
use crate::transform_ui::Handle;
use sue_model::brush::param;
use sue_model::{AttributeData, Domain};

/// An engine stroke with tablet data and a legacy straight line. Both
/// forms still have to replay on the same layer after a box edit.
fn with_lines(work: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, EntityId)) {
    let mut rice = sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = sue_wm::Theme::from_rice(&rice);
    let mut world = sue_wm::World {
        arena: Arena::new(),
        rice,
    };
    let mut cx = AppletContext {
        world: &mut world,
        history: &mut sue_core::UndoStack::new(),
        sue_history: None,
        typing: &mut sue_wm::Typing::default(),
        requests: &mut Vec::new(),
        catalog: &sue_wm::Catalog::default(),
        theme: &theme,
        textures: &mut sue_platform::NoTextures,
        audio: None,
        transport: &mut sue_wm::Transport::default(),
        work: &sue_wm::WorkList::default(),
        transfers: &mut sue_wm::Transfers::default(),
        view: sue_wm::ShellView {
            form_factor: sue_platform::FormFactor::Desktop,
            profile: sue_rice::HardwareProfile::Balanced,
            now: sue_core::clock::Instant::now(),
            dt: 0.0,
            page: None,
            reveal: 1.0,
            interactive: false,
        },
    };
    let (spawn, picture) = doc::create(&doc::NewPicture {
        name: "Lines".to_owned(),
        width: 128,
        height: 96,
        ..doc::NewPicture::default()
    })
    .unwrap();
    assert!(SuePaint::apply(&mut cx, spawn));
    let tip = Tip {
        size: 4.,
        angle: 12.,
        ..Tip::default()
    };
    let colors = [[0.; 3], [1.; 3]];
    let mut stroke = vector::figure_engine_line(&[[20., 20.], [40., 20.]], tip, colors, true);
    let engine = stroke.engine.as_mut().unwrap();
    engine.device = sue_brush::input::Device::Pen;
    engine.pen[0].pressure = Some(0.25);
    engine.pen[5].pressure = Some(0.8);
    engine.pen[0].tilt = Some([0.2, 0.3]);
    engine.pen[0].twist = Some(42.);
    let line = vector::figure_line(&[[12., 60.], [74., 60.]], tip, colors, true);
    let (create, layer) = doc::add_vector_lines(
        &cx.world.arena,
        picture,
        None,
        "Ink".to_owned(),
        &[stroke, line],
    )
    .unwrap();
    assert!(SuePaint::apply(&mut cx, create));
    let mut paint = SuePaint::default();
    paint.sync_docs(&cx.world.arena);
    paint.doc_mut().unwrap().layer = Some(layer);
    work(&mut paint, &mut cx, layer);
}

fn saved(arena: &Arena) -> Vec<u8> {
    let mut file = sue_core::SueFile::new();
    file.set_arena(arena);
    file.to_bytes()
}

fn assert_replays(arena: &Arena, layer: EntityId) {
    assert!(vector::is_vector(arena, layer));
    let lines = vector::layer_lines(arena, layer);
    assert!(vector::can_replay(&lines));
    let cache = doc::raster(arena, layer).unwrap();
    let painted = vector::render(&lines, cache.width(), cache.height()).unwrap();
    assert!(
        cache.bytes() == painted.bytes(),
        "stored pixels must match a fresh replay"
    );
}

fn close(a: [f32; 2], b: [f32; 2]) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.001, "{a:?} vs {b:?}");
}

#[test]
fn scale_and_rotate_picked_ink_preserve_pen_packets_replay_and_one_undo() {
    with_lines(|paint, cx, layer| {
        let before = saved(&cx.world.arena);
        let cursor = cx.history.cursor();
        let source = vector::layer_lines(&cx.world.arena, layer);
        let original = source[0].engine.as_ref().unwrap();
        paint.picked_lines = Some((layer, vec![0]));
        paint.run("edit.transform.scale", cx);
        let session = paint.transform.as_mut().unwrap();
        assert!(session.parts.is_empty());
        *session.vector_width().unwrap() = true;
        session.scale = [1.5; 2];
        session.quarter_turn(true);
        session.center = [60., 35.];
        paint.transform_preview(cx);
        assert_eq!(vector::layer_lines(&cx.world.arena, layer), source);
        assert_eq!(cx.history.cursor(), cursor);
        let preview = doc::raster(&cx.world.arena, layer).unwrap().clone();
        paint.finish_transform(cx, true);
        let lines = vector::layer_lines(&cx.world.arena, layer);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1], source[1]);
        close(lines[0].samples[0].at, [60., 20.]);
        close(lines[0].samples.last().unwrap().at, [60., 50.]);
        assert_eq!(lines[0].marks, source[0].marks);
        close([lines[0].tip.size, lines[0].tip.angle], [6., 102.]);
        let moved = lines[0].engine.as_ref().unwrap();
        assert_eq!(moved.pen, original.pen);
        assert_eq!(moved.seed, original.seed);
        assert_eq!(moved.curve, original.curve);
        let brush = moved.brush.as_ref().unwrap();
        close(
            [
                brush.preset.value(param::SIZE).unwrap(),
                brush.preset.value(param::ANGLE).unwrap(),
            ],
            [6., 102.],
        );
        assert_ne!(moved.brush_hash, original.brush_hash);
        assert!(doc::raster(&cx.world.arena, layer).unwrap().bytes() == preview.bytes());
        assert_replays(&cx.world.arena, layer);
        let after = saved(&cx.world.arena);
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(cx.history.cursor(), cursor);
        assert!(saved(&cx.world.arena) == before);
        assert!(cx.history.redo(cx.world).unwrap());
        assert!(saved(&cx.world.arena) == after);
        let reopened = sue_core::SueFile::from_bytes(&after)
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(vector::layer_lines(&reopened, layer), lines);
        assert_replays(&reopened, layer);
    });
}

#[test]
fn free_transform_copies_a_whole_crossing_path_and_its_attributes_at_layer_offset() {
    with_lines(|paint, cx, layer| {
        let mut geometry = cx
            .world
            .arena
            .get_by_id(layer)
            .unwrap()
            .ext::<Geometry>()
            .unwrap()
            .clone();
        geometry
            .set_attribute(
                Domain::Primitive,
                "notes",
                AttributeData::Text(vec!["a".into(), "b".into()]),
            )
            .unwrap();
        let step = doc::Edit::new("Placement")
            .then(SetExtension::set(layer, geometry))
            .then(SetProperty::new(layer, picture::X, 7_i64))
            .then(SetProperty::new(layer, picture::Y, 7_i64));
        assert!(SuePaint::apply(cx, step));
        let before = saved(&cx.world.arena);
        let source = vector::layer_lines(&cx.world.arena, layer);
        let mut selection = Selection::new(128, 96);
        // Neither sample falls in this single selected pixel.
        selection.rect([38, 67, 39, 68], Op::Replace);
        paint.doc_mut().unwrap().selection = Some(selection.clone());
        paint.transform_prefs.keep_original = true;
        paint.run("edit.transform.free", cx);
        let session = paint.transform.as_mut().unwrap();
        assert_eq!(session.vector.as_ref().unwrap().picked, [1]);
        *session.vector_width().unwrap() = false;
        session.corners[1][0] -= 8.;
        session.corners[0][1] -= 3.;
        let [x, y, r, b] = session.rect;
        let expected =
            crate::transform::on_quad(&session.quad(), [(19. - x) / (r - x), (67. - y) / (b - y)]);
        paint.transform_preview(cx);
        paint.finish_transform(cx, true);
        let lines = vector::layer_lines(&cx.world.arena, layer);
        assert_eq!(lines.len(), 3);
        assert_eq!(&lines[..2], source.as_slice());
        close(lines[2].samples[0].at, expected.map(|v| v - 7.));
        assert_eq!(lines[2].tip.size, 4.);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&selection));
        let geo = cx
            .world
            .arena
            .get_by_id(layer)
            .unwrap()
            .ext::<Geometry>()
            .unwrap();
        assert_eq!(
            geo.attribute(Domain::Primitive, "notes"),
            Some(&AttributeData::Text(vec![
                "a".into(),
                "b".into(),
                "b".into()
            ]))
        );
        assert_replays(&cx.world.arena, layer);
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(saved(&cx.world.arena) == before);
    });
}

#[test]
fn all_seven_modes_drag_and_cancel_without_a_history_entry() {
    with_lines(|paint, cx, layer| {
        let before = saved(&cx.world.arena);
        let cursor = cx.history.cursor();
        for mode in Mode::ALL {
            paint.start_transform_in(cx, mode, false);
            let session = paint.transform.as_ref().unwrap();
            assert_eq!(session.vector.as_ref().unwrap().picked, [0, 1]);
            let start = session.center;
            paint.gesture = Some(Gesture::Transform {
                handle: Handle::Move,
                free: session.free,
                pivot: session.pivot,
                pivot_at: session.pivot_at,
                start,
                quad: session.quad(),
                center: session.center,
                scale: session.scale,
                angle: session.angle,
                grab: session.pivot_point(),
                points: vec![],
            });
            paint.transform_drag([start[0] + 10., start[1] + 5.], egui::Modifiers::NONE);
            paint.transform_preview(cx);
            assert_eq!(paint.transform.as_ref().unwrap().bare, Some(false));
            assert!(
                doc::raster(&cx.world.arena, layer)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .iter()
                    .all(|&v| v == 0)
            );
            paint.gesture = None;
            paint.transform_preview(cx);
            assert!(paint.transform.as_ref().unwrap().bare.is_none());
            assert!(saved(&cx.world.arena) != before);
            paint.finish_transform(cx, false);
            assert!(saved(&cx.world.arena) == before);
            assert_eq!(cx.history.cursor(), cursor);
        }
    });
}

#[test]
fn growing_left_keeps_other_paths_and_the_linked_mask_in_world_space() {
    with_lines(|paint, cx, layer| {
        let (mask, _) = doc::new_mask(&cx.world.arena, layer, |_, _| 1.).unwrap();
        assert!(SuePaint::apply(cx, mask));
        assert!(doc::mask_linked(&cx.world.arena, layer));
        let placed = doc::mask_offset(&cx.world.arena, layer);
        let before = saved(&cx.world.arena);
        paint.picked_lines = Some((layer, vec![0]));
        paint.start_transform_in(cx, Mode::ScaleRotate, false);
        paint.transform.as_mut().unwrap().center[0] -= 48.;
        paint.transform_preview(cx);
        paint.finish_transform(cx, true);
        let lines = vector::layer_lines(&cx.world.arena, layer);
        let [dx, dy] = picture::LayerStyle::of(cx.world.arena.get_by_id(layer).unwrap()).offset;
        assert!(dx < 0);
        assert!(doc::raster(&cx.world.arena, layer).unwrap().width() > 128);
        let world = |[x, y]: [f32; 2]| [x + dx as f32, y + dy as f32];
        close(world(lines[0].samples[0].at), [-28., 20.]);
        close(world(lines[1].samples[0].at), [12., 60.]);
        assert_eq!(doc::mask_offset(&cx.world.arena, layer), placed);
        assert_replays(&cx.world.arena, layer);
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(saved(&cx.world.arena) == before);
    });
}

#[test]
fn unsupported_or_stale_edits_never_flatten_or_commit_a_preview() {
    with_lines(|paint, cx, layer| {
        let before = saved(&cx.world.arena);
        let cursor = cx.history.cursor();
        paint.start_transform_in(cx, Mode::ScaleRotate, true);
        assert!(paint.transform.is_none());
        let other = doc::layers(&cx.world.arena, paint.picture().unwrap())
            .into_iter()
            .find(|info| info.id != layer)
            .unwrap();
        paint.doc_mut().unwrap().picked.push(other.id);
        paint.start_transform_in(cx, Mode::ScaleRotate, false);
        assert!(paint.transform.is_none());
        paint.doc_mut().unwrap().picked.clear();
        paint.doc_mut().unwrap().selection = Some(Selection::new(128, 96));
        paint.start_transform_in(cx, Mode::Free, false);
        assert!(paint.transform.is_none());
        paint.picked_lines = Some((layer, vec![0]));
        paint.start_transform_in(cx, Mode::Free, false);
        paint.transform.as_mut().unwrap().corners.swap(0, 1);
        paint.transform_preview(cx);
        paint.finish_transform(cx, true);
        assert!(saved(&cx.world.arena) == before);
        paint.start_transform_in(cx, Mode::ScaleRotate, false);
        paint.transform.as_mut().unwrap().center[0] += 10.;
        paint.transform_preview(cx);
        let _ = cx.world.arena.get_by_id_mut(layer).unwrap();
        paint.finish_transform(cx, true);
        assert!(saved(&cx.world.arena) == before);
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn one_step_flip_does_not_duplicate_and_a_reset_does_not_commit() {
    with_lines(|paint, cx, layer| {
        let before = saved(&cx.world.arena);
        let cursor = cx.history.cursor();
        paint.picked_lines = Some((layer, vec![0]));
        paint.transform_prefs.keep_original = true;
        paint.run("edit.flip_h", cx);
        assert!(paint.transform.is_none());
        assert!(paint.transform_prefs.keep_original);
        let lines = vector::layer_lines(&cx.world.arena, layer);
        assert_eq!(lines.len(), 2);
        close(lines[0].samples[0].at, [40., 20.]);
        let brush = lines[0].engine.as_ref().unwrap().brush.as_ref().unwrap();
        assert_eq!(
            brush.preset.extra(sue_brush::paint::field::FLIP_Y),
            Some(&b"on"[..])
        );
        assert_replays(&cx.world.arena, layer);
        assert!(cx.history.undo(cx.world).unwrap());
        paint.transform_prefs.keep_original = false;
        paint.run("edit.transform.scale", cx);
        paint.transform.as_mut().unwrap().quarter_turn(true);
        paint.transform_preview(cx);
        paint.transform.as_mut().unwrap().reset();
        paint.transform_preview(cx);
        paint.finish_transform(cx, true);
        assert!(saved(&cx.world.arena) == before);
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn a_missing_brush_even_on_an_unpicked_line_blocks_replay() {
    with_lines(|paint, cx, layer| {
        let mut lines = vector::layer_lines(&cx.world.arena, layer);
        lines[0].engine.as_mut().unwrap().brush = None;
        assert!(SuePaint::apply(
            cx,
            SetExtension::set(layer, vector::to_geometry(&lines))
        ));
        let before = saved(&cx.world.arena);
        paint.picked_lines = Some((layer, vec![1]));
        paint.start_transform_in(cx, Mode::ScaleRotate, false);
        assert!(paint.transform.is_none());
        assert!(saved(&cx.world.arena) == before);
    });
}
