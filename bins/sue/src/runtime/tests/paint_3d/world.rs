//! Drive the actual inspector and canvas rather than constructing test scenes.
use super::*;
use sue_paint::three::{self, world};

// The desktop World action rail now has a lane of its own below the
// drawing. An optional member picker can occupy the row between them.
fn in_rail(view: egui::Rect, control: egui::Rect) -> bool {
    view.x_range().contains(control.center().x)
        && control.top() >= view.bottom() - 1.
        && control.center().y <= view.bottom() + 3. * control.height()
}

fn click(paint: &mut PaintDriver, name: &str) {
    let controls = step_named(paint, Vec::new());
    let canvas = paint
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .map(|r| r.rect);
    // A scrolled inspector may also advertise the action below its clip.
    // Prefer the stage control when it is present.
    let at = controls
        .iter()
        .filter(|(n, r)| n == name && (0.0..900.).contains(&r.center().y))
        .max_by_key(|(_, r)| canvas.is_some_and(|c| in_rail(c, *r) || c.contains(r.center())))
        .map(|(_, r)| *r)
        .or_else(|| paint.rect_of(name))
        .unwrap_or_else(|| {
            panic!(
                "missing {name}, controls: {:?}",
                controls.iter().map(|(n, _)| n).collect::<Vec<_>>()
            )
        });
    click_property_at(paint, at.center());
}

fn camera(paint: &PaintDriver) -> sue_core::EntityId {
    let arena = &paint.runtime.engine.world.arena;
    sue_model::picture::layers(arena, picture(paint))
        .into_iter()
        .find(|&id| world::is_world(arena, id))
        .unwrap()
}

fn drawing(paint: &PaintDriver) -> Vec<u8> {
    sue_paint::composite::flatten(
        &paint.runtime.engine.world.arena,
        picture(paint),
        Default::default(),
    )
    .unwrap()
    .bytes()
    .unwrap()
    .to_vec()
}

