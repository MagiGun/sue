//! The Node Compositor worked with the pointer in its real window.

use super::*;
use sue_core::ReversibleTransaction;
use sue_paint::nodes::{self, Kind, Nodes, Pass};
use sue_paint::three::{Placement, world};
use sue_paint::{doc, node_socket};

const CANVAS: u64 = 1;
const OUTPUT: u64 = 2;

fn graph(paint: &PaintDriver) -> Nodes<'_> {
    Nodes::of(&paint.runtime.engine.world.arena, open_picture(paint))
}

fn key_of(paint: &PaintDriver, kind: Kind) -> u64 {
    let nodes = graph(paint);
    let mut all = nodes.graph().nodes();
    let found = all.find(|(_, node)| Kind::of(node) == Some(kind));
    found.unwrap_or_else(|| panic!("a {kind:?}")).0
}

fn wires(paint: &PaintDriver) -> Vec<(u64, u64, String)> {
    let mut all: Vec<_> = graph(paint)
        .graph()
        .links()
        .map(|link| (link.from, link.to, link.input.clone()))
        .collect();
    all.sort();
    all
}

fn socket(paint: &PaintDriver, node: u64, input: Option<usize>) -> Pos2 {
    node_socket(&paint.ctx, node, input).unwrap_or_else(|| panic!("{node} {input:?}"))
}

/// Between the title of a node and its buttons.
fn title(paint: &PaintDriver, node: u64) -> Pos2 {
    match node_socket(&paint.ctx, node, None) {
        Some(output) => output - vec2(80.0, 0.0),
        None => socket(paint, node, Some(0)) + vec2(50.0, 0.0),
    }
}

/// Adds a node with the menu of the button.
fn add(paint: &mut PaintDriver, kind: Kind) -> u64 {
    add_named(paint, &kind.label());
    key_of(paint, kind)
}

fn add_named(paint: &mut PaintDriver, name: &str) {
    paint.click_text("Add Node");
    let button = paint.rect_of("Add Node").unwrap();
    let row = paint.texts.iter().filter(|(text, rect)| {
        text == name && rect.top() > button.bottom() && rect.left() < button.right() + 60.0
    });
    let row = row.map(|(_, rect)| rect.center()).next();
    let row = row.unwrap_or_else(|| panic!("{name}: {:?}", paint.texts));
    click_at(paint, row);
    paint.settle(4);
}

fn open(tag: &str) -> PaintDriver {
    let mut paint = PaintDriver::new(tag);
    line_on_canvas(&mut paint, 0.0);
    paint.command("anim.nodes");
    paint.settle(8);
    assert!(node_socket(&paint.ctx, OUTPUT, Some(0)).is_some());
    paint
}

/// What an export of the canvas is.
fn exported(paint: &PaintDriver) -> Vec<u8> {
    let options = sue_paint::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    let arena = &paint.runtime.engine.world.arena;
    let tile = nodes::flatten(arena, open_picture(paint), options, None).unwrap();
    tile.bytes().unwrap().to_vec()
}

