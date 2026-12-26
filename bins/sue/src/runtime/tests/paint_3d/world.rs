//! Drive the actual inspector and canvas rather than constructing test scenes.
use super::*;
use sue_paint::three::{self, world};

fn click(paint: &mut PaintDriver, name: &str) {
    let controls = step_named(paint, Vec::new());
    let at = controls
        .iter()
        .find(|(n, _)| n == name)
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