#[test]
fn world_space_new_plane_pen_return_and_flight_are_real_edits() {
    let mut paint = PaintDriver::new("world-space-pen");
    let blank = drawing(&paint);
    paint.command("layer.new.world");
    paint.settle(7);
    let world = camera(&paint);
    let pic = picture(&paint);
    click(&mut paint, "New plane");
    let plane = world::members(&paint.runtime.engine.world.arena, pic, world)[0];
    assert!(pixels(&paint, plane).iter().all(|&p| p == 0));
    let depth = paint.runtime.engine.history.depth();
    click(&mut paint, "Scene guide");
    click(&mut paint, "Scene guide");
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    let center = paint
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect
        .center();
    paint.drag(
        center - vec2(25., 30.),
        center + vec2(45., 8.),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    assert!(
        pixels(&paint, plane).iter().any(|&p| p != 0),
        "drawing on the plane"
    );
    click(&mut paint, "Back to World Space");
    let still = drawing(&paint);
    assert!(still != blank, "the camera shows the new ink");
    let source = pixels(&paint, plane);
    let expected = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let at = step_named(&mut paint, Vec::new())
        .into_iter()
        .find(|(name, _)| name == "Fly")
        .expect("camera toolbar")
        .1
        .center();
    paint.drag(at, at - vec2(0., 55.), egui::PointerButton::Primary);
    paint.settle(6);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let arena = &paint.runtime.engine.world.arena;
    assert!(three::View3D::of(arena.get_by_id(world).unwrap()).travel > 0.);
    assert!(drawing(&paint) != still);
    assert!(pixels(&paint, plane) == source);
    paint.command("edit.undo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == expected);
    assert!(drawing(&paint) == still);
}

#[test]
fn world_space_house_and_face_camera_are_reversible() {
    let mut paint = PaintDriver::new("world-house");
    paint.command("layer.new.world");
    paint.settle(8);
    let id = camera(&paint);
    let pic = picture(&paint);
    let blank = drawing(&paint);
    click(&mut paint, "Add 3D...");
    click(&mut paint, "House");
    let members = world::members(&paint.runtime.engine.world.arena, pic, id);
    assert_eq!(members.len(), 1);
    assert!(three::model_of(&paint.runtime.engine.world.arena, members[0]).is_some());
    assert!(drawing(&paint) != blank);
    let before = arena_bytes(&paint);
    click(&mut paint, "Face camera");
    assert!(world::facing(&paint.runtime.engine.world.arena, id));
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(world::members(&paint.runtime.engine.world.arena, pic, id).is_empty());
    assert!(drawing(&paint) == blank);
}

#[test]
fn world_space_pick_figure_wrist_and_release_from_the_inspector() {
    let mut d = PaintDriver::new("world-attachment");
    d.command("layer.new.world");
    d.settle(8);
    let world = camera(&d);
    let pic = picture(&d);
    click(&mut d, "Add 3D...");
    click(&mut d, "Drawing figure");
    let actor = world::members(&d.runtime.engine.world.arena, pic, world)[0];
    assert!(sue_paint::figure::of_layer(&d.runtime.engine.world.arena, actor).is_some());
    click(&mut d, "Add 3D...");
    click(&mut d, "Sphere");
    let prop = world::members(&d.runtime.engine.world.arena, pic, world)
        .into_iter()
        .find(|&id| id != actor)
        .unwrap();
    let start = arena_bytes(&d);
    let depth = d.runtime.engine.history.depth();
    let inspector = |d: &mut PaintDriver, name: &str| {
        control(d, name);
        d.settle(8);
        let at = control(d, name).center();
        click_property_at(d, at);
    };
    inspector(&mut d, "Set parent");
    inspector(&mut d, "Attach to");
    click(&mut d, "Left hand");
    assert_eq!(d.runtime.engine.history.depth(), depth);
    inspector(&mut d, "Snap to parent");
    let after = arena_bytes(&d);
    let expected = Some(world::Parent {
        member: actor,
        joint: Some(7),
    });
    assert_eq!(world::parent(&d.runtime.engine.world.arena, prop), expected);
    let pixels = drawing(&d);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    inspector(&mut d, "Edit parent");
    inspector(&mut d, "Clear parent");
    assert_eq!(world::parent(&d.runtime.engine.world.arena, prop), None);
    assert!(drawing(&d) == pixels);
    d.command("edit.undo");
    d.settle(3);
    assert!(arena_bytes(&d) == after);
    d.command("edit.undo");
    d.settle(3);
    assert!(arena_bytes(&d) == start);
}

fn stage_center(paint: &PaintDriver) -> egui::Pos2 {
    paint
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect
        .center()
}

fn arrange_plane(tag: &str) -> (PaintDriver, sue_core::EntityId, sue_core::EntityId) {
    let mut paint = PaintDriver::new(tag);
    paint.command("layer.new.world");
    paint.settle(7);
    let world = camera(&paint);
    click(&mut paint, "New plane");
    let plane = world::members(&paint.runtime.engine.world.arena, picture(&paint), world)[0];
    click(&mut paint, "Back to World Space");
    paint.settle(6);
    (paint, world, plane)
}

fn at(paint: &PaintDriver, member: sue_core::EntityId) -> three::Placement {
    three::Placement::of(paint.runtime.engine.world.arena.get_by_id(member).unwrap())
}

#[test]
fn world_space_pick_drag_turn_frame_and_restore_keep_the_source() {
    let (mut d, world, plane) = arrange_plane("stage-drag");
    let source = pixels(&d, plane);
    let start = at(&d, plane);
    let center = stage_center(&d);
    let before = arena_bytes(&d);
    let undo = d.runtime.engine.history.depth();
    d.drag(
        center,
        center + vec2(60., 22.),
        egui::PointerButton::Primary,
    );
    d.settle(5);
    let moved = at(&d, plane);
    assert!(
        moved.position[0] > start.position[0] && moved.position[1] < start.position[1],
        "{moved:?}"
    );
    assert_eq!(d.runtime.engine.history.depth(), undo + 1);
    d.command("edit.undo");
    d.settle(4);
    assert!(arena_bytes(&d) == before);
    click(&mut d, "Turn");
    d.drag(
        center,
        center + vec2(70., 20.),
        egui::PointerButton::Primary,
    );
    d.settle(5);
    let turned = at(&d, plane);
    assert!(turned.turn[0].abs() > 20.);
    let camera =
        |d: &PaintDriver| three::View3D::of(d.runtime.engine.world.arena.get_by_id(world).unwrap());
    let shot = camera(&d);
    click(&mut d, "Frame plane");
    d.settle(4);
    assert_ne!(camera(&d), shot);
    let controls = step_named(&mut d, Vec::new());
    let options: Vec<_> = controls
        .iter()
        .filter(|(n, _)| n == "Previous view")
        .collect();
    let before = d.runtime.engine.history.depth();
    click(&mut d, "Previous view");
    d.settle(4);
    assert_eq!(
        d.runtime.engine.history.depth(),
        before + 1,
        "Previous view targets: {options:?}"
    );
    assert_eq!(camera(&d), shot);
    assert_eq!(at(&d, plane), turned);
    assert!(pixels(&d, plane) == source);
}

#[test]
fn world_space_strip_follows_and_restores_a_turned_plane_without_moving_it() {
    let (mut d, world, plane) = arrange_plane("stage-facing");
    click(&mut d, "Turn");
    let center = stage_center(&d);
    d.drag(
        center,
        center + vec2(40., 12.),
        egui::PointerButton::Primary,
    );
    d.settle(4);
    let turned = at(&d, plane);
    assert!(turned.turn[0].abs() > 10.);
    let start = arena_bytes(&d);
    for (label, expected) in [("Follow camera", true), ("Original angle", false)] {
        let controls = step_named(&mut d, Vec::new());
        let viewport = d
            .ctx
            .read_response(egui::Id::unique("sue-paint-canvas"))
            .unwrap()
            .rect;
        if !controls
            .iter()
            .any(|(n, r)| n == label && in_rail(viewport, *r))
        {
            click(&mut d, "More");
            d.settle(5);
        }
        click(&mut d, label);
        d.settle(4);
        assert_eq!(
            world::faces_camera(&d.runtime.engine.world.arena, world, plane),
            expected
        );
        assert_eq!(at(&d, plane), turned);
    }
    for _ in 0..2 {
        d.command("edit.undo");
        d.settle(4);
    }
    assert!(arena_bytes(&d) == start);
}

#[test]
fn world_space_projected_ink_lands_on_the_translated_plane() {
    let (mut d, _, plane) = arrange_plane("stage-pen");
    let center = stage_center(&d);
    d.drag(
        center,
        center + vec2(110., 0.),
        egui::PointerButton::Primary,
    );
    d.settle(5);
    click(&mut d, "Draw here");
    d.settle(5);
    let undo = d.runtime.engine.history.depth();
    let center = stage_center(&d);
    let start = arena_bytes(&d);
    d.drag(
        center - vec2(20., 6.),
        center + vec2(20., 6.),
        egui::PointerButton::Primary,
    );
    d.settle(6);
    assert_eq!(d.runtime.engine.history.depth(), undo + 1);
    let tile = sue_paint::doc::raster(&d.runtime.engine.world.arena, plane).unwrap();
    let width = tile.width() as usize;
    let ink = tile
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, p)| p[3] > 0)
        .map(|(index, _)| index % width)
        .collect::<Vec<_>>();
    assert!(
        !ink.is_empty() && ink.iter().all(|&x| x + 25 < width / 2),
        "stroke landed at flat screen coordinates"
    );
    let after = arena_bytes(&d);
    d.command("edit.undo");
    d.settle(5);
    assert!(arena_bytes(&d) == start);
    d.command("edit.redo");
    d.settle(5);
    assert!(arena_bytes(&d) == after);
    click(&mut d, "Flat view");
    click(&mut d, "Back to World Space");
    assert!(arena_bytes(&d) == after);
}