#[test]
fn sue_paint_node_compositor_adds_changes_and_deletes_nodes_with_undo() {
    let mut paint = PaintDriver::new("paint-nodes");
    line_on_canvas(&mut paint, 0.0);
    let before = arena_bytes(&paint);
    let plain = exported(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.nodes");
    paint.settle(8);
    assert!(arena_bytes(&paint) == before, "opening it changes nothing");
    assert_eq!(wires(&paint), [(CANVAS, OUTPUT, "image".to_owned())]);

    // A node that changes the picture goes in front of the Output.
    let blur = add(&mut paint, Kind::Blur);
    let through = [
        (CANVAS, blur, "image".to_owned()),
        (blur, OUTPUT, "image".to_owned()),
    ];
    assert_eq!(wires(&paint), through);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert!(exported(&paint) != plain, "exports are blurred");

    // The next one goes behind it, as it is picked.
    let glow = add(&mut paint, Kind::Glow);
    let longer = [
        (CANVAS, blur, "image".to_owned()),
        (blur, glow, "image".to_owned()),
        (glow, OUTPUT, "image".to_owned()),
    ];
    assert_eq!(wires(&paint), longer);
    paint.command("edit.undo");
    paint.settle(3);
    assert_eq!(wires(&paint), through);

    // Its slider is one undo step, however long the drag.
    let radius = &Kind::Blur.knobs()[0];
    let before_drag = graph(&paint).value(blur, radius, None);
    let name = paint.rect_of("Radius").expect("the slider");
    let from = Pos2::new(name.left() + 110.0, name.center().y);
    paint.drag(from, from + vec2(50.0, 0.0), egui::PointerButton::Primary);
    let after = graph(&paint).value(blur, radius, None);
    assert!(after > before_drag + 20.0, "{before_drag} {after}");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 2);
    paint.command("edit.undo");
    paint.settle(3);
    assert_eq!(graph(&paint).value(blur, radius, None), before_drag);

    // A drag on the title moves it, one step again.
    let at = graph(&paint).graph().node(blur).unwrap().position;
    let from = title(&paint, blur);
    paint.drag(from, from + vec2(0.0, 60.0), egui::PointerButton::Primary);
    let to = graph(&paint).graph().node(blur).unwrap().position;
    assert!(
        to[1] > at[1] + 50.0 && (to[0] - at[0]).abs() < 2.0,
        "{to:?}"
    );
    paint.command("edit.undo");
    paint.settle(3);

    // Delete takes the picked node away, not what is drawn.
    let here = title(&paint, blur);
    click_at(&mut paint, here);
    paint.step(vec![key(egui::Key::Delete, egui::Modifiers::NONE)]);
    paint.settle(4);
    assert_eq!(wires(&paint), [(CANVAS, OUTPUT, "image".to_owned())]);
    assert!(exported(&paint) == plain, "the drawing is still there");
    paint.command("edit.undo");
    paint.settle(3);
    assert_eq!(wires(&paint), through);

    // Off, every export is what it was.
    paint.click_text("Use in exports");
    assert!(!graph(&paint).on() && exported(&paint) == plain);
    paint.command("edit.undo");
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before, "all of it undone");
}

