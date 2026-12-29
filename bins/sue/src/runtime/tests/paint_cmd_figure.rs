//! Sue Paint: every command of the Figure group (the 3D drawing figure's
//! poses, scanners and Register pose as material), run on a canvas, each
//! edit undone and redone.

use super::*;

/// The whole arena as bytes: entities, ids, components, properties and
/// relations, so two states compare exactly.
fn arena_bytes(paint: &PaintDriver) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    paint.runtime.engine.world.arena.encode(&mut out);
    out.into_bytes()
}

/// The picture of the canvas Sue Paint has open.
fn picture(paint: &PaintDriver) -> sue_core::EntityId {
    paint
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.focus())
        .expect("a canvas is open")
}

/// Runs `command` and lets the frames after it draw.
fn run(paint: &mut PaintDriver, command: &str) {
    paint.command(command);
    paint.settle(3);
}

/// Runs `command`, which must change the document as one undo step;
/// then undoes it and finds the arena as before, ids included, and
/// redoes it and finds the arena as after.
fn undo_pair(paint: &mut PaintDriver, command: &str) {
    let before = arena_bytes(paint);
    let depth = paint.runtime.engine.history.depth();
    run(paint, command);
    let after = arena_bytes(paint);
    assert_ne!(after, before, "{command} changed nothing");
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth + 1,
        "{command} is one undo step"
    );
    run(paint, "edit.undo");
    assert!(arena_bytes(paint) == before, "{command}: undo");
    run(paint, "edit.redo");
    assert!(arena_bytes(paint) == after, "{command}: redo");
}

/// Runs `command`, which must leave the document and its history alone
/// and ask for no file.
fn keeps_the_document(paint: &mut PaintDriver, command: &str) {
    let before = arena_bytes(paint);
    let depth = paint.runtime.engine.history.depth();
    run(paint, command);
    assert!(arena_bytes(paint) == before, "{command} changed the arena");
    assert_eq!(paint.runtime.engine.history.depth(), depth, "{command}");
    assert!(
        paint.runtime.pending_pick().is_none(),
        "{command} asked for a file"
    );
}

/// Runs `command`, which must be off: it leaves the document, its
/// history and the status bar alone and asks for no file. (A command
/// that was on but found no figure to pose would say so in the status
/// bar.)
fn does_nothing(paint: &mut PaintDriver, command: &str) {
    const MARK: &str = "before the command";
    paint.runtime.shell.notify(MARK, false);
    keeps_the_document(paint, command);
    assert_eq!(
        paint.runtime.shell.message(),
        Some((MARK, false)),
        "{command} is off and quiet"
    );
}

/// Adds a 3D layer of `new`'s kind, which becomes the current layer.
fn new_figure(
    paint: &mut PaintDriver,
    new: &str,
    kind: sue_paint::figure::Kind,
) -> sue_core::EntityId {
    let layers = sue_paint::doc::layers(&paint.runtime.engine.world.arena, picture(paint));
    run(paint, new);
    let arena = &paint.runtime.engine.world.arena;
    let all = sue_paint::doc::layers(arena, picture(paint));
    assert_eq!(all.len(), layers.len() + 1, "{new}");
    all.iter()
        .find(|info| {
            !layers.iter().any(|old| old.id == info.id)
                && sue_paint::figure::of_layer(arena, info.id)
                    .and_then(|model| arena.get_by_id(model).ok())
                    .is_some_and(|model| sue_paint::figure::Body::of(model).kind == kind)
        })
        .unwrap_or_else(|| panic!("{new} did not make a {kind:?}"))
        .id
}