#[test]
fn world_space_key_layer_and_drag_at_a_later_frame_are_separate_from_camera_keys() {
    use sue_core::Time;
    use sue_paint::anim::{self, motion};
    let (mut d, world, plane) = arrange_plane("stage-key");
    d.command("anim.timeline.new");
    d.settle(3);
    crate::runtime::tests::paint_anim::press(&mut d, egui::Key::Enter);
    d.settle(6);
    let pic = picture(&d);
    let rate = anim::timeline(&d.runtime.engine.world.arena, pic)
        .unwrap()
        .rate;
    click(&mut d, "Key layer");
    d.settle(4);
    let original = at(&d, plane);
    let sample = |d: &PaintDriver, i| {
        motion::placement_at(
            &d.runtime.engine.world.arena,
            plane,
            Time::from_frames(i, rate),
        )
        .expect("world placement")
    };
    assert_eq!(sample(&d, 0), original);
    for _ in 0..8 {
        d.command("anim.next");
    }
    d.settle(4);
    let center = stage_center(&d);
    let depth = d.runtime.engine.history.depth();
    d.drag(center, center + vec2(50., 0.), egui::PointerButton::Primary);
    d.settle(5);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert_eq!(at(&d, plane), original);
    let last = sample(&d, 8).position[0];
    let mid = sample(&d, 4).position[0];
    assert!(
        mid > 0. && mid < last,
        "keyed translation at frames 5 and 9 was {mid} and {last}"
    );
    assert_eq!(sample(&d, 0), original);
    assert!(motion::camera_at(&d.runtime.engine.world.arena, world, Time::ZERO).is_none());
    d.command("edit.undo");
    d.settle(4);
    assert_eq!(sample(&d, 8), original);
}