#[test]
fn sue_paint_node_compositor_wires_are_dragged_on_and_off() {
    let mut paint = open("paint-nodes-wires");
    let glow = add(&mut paint, Kind::Glow);
    let layer = add(&mut paint, Kind::Layer);
    let wire = |from: u64, to: u64| (from, to, "image".to_owned());
    assert_eq!(wires(&paint), [wire(CANVAS, glow), wire(glow, OUTPUT)]);

    let primary = egui::PointerButton::Primary;
    let pull = |paint: &mut PaintDriver, from: Pos2, to: Pos2| {
        paint.drag(from, to, primary);
        paint.settle(4);
    };
    // From an output onto an input that has a wire: the new one stays.
    let (from, to) = (socket(&paint, layer, None), socket(&paint, glow, Some(0)));
    pull(&mut paint, from, to);
    assert_eq!(wires(&paint), [wire(glow, OUTPUT), wire(layer, glow)]);
    // Off an input and into nothing: disconnected.
    let to = socket(&paint, glow, Some(0));
    pull(&mut paint, to, to + vec2(-40.0, -70.0));
    assert_eq!(wires(&paint), [wire(glow, OUTPUT)]);
    // From an input that is free to an output.
    let (from, to) = (socket(&paint, glow, Some(0)), socket(&paint, CANVAS, None));
    pull(&mut paint, from, to);
    assert_eq!(wires(&paint), [wire(CANVAS, glow), wire(glow, OUTPUT)]);
    // Off an input and into another one: moved in one step.
    let depth = paint.runtime.engine.history.depth();
    let merge = add(&mut paint, Kind::Merge);
    let (from, to) = (
        socket(&paint, glow, Some(0)),
        socket(&paint, merge, Some(0)),
    );
    pull(&mut paint, from, to);
    assert!(wires(&paint).contains(&(CANVAS, merge, "top".to_owned())));
    assert!(!wires(&paint).contains(&wire(CANVAS, glow)));
    assert_eq!(paint.runtime.engine.history.depth(), depth + 2);
    paint.command("edit.undo");
    paint.settle(4);
    assert!(wires(&paint).contains(&wire(CANVAS, glow)));
    // In a circle: refused, and nothing changes.
    let (from, to) = (socket(&paint, glow, None), socket(&paint, merge, Some(1)));
    pull(&mut paint, from, to);
    let known = wires(&paint);
    assert!(known.contains(&(glow, merge, "bottom".to_owned())));
    let (from, to) = (socket(&paint, merge, None), socket(&paint, glow, Some(0)));
    pull(&mut paint, from, to);
    assert_eq!(wires(&paint), known);
    let said = "This connection would run in a circle";
    assert!(paint.texts.iter().any(|(text, _)| text.contains(said)));

    // The wheel zooms at the pointer, over a node as well.
    let here = title(&paint, glow);
    let wide = |paint: &PaintDriver| (socket(paint, glow, None) - socket(paint, glow, Some(0))).x;
    let before = wide(&paint);
    paint.step(vec![
        egui::Event::PointerMoved(here),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 100.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    paint.settle(30);
    assert!(wide(&paint) > before * 1.3, "{before} {}", wide(&paint));
    let there = title(&paint, glow);
    assert!((there.y - here.y).abs() < 2.0, "{here} {there}");
}

#[test]
fn sue_paint_node_compositor_keys_and_saves_with_the_project() {
    let mut paint = PaintDriver::new("paint-nodes-saved");
    walk(&mut paint);
    paint.command("anim.nodes");
    paint.settle(8);
    let glow = add(&mut paint, Kind::Glow);
    let strength = &Kind::Glow.knobs()[0];
    let rate = timeline_of(&paint).rate;
    let start = sue_core::Time::ZERO;
    paint.command("anim.first");
    paint.settle(2);
    // The key button of the node, then a drag further on makes a key.
    let button = socket(&paint, glow, None);
    let name = paint.rect_of("Strength").expect("the slider");
    let scale = (button.x - name.left()) / 232.0;
    click_at(&mut paint, button - vec2(20.0 * scale, 0.0));
    paint.settle(3);
    assert_eq!(graph(&paint).keys(glow), [start]);
    for _ in 0..3 {
        paint.command("anim.next");
    }
    paint.settle(3);
    let name = paint.rect_of("Strength").unwrap();
    let from = Pos2::new(name.left() + 160.0 * scale, name.center().y);
    paint.drag(
        from,
        from - vec2(50.0 * scale, 0.0),
        egui::PointerButton::Primary,
    );
    let third = sue_core::Time::from_frames(3, rate);
    assert_eq!(graph(&paint).keys(glow), [start, third]);
    let last = graph(&paint).value(glow, strength, Some(third));
    assert!(last < 90.0, "{last}");
    let between = graph(&paint).value(glow, strength, Some(sue_core::Time::from_frames(1, rate)));
    assert!(last < between && between < 100.0, "{last} {between}");

    // It is all there in the file that is saved.
    let picture = open_picture(&paint);
    let mut saved = sue_core::SueFile::new();
    saved.set_arena(&paint.runtime.engine.world.arena);
    let loaded = sue_core::SueFile::from_bytes(&saved.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let there = Nodes::of(&loaded, picture);
    assert_eq!(there.graph(), graph(&paint).graph());
    assert_eq!(there.keys(glow), [start, third]);
    let options = sue_paint::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    for frame in [0, 2, 4] {
        let show = |arena| {
            let tile = nodes::flatten(arena, picture, options, Some(frame)).unwrap();
            tile.bytes().unwrap().to_vec()
        };
        let mine = show(&paint.runtime.engine.world.arena);
        assert!(show(&loaded) == mine, "frame {frame}");
    }
}

#[test]
fn sue_paint_node_compositor_mask_by_depth_and_a_layer_that_is_gone() {
    let mut paint = PaintDriver::new("paint-nodes-depth");
    let picture = open_picture(&paint);
    let arena = &mut paint.runtime.engine.world.arena;
    let (mut make, camera) = world::create(arena, picture, None).unwrap();
    make.apply(arena).unwrap();
    for back in [1.0, 6.0] {
        let (mut add, plane) = world::add_plane(arena, picture, camera).unwrap();
        add.apply(arena).unwrap();
        for value in doc::raster_mut(arena, plane).unwrap().bytes_mut().unwrap() {
            *value = 255;
        }
        let place = Placement {
            position: [0.0, 0.0, -back],
            turn: [0.0; 3],
            // The nearer one leaves some of the farther one to see.
            scale: if back > 2.0 { 1.0 } else { 0.3 },
        };
        let mut place = world::place(arena, camera, plane, &place).unwrap();
        place.apply(arena).unwrap();
    }
    paint.settle(2);
    paint.command("anim.nodes");
    paint.settle(8);

    let depth = add(&mut paint, Kind::World);
    let arena = &mut paint.runtime.engine.world.arena;
    let mut pass = Nodes::of(arena, picture).set_pass(depth, Pass::Depth);
    pass.apply(arena).unwrap();
    paint.settle(2);
    // It is picked, so the mask is made from it and spans what it shows.
    let mask = add(&mut paint, Kind::Mask);
    assert!(wires(&paint).contains(&(depth, mask, "image".to_owned())));
    let reach = |paint: &PaintDriver| {
        let nodes = graph(paint);
        [0, 1].map(|at| nodes.value(mask, &Kind::Mask.knobs()[at], None))
    };
    let [near, far] = reach(&paint);
    assert!(
        (near - 5.0).abs() < 0.02 && (far - 10.0).abs() < 0.02,
        "{near} {far}"
    );
    paint.command("edit.undo");
    paint.settle(3);
    assert!(graph(&paint).graph().node(mask).is_none(), "one step");

    // A layer that is deleted stays named in its node, and all works on.
    let layer = add(&mut paint, Kind::Layer);
    assert!(graph(&paint).problem(layer).is_none());
    let gone = graph(&paint).layer(layer).unwrap();
    let mut delete = doc::delete(gone);
    delete.apply(&mut paint.runtime.engine.world.arena).unwrap();
    paint.settle(4);
    let said = graph(&paint).problem(layer).expect("a problem").text();
    let shown = |paint: &PaintDriver| paint.texts.iter().any(|(text, _)| *text == said);
    assert!(shown(&paint), "{said}: {:?}", paint.texts);
    let _ = exported(&paint);
    delete
        .revert(&mut paint.runtime.engine.world.arena)
        .unwrap();
    paint.settle(4);
    assert!(!shown(&paint));
}

#[test]
fn sue_paint_node_compositor_shows_every_correction_and_rests() {
    let mut paint = open("paint-nodes-colors");
    let color = add(&mut paint, Kind::Color);
    let label = |paint: &PaintDriver| graph(paint).filter(color, None).label();
    let first = label(&paint);
    let mut depth = paint.runtime.engine.history.depth();
    for name in [
        "Brightness/Contrast",
        "Level Correction",
        "Tone Curve",
        "Color Balance",
        "Reverse Gradient",
        "Posterization",
        "Binarization",
        "Gradient Map",
        first.as_str(),
    ] {
        let now = label(&paint);
        paint.click_text(&now);
        paint.settle(6);
        let row = paint.texts.iter().rfind(|(text, _)| text == name);
        let row = row.unwrap_or_else(|| panic!("{name}: {:?}", paint.texts)).1;
        click_at(&mut paint, row.center());
        assert_eq!(label(&paint), name);
        // One step, and nothing goes on by itself.
        depth += 1;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(5));
            paint.settle(2);
        }
        assert_eq!(paint.runtime.engine.history.depth(), depth, "{name}");
        assert!(!paint.ctx.requested_repaint_last_pass(), "{name} rests");
    }
}

#[test]
fn sue_paint_node_compositor_exchanges_the_file_of_a_node() {
    let mut paint = open("paint-nodes-file");
    let file = |paint: &PaintDriver, name: &str, ink: [u8; 4]| {
        let tile = sue_core::RasterTile2D::from_bytes(
            40,
            30,
            sue_core::PixelFormat::Rgba8,
            ink.repeat(40 * 30),
        );
        let path = paint.root.join(name);
        std::fs::write(&path, sue_io::encode_png(&tile.unwrap()).unwrap()).unwrap();
        path
    };
    let dawn = file(&paint, "dawn.png", [240, 160, 90, 255]);
    let dusk = file(&paint, "dusk.png", [40, 30, 90, 255]);
    let answer = |paint: &mut PaintDriver, path: &std::path::Path| {
        let pick = paint.runtime.pending_pick().expect("a picker");
        assert_eq!(pick.purpose, "node-picture");
        let now = paint.now;
        assert!(paint.runtime.answer_pick(path, &mut NoTextures, now));
        paint.settle(6);
    };
    paint.click_text("Add Node");
    let row = Kind::Picture.label();
    paint.click_text(&row);
    answer(&mut paint, &dawn);
    let node = key_of(&paint, Kind::Picture);
    let (before, wired) = (arena_bytes(&paint), wires(&paint));
    let named = graph(&paint).name(node);
    assert!(named.starts_with("dawn"), "{named}");

    // A click on the name asks for another file, in the same node.
    paint.click_text(&named);
    answer(&mut paint, &dusk);
    let now = graph(&paint).name(node);
    assert!(now.starts_with("dusk"), "{now}");
    assert!(paint.rect_of(&now).is_some() && paint.rect_of(&named).is_none());
    assert_eq!(wires(&paint), wired);
    paint.command("edit.undo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == before, "one step back");
}

#[test]
fn sue_paint_node_compositor_works_with_fingers_on_a_phone() {
    let mut paint = PaintDriver::new("paint-nodes-phone");
    let phone = sue_rice::RiceValue::Text("phone".to_owned());
    let rice = &mut paint.runtime.engine.world.rice;
    rice.set("display.interface", phone).unwrap();
    paint.settle(6);
    paint.command("anim.nodes");
    paint.settle(20);
    let blur = add(&mut paint, Kind::Blur);
    assert_eq!(wires(&paint).len(), 2);

    let distance =
        |paint: &PaintDriver| (socket(paint, blur, None) - socket(paint, blur, Some(0))).x;
    let before = distance(&paint);
    let middle = title(&paint, CANVAS) + vec2(0.0, 90.0);
    let touch = |id: u64, phase, pos| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    };
    let at = |far: f32, side: f32| middle + vec2(far * side, 0.0);
    let both = |phase, far: f32| {
        vec![
            touch(1, phase, at(far, -1.0)),
            touch(2, phase, at(far, 1.0)),
        ]
    };
    paint.step(both(egui::TouchPhase::Start, 40.0));
    for far in 0..10 {
        paint.step(both(egui::TouchPhase::Move, 40.0 - far as f32 * 2.0));
    }
    paint.step(both(egui::TouchPhase::End, 22.0));
    paint.settle(4);
    let after = distance(&paint);
    let wanted = before * 22.0 / 40.0;
    assert!(
        (after - wanted).abs() < before * 0.08,
        "{before} {after} {wanted}"
    );
}

/// Picks `name` in the menu of a right click on the empty ground.
fn on_ground(paint: &mut PaintDriver, name: &str) {
    let below = [CANVAS, OUTPUT].map(|node| title(paint, node).y);
    let at = Pos2::new(title(paint, CANVAS).x, below[0].max(below[1]) + 190.0);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![press(true)]);
    paint.step(vec![press(false)]);
    paint.settle(4);
    paint.click_text(name);
    paint.settle(6);
}