/// The six light commands operate on the selected 3D layer, independent
/// of the figure's pose and the camera.
fn light_commands(paint: &mut PaintDriver, layer: sue_core::EntityId) {
    use sue_core::Time;
    use sue_paint::{
        anim::{
            self,
            motion::{self, Ease, light},
        },
        three::View3D,
    };

    paint.new_timeline();
    let arena = &paint.runtime.engine.world.arena;
    let rate = anim::timeline(arena, picture(paint)).unwrap().rate;
    let next = Time::from_frames(1, rate);
    let still = View3D::of(arena.get_by_id(layer).unwrap());
    let pose = motion::figure::current(arena, layer, Time::ZERO).unwrap();
    let ease = |paint: &PaintDriver, time| {
        let entity = paint.runtime.engine.world.arena.get_by_id(layer).unwrap();
        light::ease_at(entity, time)
    };
    does_nothing(paint, "figure.light.reset");
    undo_pair(paint, "figure.light.key");
    let first = motion::copy_keys(&paint.runtime.engine.world.arena, layer, rate, 0, 1);
    assert_eq!(first.len(), light::CHANNELS.len());
    for name in light::CHANNELS {
        assert!(first.iter().any(|key| key.channel == name), "{name}");
    }
    assert_eq!(ease(paint, Time::ZERO), Some(Ease::Smooth));

    // Set different fog on the next frame so Reset must restore the
    // stored light, keeping this frame's key and its outgoing mode.
    let hazy = View3D { fog: 0.5, ..still };
    assert_ne!(still, hazy);
    let engine = &mut paint.runtime.engine;
    let edit = light::key(&engine.world.arena, layer, next, &hazy, Ease::Smooth).unwrap();
    engine
        .history
        .apply(&mut engine.world, sue_wm::ArenaEdit(edit))
        .unwrap();
    run(paint, "anim.next");
    assert_eq!(
        light::view_at(&paint.runtime.engine.world.arena, layer, next),
        Some(hazy)
    );
    for (command, mode) in [
        ("figure.light.linear", Ease::Linear),
        ("figure.light.smooth", Ease::Smooth),
        ("figure.light.hold", Ease::Hold),
    ] {
        undo_pair(paint, command);
        assert_eq!(ease(paint, next), Some(mode));
        assert_eq!(ease(paint, Time::ZERO), Some(Ease::Smooth));
    }
    undo_pair(paint, "figure.light.reset");
    assert_eq!(
        light::view_at(&paint.runtime.engine.world.arena, layer, next),
        Some(still)
    );
    assert_eq!(ease(paint, next), Some(Ease::Hold));
    undo_pair(paint, "figure.light.remove");
    does_nothing(paint, "figure.light.remove");
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(motion::key_times(arena, layer), [Time::ZERO]);
    assert_eq!(ease(paint, Time::ZERO), Some(Ease::Smooth));
    assert_eq!(motion::camera_at(arena, layer, next), None);
    assert_eq!(motion::figure::current(arena, layer, next), Some(pose));
    assert_eq!(View3D::of(arena.get_by_id(layer).unwrap()), still);
}

/// The file picker the last command asked for: what it is for.
fn take_pick(paint: &mut PaintDriver) -> Option<String> {
    paint.runtime.pending_pick.take().map(|pick| pick.purpose)
}