#[test]
fn world_space_find_a_plane_by_name_without_changing_the_document() {
    let (mut d, _, _) = arrange_plane("browse-world-layers");
    click(&mut d, "Add 3D...");
    click(&mut d, "House");
    let start = arena_bytes(&d);
    let depth = d.runtime.engine.history.depth();
    let inspector = |d: &mut PaintDriver, name: &str| {
        control(d, name);
        d.settle(9);
        let at = control(d, name).center();
        click_property_at(d, at);
    };
    inspector(&mut d, "Find a layer");
    inspector(&mut d, "Layer or parent name");
    d.step(vec![egui::Event::Text("PLANE draw".into())]);
    d.settle(5);
    crate::runtime::tests::paint_anim::press(&mut d, egui::Key::Enter);
    d.settle(7);
    assert!(
        step_named(&mut d, Vec::new())
            .iter()
            .any(|(label, _)| label == "Draw here"),
        "Typed search must select the sole plane"
    );
    assert_eq!(d.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&d) == start);
}

#[test]
fn world_space_remember_and_cut_to_a_view_from_the_inspector() {
    use sue_core::Time;
    use sue_paint::anim::{self, motion};
    let (mut d, camera, plane) = arrange_plane("shot-inspector");
    let button = |d: &mut PaintDriver, label: &str| {
        control(d, label);
        d.settle(8);
        let at = control(d, label).center();
        click_property_at(d, at);
    };
    d.command("anim.timeline.new");
    d.settle(3);
    crate::runtime::tests::paint_anim::press(&mut d, egui::Key::Enter);
    d.settle(6);
    let rate = anim::timeline(&d.runtime.engine.world.arena, picture(&d))
        .unwrap()
        .rate;
    let travel = |d: &PaintDriver, frame| {
        motion::camera_at(
            &d.runtime.engine.world.arena,
            camera,
            Time::from_frames(frame, rate),
        )
        .unwrap()
        .travel
    };
    button(&mut d, "Camera shots");
    button(&mut d, "Save view");
    let saved = world::shots::list(&d.runtime.engine.world.arena, camera).unwrap();
    assert_eq!(saved[0].name, "Shot 1");
    click(&mut d, "Fly");
    d.settle(4);
    let from = stage_center(&d);
    d.drag(from, from - vec2(0., 53.), egui::PointerButton::Primary);
    d.settle(6);
    button(&mut d, "Key Camera");
    let moved = travel(&d, 0);
    assert!(moved > 0.);
    for _ in 0..7 {
        d.command("anim.next");
    }
    d.settle(4);
    let depth = d.runtime.engine.history.depth();
    let before = arena_bytes(&d);
    button(&mut d, "Cut here");
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert_eq!(travel(&d, 6), moved);
    assert_eq!(travel(&d, 7), 0.);
    assert!(!motion::placement_keyed(
        &d.runtime.engine.world.arena,
        plane
    ));
    d.command("edit.undo");
    d.settle(4);
    assert!(arena_bytes(&d) == before);
}

