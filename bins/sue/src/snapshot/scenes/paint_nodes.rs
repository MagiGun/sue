//! The Node Compositor with a cut of a neon street in it: fog that
//! thickens with the distance and a glow only on the lights.

use sue_core::txn::Batch;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, Rate, ReversibleTransaction, Time};
use sue_model::{BlendMode, GraphOp, picture};
use sue_paint::anim::{self, motion::Ease};
use sue_paint::doc;
use sue_paint::nodes::{Kind, Nodes, Pass};
use sue_paint::three::{Placement, world};
use sue_rice::RiceValue;

use super::Tour;
use super::paint_dialogs::{click, texts};

type Edit = Batch<Arena>;

const SIZE: [u32; 2] = [1280, 720];

/// Changes the arena with what `edit` makes of it.
pub(super) fn change<T, E: ReversibleTransaction<Arena> + 'static>(
    tour: &mut Tour<'_>,
    edit: impl FnOnce(&Arena) -> Result<(E, T), String>,
) -> Result<T, String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let (edit, made) = edit(&cx.world.arena)?;
            cx.apply(sue_wm::ArenaEdit(edit))
                .map(|_| made)
                .map_err(|error| error.to_string())
        })
}

/// A picture of the size of the canvas.
fn painted(color: impl Fn(f32, f32) -> [f32; 4]) -> RasterTile2D {
    let [w, h] = SIZE;
    let bytes = (0..w * h).flat_map(|at| {
        let pixel = color((at % w) as f32 + 0.5, (at / w) as f32 + 0.5);
        pixel.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
    });
    RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, bytes.collect()).expect("a picture")
}