#[test]
fn sue_paint_node_compositor_gives_another_canvas_the_same_nodes() {
    let mut paint = open("paint-nodes-setup");
    let untouched = arena_bytes(&paint);
    on_ground(&mut paint, "Paste All Nodes");
    assert!(arena_bytes(&paint) == untouched, "nothing was copied yet");
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(4);
    let blur = add(&mut paint, Kind::Blur);
    let first = open_picture(&paint);
    let through = wires(&paint);
    on_ground(&mut paint, "Copy All Nodes");
    let own = exported(&paint);

    paint.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(30);
    let second = open_picture(&paint);
    assert_ne!(first, second);
    assert_eq!(wires(&paint), [(CANVAS, OUTPUT, "image".to_owned())]);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    on_ground(&mut paint, "Paste All Nodes");
    assert_eq!(wires(&paint), through);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let radius = Kind::Blur.knobs()[0];
    let arena = &mut paint.runtime.engine.world.arena;
    let mut stronger = Nodes::of(arena, second).set(
        blur,
        &[(radius.name, 90.0)],
        None,
        sue_paint::anim::motion::Ease::Linear,
    );
    stronger.apply(arena).unwrap();
    let options = sue_paint::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    let there = nodes::flatten(arena, first, options, None).unwrap();
    assert!(
        there.bytes().unwrap() == own,
        "the first cut stays as it was"
    );
    stronger.revert(arena).unwrap();
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before, "undone exactly");
}