#[test]
fn world_space_camera_mode_keys_travel_and_leaves_the_plane_alone() {
    use sue_core::Time;
    use sue_paint::anim::{self, motion};
    let (mut d, camera, plane) = arrange_plane("stage-camera-track");
    d.command("anim.timeline.new");
    d.settle(3);
    crate::runtime::tests::paint_anim::press(&mut d, egui::Key::Enter);
    d.settle(6);
    let rate = anim::timeline(&d.runtime.engine.world.arena, picture(&d))
        .unwrap()
        .rate;
    let travel = |d: &PaintDriver, i| {
        motion::camera_at(
            &d.runtime.engine.world.arena,
            camera,
            Time::from_frames(i, rate),
        )
        .expect("keyed camera")
        .travel
    };
    click(&mut d, "Fly");
    d.settle(4);
    let viewport = d
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect;
    let keys = step_named(&mut d, Vec::new());
    let key = keys
        .iter()
        .find(|(name, rect)| name == "Key Camera" && in_rail(viewport, *rect))
        .expect("the camera key is reachable on the shot");
    click_property_at(&mut d, key.1.center());
    d.settle(4);
    let initial = travel(&d, 0);
    for _ in 0..8 {
        d.command("anim.next");
    }
    d.settle(4);
    let from = stage_center(&d);
    let depth = d.runtime.engine.history.depth();
    d.drag(from, from - vec2(0., 50.), egui::PointerButton::Primary);
    d.settle(5);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert_eq!(travel(&d, 0), initial);
    assert!(initial < travel(&d, 4) && travel(&d, 4) < travel(&d, 8));
    assert!(!motion::placement_keyed(
        &d.runtime.engine.world.arena,
        plane
    ));
    d.command("edit.undo");
    d.settle(5);
    assert_eq!(travel(&d, 8), initial);
    click(&mut d, "Move");
    d.settle(3);
    assert!(
        step_named(&mut d, Vec::new())
            .iter()
            .any(|(name, rect)| name == "Key layer" && in_rail(viewport, *rect))
    );
}

#[test]
fn duplicate_cel_from_the_world_camera_keeps_the_plane_and_redirects_ink() {
    let (mut d, camera, first) = arrange_plane("duplicate-world-cel");
    let pic = picture(&d);
    click(&mut d, "Draw here");
    d.settle(4);
    click(&mut d, "Animate plane");
    d.settle(7);
    let folder = world::member(&d.runtime.engine.world.arena, first);
    let stroke = |d: &mut PaintDriver, y| {
        let p = stage_center(d) + vec2(0., y);
        d.drag(
            p - vec2(28., 0.),
            p + vec2(28., 0.),
            egui::PointerButton::Primary,
        );
        d.settle(6);
    };
    stroke(&mut d, -24.);
    let original = pixels(&d, first);
    assert!(original.iter().any(|&v| v != 0));
    d.command("layer.world.return");
    d.settle(5);
    let before = d.runtime.engine.history.depth();
    d.command("anim.cel.duplicate");
    d.settle(6);
    assert_eq!(d.runtime.engine.history.depth(), before + 1);
    let arena = &d.runtime.engine.world.arena;
    assert_eq!(world::members(arena, pic, camera), [folder]);
    assert_eq!(world::cels::held(arena, pic, folder, 0), Some(first));
    let copy = world::cels::held(arena, pic, folder, 1).unwrap();
    assert_ne!(copy, first);
    assert!(pixels(&d, copy) == original);
    stroke(&mut d, 24.);
    assert!(pixels(&d, first) == original);
    assert!(pixels(&d, copy) != original);
}