/// How far a point is from a line.
fn from_line([x, y]: [f32; 2], [ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let along = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
    let along = along.clamp(0.0, 1.0);
    (x - ax - dx * along).hypot(y - ay - dy * along)
}

/// The lights: a cup in pink tubes, a cyan arrow, a warm bar further off.
fn lights(x: f32, y: f32) -> [f32; 4] {
    let tube = |far: f32, wide: f32| (wide - far + 0.5).clamp(0.0, 1.0);
    let line = |points: &[[f32; 2]]| {
        let pairs = points.windows(2);
        pairs
            .map(|pair| from_line([x, y], pair[0], pair[1]))
            .fold(f32::MAX, f32::min)
    };
    let cup = line(&[
        [236., 210.],
        [250., 300.],
        [330., 300.],
        [344., 210.],
        [236., 210.],
    ]);
    let handle = ((x - 352.).hypot(y - 246.) - 24.).abs();
    let handle = if x > 340. { handle } else { f32::MAX };
    let arrow = line(&[[180., 420.], [330., 420.], [300., 390.]]);
    let arrow = arrow.min(line(&[[330., 420.], [300., 450.]]));
    let bar = line(&[[690., 250.], [690., 390.]]);
    let all = [
        (tube(cup.min(handle), 5.), [1.0, 0.25, 0.65]),
        (tube(arrow, 5.), [0.2, 0.9, 1.0]),
        (tube(bar, 4.), [1.0, 0.7, 0.25]),
    ];
    let (strength, [r, g, b]) = all
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("a light");
    [r, g, b, strength]
}

/// The street with its graph. Returns its layer of fog.
fn street(tour: &mut Tour<'_>) -> Result<EntityId, String> {
    let picture = change(tour, |_| {
        doc::create(&doc::NewPicture {
            name: "Neon street".to_owned(),
            width: SIZE[0],
            height: SIZE[1],
            deep: true,
            ..Default::default()
        })
    })?;
    let camera = change(tour, |arena| world::create(arena, picture, None))?;
    let brick = |x: f32, y: f32| {
        let row = (y / 18.0).floor();
        let shift = if row as i32 % 2 == 0 { 0.0 } else { 22.0 };
        ((x + shift) % 44.0 < 2.0) || (y % 18.0 < 2.0)
    };
    let night = move |_: f32, y: f32| {
        let up = y / SIZE[1] as f32;
        [0.05 + up * 0.12, 0.06 + up * 0.08, 0.18 + up * 0.16, 1.0]
    };
    // Houses at the end of the street, their windows lit.
    let far = move |x: f32, y: f32| {
        let house = (x / 150.0).floor();
        let roof = 170.0 + (house * 2.3).sin() * 60.0;
        let window = x % 50.0 > 18.0 && x % 50.0 < 36.0 && y % 60.0 > 18.0 && y % 60.0 < 44.0;
        let lit = ((x / 50.0).floor() * 7.0 + (y / 60.0).floor() * 3.0) as i32 % 4 == 0;
        match (y > roof, window && lit) {
            (false, _) => [0.0; 4],
            (_, true) => [0.75, 0.6, 0.35, 1.0],
            _ => [0.13, 0.12, 0.22, 1.0],
        }
    };
    let middle = move |x: f32, y: f32| match x > 560.0 && x < 860.0 && y > 90.0 {
        true if brick(x, y) => [0.1, 0.08, 0.14, 1.0],
        true => [0.22, 0.15, 0.24, 1.0],
        false => [0.0; 4],
    };
    let near = move |x: f32, y: f32| match x < 460.0 {
        true if brick(x, y) => [0.09, 0.07, 0.1, 1.0],
        true => [0.2, 0.12, 0.17, 1.0],
        false if y > 640.0 => [0.08, 0.08, 0.13, 1.0],
        false => [0.0; 4],
    };
    let sheets = [
        ("Night", 9.0, painted(night)),
        ("Houses", 5.0, painted(far)),
        ("Bar", 1.6, painted(middle)),
        ("Corner", 0.0, painted(near)),
    ];
    for (name, back, tile) in sheets {
        let sheet = change(tour, |arena| world::add_plane(arena, picture, camera))?;
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                let raster = doc::raster_mut(&mut cx.world.arena, sheet);
                *raster.expect("the pixels of a plane") = tile;
            });
        let place = Placement {
            position: [0.0, 0.0, -back],
            turn: [0.0; 3],
            scale: (4.0 + back) / 4.0,
        };
        change(tour, |arena| {
            let edit = world::place(arena, camera, sheet, &place)?;
            Ok((edit, ()))
        })?;
        change(tour, |_| Ok((sue_core::txn::Rename::new(sheet, name), ())))?;
    }
    let mut layer = |name: &str, tile: RasterTile2D| {
        change(tour, |arena| {
            let tile = sue_paint::depth::fitting(arena, picture, tile);
            doc::add_layer_pixels(arena, picture, None, name.to_owned(), tile)
        })
    };
    let glowing = layer("Lights", painted(lights))?;
    let fog = layer("Fog", painted(|_, _| [0.42, 0.45, 0.62, 1.0]))?;
    // The fog is only for the graph, so its eye is off.
    change(tour, |_| Ok((doc::set(fog, picture::VISIBLE, false), ())))?;
    change(tour, |arena| {
        Ok((anim::new_timeline(arena, picture, 24, 48), ()))
    })?;

    let mut add = |kind, position, what| {
        change(tour, |arena| {
            Ok(Nodes::of(arena, picture).add(kind, position, what))
        })
    };
    let distance = add(Kind::World, [0.0, 110.0], Some(camera))?;
    let haze = add(Kind::Layer, [0.0, 230.0], Some(fog))?;
    let mask = add(Kind::Mask, [260.0, 110.0], None)?;
    let foggy = add(Kind::Merge, [520.0, 0.0], None)?;
    let signs = add(Kind::Layer, [260.0, 390.0], Some(glowing))?;
    let glow = add(Kind::Glow, [520.0, 390.0], None)?;
    let shine = add(Kind::Merge, [780.0, 40.0], None)?;
    let mut run = |edit: &dyn Fn(&Nodes<'_>) -> Result<Edit, String>| {
        change(tour, |arena| Ok((edit(&Nodes::of(arena, picture))?, ())))
    };
    let (canvas, output) = (1, 2);
    run(&|nodes| Ok(nodes.set_pass(distance, Pass::Depth)))?;
    for (from, to, input) in [
        (distance, mask, "image"),
        (canvas, foggy, "bottom"),
        (haze, foggy, "top"),
        (mask, foggy, "mask"),
        (signs, glow, "image"),
        (foggy, shine, "bottom"),
        (glow, shine, "top"),
        (shine, output, "image"),
    ] {
        run(&|nodes| nodes.link(from, to, input))?;
    }
    run(&|nodes| Ok(nodes.set_blend(shine, BlendMode::Screen)))?;
    run(&|nodes| Ok(nodes.set(mask, &[("near", 4.0), ("far", 13.0)], None, Ease::Linear)))?;
    run(&|nodes| Ok(nodes.set(foggy, &[("opacity", 85.0)], None, Ease::Linear)))?;
    run(&|nodes| Ok(nodes.set(glow, &[("radius", 42.0)], None, Ease::Linear)))?;
    run(&|nodes| {
        let to = GraphOp::Move(output, [1040.0, 40.0]);
        Ok(nodes.change("Move Output".to_owned(), vec![to]))
    })?;
    // The lights go on.
    for (frame, strength) in [(0, 0.0), (6, 100.0)] {
        run(&|nodes| {
            let time = Time::from_frames(frame, Rate::new(24, 1));
            Ok(nodes.set(glow, &[("strength", strength)], Some(time), Ease::Linear))
        })?;
    }
    for (name, position, size) in [
        ("Fog by distance", [-16.0, 74.0], [508.0, 250.0]),
        ("Signs", [244.0, 354.0], [508.0, 176.0]),
    ] {
        let group = change(tour, |arena| {
            Ok(Nodes::of(arena, picture).add_group(position, size))
        })?;
        change(tour, |arena| {
            let edit = Nodes::of(arena, picture).rename_group(group, name);
            Ok((edit.ok_or("the group has its name")?, ()))
        })?;
    }
    Ok(fog)
}