#[test]
fn sue_paint_node_compositor_groups_nodes_and_skips_them_together() {
    let mut paint = open("paint-nodes-groups");
    let primary = egui::PointerButton::Primary;
    let plain = exported(&paint);
    let blur = add(&mut paint, Kind::Blur);
    let blurred = exported(&paint);
    let depth = paint.runtime.engine.history.depth();
    let depth = |paint: &PaintDriver| paint.runtime.engine.history.depth() - depth;
    let position = |paint: &PaintDriver, key: u64| {
        let nodes = graph(paint);
        nodes.graph().node(key).expect("the node").position
    };

    // Around the picked node, and its name is typed at once.
    add_named(&mut paint, "Group");
    let group = {
        let nodes = graph(&paint);
        let mut all = nodes.graph().nodes().map(|(key, _)| key);
        all.find(|key| nodes.is_group(*key)).expect("a group")
    };
    paint.step(vec![egui::Event::Text("Look".to_owned())]);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(4);
    assert_eq!(graph(&paint).name(group), "Look");
    assert_eq!(depth(&paint), 2);
    assert!(exported(&paint) == blurred, "it changes no picture");

    // Its title takes the node in it along, in one step.
    let before = [group, blur, CANVAS].map(|key| position(&paint, key));
    let head = paint.rect_of("Look").expect("the title").center();
    paint.drag(head, head + vec2(0.0, 40.0), primary);
    paint.settle(4);
    let after = [group, blur, CANVAS].map(|key| position(&paint, key));
    let down = [0, 1, 2].map(|at| after[at][1] - before[at][1]);
    assert!(down[0] > 30.0 && down[0] == down[1], "{down:?}");
    assert_eq!(down[2], 0.0, "the canvas is not in it");
    assert_eq!(depth(&paint), 3);

    // Its eye skips what is in it, and Undo brings it back.
    let zoom = (socket(&paint, blur, None) - socket(&paint, blur, Some(0))).x / 216.0;
    let side = sue_wm::ui::Density::Compact.icon_button();
    let eye = vec2(-(8.0 + side / 2.0) * zoom, 0.0);
    let press = |paint: &mut PaintDriver, of: u64| {
        let at = match graph(paint).group_size(of) {
            Some([wide, _]) => {
                let name = paint.rect_of("Look").expect("the title");
                name.left_center() + vec2((wide - 8.0) * zoom, 0.0)
            }
            None => socket(paint, of, None),
        };
        click_at(paint, at + eye);
        paint.settle(4);
    };
    press(&mut paint, group);
    assert!(graph(&paint).skipped(blur) && exported(&paint) == plain);
    press(&mut paint, group);
    assert!(!graph(&paint).skipped(blur) && exported(&paint) == blurred);
    press(&mut paint, blur);
    assert!(graph(&paint).skipped(blur) && exported(&paint) == plain);
    paint.command("edit.undo");
    paint.settle(4);
    assert!(exported(&paint) == blurred);
    assert_eq!(depth(&paint), 5);

    // Its corner goes around the canvas node as well.
    let [wide, _] = graph(&paint).group_size(group).unwrap();
    let head = paint.rect_of("Look").expect("the title");
    let canvas = title(&paint, CANVAS);
    let corner = Pos2::new(head.left() - 8.0 * zoom, head.top() - 8.0 * zoom);
    paint.drag(
        corner,
        Pos2::new(canvas.x - 150.0 * zoom, canvas.y - 40.0),
        primary,
    );
    paint.settle(4);
    let [wider, _] = graph(&paint).group_size(group).unwrap();
    assert!(wider > wide + 150.0, "{wide} {wider}");
    assert_eq!(depth(&paint), 6);

    // A node between the two makes room in it.
    let canvas = title(&paint, CANVAS);
    click_at(&mut paint, canvas);
    let glow = add(&mut paint, Kind::Glow);
    let [widest, _] = graph(&paint).group_size(group).unwrap();
    assert!(widest > wider + 100.0, "{wider} {widest}");
    assert_eq!(wires(&paint).len(), 3);
    let before = [CANVAS, glow, blur, OUTPUT].map(|key| position(&paint, key));
    let head = paint.rect_of("Look").expect("the title").center();
    paint.drag(head, head + vec2(0.0, 30.0), primary);
    paint.settle(4);
    let after = [CANVAS, glow, blur, OUTPUT].map(|key| position(&paint, key));
    let down = [0, 1, 2, 3].map(|at| after[at][1] - before[at][1] > 20.0);
    assert_eq!(down, [true, true, true, false]);

    // A double click names it anew. Escape keeps the name.
    let rename = |paint: &mut PaintDriver, name: &str, end: egui::Key| {
        // Long enough after the last click to be two new ones.
        paint.settle(60);
        let head = paint.rect_of("Look").expect("the title").center();
        for _ in 0..2 {
            click_at(paint, head);
        }
        paint.settle(4);
        paint.step(vec![egui::Event::Text(name.to_owned())]);
        paint.step(vec![key(end, egui::Modifiers::NONE)]);
        paint.settle(4);
    };
    rename(&mut paint, "Fog", egui::Key::Escape);
    assert_eq!(graph(&paint).name(group), "Look");
    rename(&mut paint, "Fog", egui::Key::Enter);
    assert_eq!(graph(&paint).name(group), "Fog");

    // Deleted, the nodes stay.
    let head = paint.rect_of("Fog").expect("the title").center();
    click_at(&mut paint, head);
    paint.step(vec![key(egui::Key::Delete, egui::Modifiers::NONE)]);
    paint.settle(4);
    assert!(graph(&paint).graph().node(group).is_none());
    assert_eq!(wires(&paint).len(), 3);
}