#[test]
fn world_space_animate_plane_strokes_and_track_keys_follow_the_current_exposure() {
    use sue_paint::anim::{self, motion};
    let (mut d, camera, first) = arrange_plane("cel-draw");
    let pic = picture(&d);
    let initial = arena_bytes(&d);
    click(&mut d, "Draw here");
    d.settle(4);
    click(&mut d, "Animate plane");
    d.settle(7);
    let folder = world::member(&d.runtime.engine.world.arena, first);
    assert_ne!(folder, first);
    assert!(anim::is_animation_folder(
        &d.runtime.engine.world.arena,
        folder
    ));
    assert_eq!(
        world::members(&d.runtime.engine.world.arena, pic, camera),
        [folder]
    );
    d.command("edit.undo");
    d.settle(5);
    assert!(arena_bytes(&d) == initial);
    d.command("edit.redo");
    d.settle(6);
    d.command("layer.world.return");
    d.settle(4);
    click(&mut d, "Draw here");
    d.settle(5);
    let mark = |d: &mut PaintDriver, off| {
        let p = stage_center(d) + vec2(0., off);
        d.drag(
            p - vec2(20., 0.),
            p + vec2(20., 0.),
            egui::PointerButton::Primary,
        );
        d.settle(6);
    };
    mark(&mut d, -18.);
    let first_ink = pixels(&d, first);
    assert!(first_ink.iter().any(|&p| p != 0));
    for _ in 0..8 {
        d.command("anim.next");
    }
    d.settle(4);
    d.command("anim.cel.new");
    d.settle(6);
    let held = |d: &PaintDriver, frame| {
        world::cels::held(&d.runtime.engine.world.arena, pic, folder, frame).unwrap()
    };
    let second = held(&d, 8);
    assert_ne!(second, first);
    assert_eq!(held(&d, 7), first);
    let empty = pixels(&d, second);
    mark(&mut d, 18.);
    assert!(pixels(&d, first) == first_ink);
    let second_ink = pixels(&d, second);
    assert!(second_ink != empty);
    d.command("anim.prev");
    d.settle(6);
    mark(&mut d, 0.);
    assert!(pixels(&d, first) != first_ink);
    assert!(pixels(&d, second) == second_ink);
    d.command("anim.next");
    d.settle(6);
    click(&mut d, "Key layer");
    d.settle(5);
    let arena = &d.runtime.engine.world.arena;
    assert!(motion::placement_keyed(arena, folder));
    assert!(!motion::placement_keyed(arena, second));
    assert_eq!(
        anim::timeline(arena, pic)
            .unwrap()
            .tracks
            .iter()
            .filter(|t| anim::track_folder(t) == Some(folder))
            .count(),
        1
    );

    // The still canvas shows cel one even while the playhead is parked at nine.
    let parked = pixels(&d, first);
    d.command("anim.timeline.enable");
    d.settle(5);
    mark(&mut d, -35.);
    let still = pixels(&d, first);
    assert!(parked != still);
    assert!(pixels(&d, second) == second_ink);
    d.command("anim.timeline.enable");
    d.settle(5);
    mark(&mut d, 35.);
    assert!(pixels(&d, first) == still);
    assert!(pixels(&d, second) != second_ink);
}