/// A picture once the preview, drawn beside the interface, is there.
pub(super) fn seen(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        // The clock of the pictures goes slower than the real one.
        tour.camera.now = tour.camera.now.max(sue_platform::time::Instant::now());
        tour.settle();
    }
    tour.shoot(name)
}

/// Turns the wheel over the graph.
pub(super) fn wheel(tour: &mut Tour<'_>, at: egui::Pos2, by: f32) {
    tour.camera.input.push(vec![
        egui::Event::PointerMoved(at),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    tour.settle();
}

/// `SUE_SNAPSHOT_ONLY=nodes`.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1600, 1000];
    let fog = street(tour)?;
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("view.fit");
    tour.paint_command("anim.first");
    for _ in 0..12 {
        tour.paint_command("anim.next");
    }
    tour.runtime.shell.clear_notices();
    tour.paint_command("anim.nodes");
    seen(tour, "nodes-1-street")?;
    // The menu of the empty ground, with the graph for the next cut.
    let bar = texts(tour)
        .into_iter()
        .find(|(text, _)| text == "Use in exports");
    let ground = bar.ok_or("no bar")?.1.left_bottom() + egui::vec2(12.0, 40.0);
    let press = |pressed| egui::Event::PointerButton {
        pos: ground,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for event in [egui::Event::PointerMoved(ground), press(true), press(false)] {
        tour.camera.input.push(vec![event]);
    }
    tour.settle();
    tour.shoot("nodes-1-ground")?;
    click(tour, "Copy All Nodes")?;
    // A group picked, and skipped.
    click(tour, "Fog by distance")?;
    seen(tour, "nodes-1-group")?;
    let picture = tour
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find_map(|(_, entity)| (entity.name() == "Neon street").then(|| entity.id()));
    let picture = picture.ok_or("no picture")?;
    change(tour, |arena| {
        let nodes = Nodes::of(arena, picture);
        let fog: Vec<_> = nodes.graph().nodes().map(|(key, _)| key).collect();
        Ok((nodes.skip(&fog[2..5], true, "Fog by distance"), ()))
    })?;
    seen(tour, "nodes-1-skipped")?;
    tour.paint_command("edit.undo");
    // What the picked node makes, and the graph larger there.
    let at = texts(tour).into_iter().find(|(text, _)| text == "Glow");
    let at = at.ok_or("no Glow")?.1.center();
    click(tour, "Glow")?;
    wheel(tour, at, 130.0);
    seen(tour, "nodes-2-glow")?;
    wheel(tour, at, -130.0);
    click(tour, "Add Node")?;
    tour.shoot("nodes-3-menu")?;
    click(tour, "Color")?;
    seen(tour, "nodes-4-color")?;
    // Curves and gradients have their own forms.
    for (at, name) in ["Tone Curve", "Gradient Map"].into_iter().enumerate() {
        click(tour, ["Hue/Saturation/Luminosity", "Tone Curve"][at])?;
        click(tour, name)?;
        seen(tour, &format!("nodes-5-{}", ["curve", "gradient"][at]))?;
        tour.paint_command("edit.undo");
        tour.settle();
        if at == 0 {
            tour.paint_command("edit.redo");
            tour.settle();
        }
    }
    tour.paint_command("edit.undo");
    tour.paint_command("edit.undo");
    // Opened again, all of it shows.
    let again = |tour: &mut Tour<'_>| {
        tour.paint_command("window.nodes");
        tour.settle();
        tour.paint_command("window.nodes");
        tour.settle();
    };
    again(tour);
    // Its layer is gone.
    change(tour, |_| Ok((doc::delete(fog), ())))?;
    tour.settle();
    let mut all = texts(tour).into_iter();
    let at = all.rfind(|(text, _)| text.starts_with("Layer missing"));
    let at = at.ok_or("nothing is missing")?.1.left_center();
    wheel(tour, at, 130.0);
    seen(tour, "nodes-6-missing")?;
    tour.paint_command("edit.undo");
    again(tour);
    tour.camera.size = [1024, 600];
    seen(tour, "nodes-7-small")?;
    let mode = |name: &str| RiceValue::Text(name.to_owned());
    tour.set("display.interface", mode("tablet"));
    for (name, size) in [("wide", [1180, 820]), ("tall", [820, 1180])] {
        tour.camera.size = size;
        tour.settle();
        tour.paint_command("anim.nodes");
        seen(tour, &format!("nodes-8-tablet-{name}"))?;
    }
    tour.set("display.interface", mode("phone"));
    for (name, size) in [("tall", [360, 740]), ("short", [740, 360])] {
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_command("anim.nodes");
        seen(tour, &format!("nodes-9-phone-{name}"))?;
    }
    Ok(())
}