#[test]
fn sue_paint_runs_every_figure_command() {
    let mut paint = PaintDriver::new("paint-cmd-figure");
    // The group, as the registry has it; each name is run below.
    let group: Vec<&str> = sue_paint::registry()
        .iter()
        .filter(|command| command.group == "figure")
        .map(|command| command.name)
        .collect();
    assert_eq!(
        group,
        [
            "figure.key",
            "figure.key.previous",
            "figure.key.next",
            "figure.key.smooth",
            "figure.key.linear",
            "figure.key.hold",
            "figure.key.remove",
            "figure.light.key",
            "figure.light.reset",
            "figure.light.remove",
            "figure.light.smooth",
            "figure.light.linear",
            "figure.light.hold",
            "figure.register_pose",
            "figure.pose_scanner",
            "figure.hand_scanner",
            "figure.hand_scanner_camera",
            "figure.flip",
            "figure.reset",
            "figure.reset_part",
            "figure.pin",
            "figure.model.",
            "figure.preset.",
            "figure.object.ground",
            "figure.object.reset_position",
            "figure.object.reset_angle",
            "figure.object.reset_scale",
            "figure.object.angle.",
            "figure.body.initialize",
            "figure.body.register",
            "figure.slider.",
            "figure.camera.ruler",
            "figure.lines_tones",
            "figure.scene.camera",
            "figure.scene.light",
            "figure.scene.snapshot",
            "figure.views",
            "figure.library",
            "figure.motion",
        ]
    );

    // On the new canvas's raster layer there is no figure to pose: every
    // command of the group is off and does nothing.
    for command in [
        "figure.key",
        "figure.key.previous",
        "figure.key.next",
        "figure.key.smooth",
        "figure.key.linear",
        "figure.key.hold",
        "figure.key.remove",
        "figure.light.key",
        "figure.light.reset",
        "figure.light.remove",
        "figure.light.smooth",
        "figure.light.linear",
        "figure.light.hold",
        "figure.register_pose",
        "figure.pose_scanner",
        "figure.hand_scanner",
        "figure.hand_scanner_camera",
        "figure.flip",
        "figure.reset",
        "figure.preset.1",
        "figure.object.ground",
        "figure.object.reset_position",
        "figure.object.reset_angle",
        "figure.object.reset_scale",
        "figure.object.angle.1",
        "figure.body.initialize",
        "figure.body.register",
        "figure.camera.ruler",
        "figure.lines_tones",
        "figure.scene.camera",
        "figure.scene.light",
        "figure.scene.snapshot",
        "figure.views",
        "figure.library",
        "figure.motion",
    ] {
        does_nothing(&mut paint, command);
    }

    // A drawing figure: each pose is one step, undone and redone exactly.
    let layer = new_figure(
        &mut paint,
        "layer.new.figure",
        sue_paint::figure::Kind::Body,
    );
    undo_pair(&mut paint, "figure.preset.2");
    undo_pair(&mut paint, "figure.flip");
    undo_pair(&mut paint, "figure.reset");
    for index in 1..sue_paint::figure::PRESETS.len() {
        undo_pair(&mut paint, &format!("figure.preset.{index}"));
    }
    // A preset the figure does not have, or no number, leaves it.
    let past = sue_paint::figure::PRESETS.len();
    does_nothing(&mut paint, &format!("figure.preset.{past}"));
    does_nothing(&mut paint, "figure.preset.x");

    // The Pose Scanner asks for a photo of a figure; the Hand Scanner is
    // for hands only.
    does_nothing(&mut paint, "figure.hand_scanner");
    run(&mut paint, "figure.motion");
    assert_eq!(take_pick(&mut paint).as_deref(), Some("figure-bvh"));
    run(&mut paint, "figure.pose_scanner");
    assert_eq!(take_pick(&mut paint).as_deref(), Some("pose-scanner"));

    // Register pose as material keeps the pose as a file in the materials
    // folder and leaves the document and its history alone.
    let materials = paint.root.join("materials-here");
    let _ = paint.runtime.engine.world.rice.set(
        "sue_paint.materials_dir",
        sue_rice::RiceValue::Text(materials.display().to_string()),
    );
    keeps_the_document(&mut paint, "figure.register_pose");
    let kept = materials.join("poses").join("Figure pose 1.pose");
    let text = std::fs::read_to_string(&kept).expect("the pose is kept");
    assert!(text.starts_with("body\n"), "{text}");

    // The object's angles, resets and Put on the ground: each one step.
    for index in 1..sue_paint::three::ANGLES.len() {
        undo_pair(&mut paint, &format!("figure.object.angle.{index}"));
    }
    does_nothing(&mut paint, "figure.object.angle.99");
    let model = |paint: &PaintDriver| {
        let arena = &paint.runtime.engine.world.arena;
        arena
            .get_by_id(sue_paint::figure::of_layer(arena, layer).unwrap())
            .unwrap()
            .clone()
    };
    let placed = |paint: &PaintDriver| sue_paint::three::Placement::of(&model(paint));
    let low =
        |paint: &PaintDriver| sue_paint::three::lowest(&model(paint), &placed(paint)).unwrap();
    // Lying face down reaches below the ground; Put on the ground lifts
    // it, and a second time finds nothing to do.
    assert!(low(&paint) < -0.1, "lying down, below the ground");
    undo_pair(&mut paint, "figure.object.ground");
    assert!(low(&paint).abs() < 1e-3, "on the ground: {}", low(&paint));
    keeps_the_document(&mut paint, "figure.object.ground");
    undo_pair(&mut paint, "figure.object.reset_angle");
    assert_eq!(placed(&paint).turn, [0.0; 3]);
    undo_pair(&mut paint, "figure.object.reset_position");
    assert_eq!(placed(&paint).position, [0.0; 3]);
    keeps_the_document(&mut paint, "figure.object.reset_scale");

    // A body shape kept as a material comes back onto the figure; a body
    // as made has nothing to initialize.
    keeps_the_document(&mut paint, "figure.body.initialize");
    keeps_the_document(&mut paint, "figure.body.register");
    let shape = materials.join("bodies").join("Body shape 1.body");
    let text = std::fs::read_to_string(&shape).expect("the body shape is kept");
    assert!(text.contains("build=male"), "{text}");
    std::fs::write(&shape, text.replace("build=male", "build=female")).unwrap();
    undo_pair(&mut paint, "edit.material.paste");
    let body = sue_paint::figure::Body::of(&model(&paint));
    assert_eq!(body.build, sue_paint::figure::Build::Female);
    undo_pair(&mut paint, "figure.body.initialize");

    // A 3D hand: its own presets, and the Hand Scanner but not the Pose
    // Scanner.
    new_figure(&mut paint, "layer.new.hand", sue_paint::figure::Kind::Hand);
    for index in 1..sue_paint::figure::HAND_PRESETS.len() {
        undo_pair(&mut paint, &format!("figure.preset.{index}"));
    }
    undo_pair(&mut paint, "figure.reset");
    does_nothing(&mut paint, "figure.pose_scanner");
    run(&mut paint, "figure.hand_scanner");
    assert_eq!(take_pick(&mut paint).as_deref(), Some("hand-scanner"));

    // A 3D head: posed by its presets, and no scanner of its own.
    let head = new_figure(&mut paint, "layer.new.head", sue_paint::figure::Kind::Head);
    for index in 1..sue_paint::figure::HEAD_PRESETS.len() {
        undo_pair(&mut paint, &format!("figure.preset.{index}"));
    }
    undo_pair(&mut paint, "figure.reset");
    let past = sue_paint::figure::HEAD_PRESETS.len();
    does_nothing(&mut paint, &format!("figure.preset.{past}"));
    does_nothing(&mut paint, "figure.pose_scanner");
    does_nothing(&mut paint, "figure.hand_scanner");

    light_commands(&mut paint, head);

    let _ = std::fs::remove_dir_all(&paint.root);
}
