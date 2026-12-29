//! Sue Paint: the 3D Tool Property driven through real frames: the
//! object's and the camera's drag buttons, body types, the body shape
//! chart, the head to body ratio that follows the height, Manga
//! Perspective and the outline width. Each change is one undo step that
//! undoes to the arena exactly as it was.

use super::*;
use egui::pos2;

mod library;
mod pose;
mod wheel;
mod world;

/// The whole arena as bytes: entities, ids, components, properties and
/// relations, so two states compare exactly.
pub(super) fn arena_bytes(paint: &PaintDriver) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    paint.runtime.engine.world.arena.encode(&mut out);
    out.into_bytes()
}

/// The picture of the canvas Sue Paint has open.
pub(super) fn picture(paint: &PaintDriver) -> sue_core::EntityId {
    paint
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.focus())
        .expect("a canvas is open")
}

/// One frame with `events`, as [`PaintDriver::step`], that also returns
/// every control the frame named for assistive technology, with where it
/// is: the drag buttons and the chart have no text of their own.
pub(super) fn step_named(
    paint: &mut PaintDriver,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Rect)> {
    step_told(paint, events)
        .into_iter()
        .map(|(label, _, rect)| (label, rect))
        .collect()
}

/// [`step_named`] with each control's role.
pub(super) fn step_told(
    paint: &mut PaintDriver,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::accesskit::Role, egui::Rect)> {
    paint.ctx.enable_accesskit();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
        events,
        time: Some(paint.ctx.input(|input| input.time) + 0.016),
        ..egui::RawInput::default()
    };
    paint.now += Duration::from_millis(16);
    let runtime = &mut paint.runtime;
    let now = paint.now;
    let output = paint
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    paint.texts = text_rects(&output);
    let named = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| update.nodes.iter())
        .filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            Some((
                node.label()?.to_owned(),
                node.role(),
                egui::Rect::from_min_max(
                    pos2(bounds.x0 as f32, bounds.y0 as f32),
                    pos2(bounds.x1 as f32, bounds.y1 as f32),
                ),
            ))
        })
        .collect();
    output.drop_without_applying_deltas();
    named
}

/// The part of the screen Tool Property's rows show in: under its tab,
/// above the palettes below it.
fn band(paint: &PaintDriver) -> (f32, f32, f32) {
    let tab = paint
        .rect_of("Tool Property")
        .expect("the Tool Property tab");
    let below = paint
        .texts
        .iter()
        .filter(|(text, rect)| text == "Color Wheel" && rect.top() > tab.bottom())
        .map(|(_, rect)| rect.top())
        // A folded tab shows only its icon: its place, then.
        .chain(
            sue_wm::dock::tab_place_named(&paint.ctx, "Color Wheel")
                .filter(|rect| rect.top() > tab.bottom())
                .map(|rect| rect.top()),
        )
        .fold(f32::INFINITY, f32::min);
    // Under the tab, the sub tool's name and its stroke preview come
    // before the rows.
    (tab.center().x, tab.bottom() + 80.0, below - 24.0)
}

/// How far from Tool Property's tab its own controls lie, across.
const COLUMN: f32 = 200.0;

/// Where the control named `name` is, scrolled into Tool Property's view
/// with the wheel when it is above or below it.
pub(super) fn control(paint: &mut PaintDriver, name: &str) -> egui::Rect {
    // The list glides on after the wheel stops: a row is handed out once
    // two looks in a row find it in the same place.
    let mut seen = None;
    // (A figure's Tool Property is long: its face alone has thirty
    // sliders.)
    for _ in 0..300 {
        let told = step_told(paint, Vec::new());
        // A slider and its number field share a name: the track is the
        // slider.
        let mut same: Vec<_> = told.iter().filter(|(label, ..)| label == name).collect();
        // The one nearest Tool Property's tab when others share the name
        // (the canvas's own bars name a Zoom too).
        let tab = paint
            .rect_of("Tool Property")
            .expect("the Tool Property tab");
        same.sort_by(|(_, _, a), (_, _, b)| {
            let far = |rect: &egui::Rect| (rect.center().x - tab.center().x).abs();
            far(a).total_cmp(&far(b))
        });
        same.sort_by_key(|(_, role, _)| *role != egui::accesskit::Role::Slider);
        // Only Tool Property's own column: the Zoom tool's tab and the
        // status strip's zoom lie elsewhere.
        let column = |rect: &egui::Rect| (rect.center().x - tab.center().x).abs() < COLUMN;
        if same.iter().any(|(_, _, rect)| column(rect)) {
            same.retain(|(_, _, rect)| column(rect));
        }
        let found = same.first().map(|(_, _, rect)| *rect).unwrap_or_else(|| {
            panic!(
                "{name:?} is named: {:?}",
                told.iter().map(|(label, ..)| label).collect::<Vec<_>>()
            )
        });
        let (x, top, bottom) = band(paint);
        let top = told
            .iter()
            .filter(|(label, _, _)| label == "Search 3D")
            .fold(top, |edge, (_, _, rect)| edge.max(rect.bottom() + 4.));
        let y = found.center().y;
        if y >= top && y <= bottom {
            if seen
                .replace(y)
                .is_some_and(|last: f32| (last - y).abs() < 0.1)
            {
                return found;
            }
            paint.settle(2);
            continue;
        }
        seen = None;
        let over = pos2(x, (top + bottom) / 2.0);
        let by = if y > bottom { -40.0 } else { 40.0 };
        paint.step(vec![
            egui::Event::PointerMoved(over),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
        ]);
        paint.settle(2);
    }
    panic!("{name:?} never scrolled into view");
}

/// Scrolls Tool Property from its top to its end; every text it showed
/// on the way.
fn every_row(paint: &mut PaintDriver) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let wheel = |paint: &mut PaintDriver, by: f32| {
        let (x, top, bottom) = band(paint);
        paint.step(vec![
            egui::Event::PointerMoved(pos2(x, (top + bottom) / 2.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
        ]);
        paint.settle(2);
    };
    for _ in 0..30 {
        wheel(paint, 400.0);
    }
    for _ in 0..60 {
        let (_, _, bottom) = band(paint);
        let top = paint
            .rect_of("Tool Property")
            .map_or(0.0, |tab| tab.bottom());
        seen.extend(
            paint
                .texts
                .iter()
                .filter(|(_, rect)| rect.center().y >= top && rect.center().y <= bottom)
                .map(|(text, _)| text.clone()),
        );
        wheel(paint, -60.0);
    }
    seen.sort();
    seen.dedup();
    seen
}

/// Where `text` is, scrolled into Tool Property's view.
pub(super) fn text_shown(paint: &mut PaintDriver, text: &str) -> egui::Rect {
    for _ in 0..80 {
        let (x, top, bottom) = band(paint);
        if let Some((_, rect)) = paint.texts.iter().find(|(found, rect)| {
            found == text && rect.center().y >= top && rect.center().y <= bottom
        }) {
            return *rect;
        }
        paint.step(vec![
            egui::Event::PointerMoved(pos2(x, (top + bottom) / 2.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -40.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
        ]);
        paint.settle(2);
    }
    panic!("{text:?} never scrolled into view");
}

/// Shows the Tool Property palette (it shares its place with Sub Tool).
pub(super) fn show_tool_property(paint: &mut PaintDriver) {
    paint.settle(2);
    paint.click_text("Tool Property");
    // The following workflows cover every control, including folded
    // detail sections. Use the same shortcut as someone browsing them.
    if !step_named(paint, Vec::new())
        .iter()
        .any(|(name, _)| name == "Collapse all 3D sections")
    {
        click_property_header(paint, "Expand all 3D sections");
    }
}

/// The search and section buttons are outside the scrolling band.
fn click_property_header(paint: &mut PaintDriver, name: &str) {
    let rect = step_named(paint, Vec::new())
        .into_iter()
        .find(|(label, _)| label == name)
        .unwrap_or_else(|| panic!("Missing 3D header control {name}"))
        .1;
    click_property_at(paint, rect.center());
}

/// Drags from the middle of the control named `name` by `by`, in small
/// moves, and lets go; then lets the frames after draw.
pub(super) fn drag_control(paint: &mut PaintDriver, name: &str, by: egui::Vec2) {
    let from = control(paint, name).center();
    paint.drag(from, from + by, egui::PointerButton::Primary);
}

/// Clicks the middle of the control named `name`.
pub(super) fn click_control(paint: &mut PaintDriver, name: &str) {
    let at = control(paint, name).center();
    click_property_at(paint, at);
}

fn click_property_at(paint: &mut PaintDriver, at: egui::Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![press(true)]);
    paint.step(vec![press(false)]);
    paint.settle(6);
}

/// Adds a 3D layer with `new` (a Layer, New Layer command) and returns
/// it: the current layer, with the Object tool picked.
pub(super) fn new_3d(paint: &mut PaintDriver, new: &str) -> sue_core::EntityId {
    paint.command(new);
    paint.settle(2);
    // Layer, New Layer, 3D Layer asks for its shape first.
    if new == "layer.new.3d" {
        paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    }
    paint.settle(4);
    let arena = &paint.runtime.engine.world.arena;
    let layer = sue_paint::doc::layers(arena, picture(paint))
        .into_iter()
        .rev()
        .find(|info| sue_paint::three::is_3d(arena, info.id))
        .map(|info| info.id)
        .expect("a 3D layer");
    show_tool_property(paint);
    layer
}

/// The 3D layer's model.
pub(super) fn model(paint: &PaintDriver, layer: sue_core::EntityId) -> &sue_core::Entity {
    let arena = &paint.runtime.engine.world.arena;
    arena
        .get_by_id(sue_paint::three::model_of(arena, layer).unwrap())
        .unwrap()
}

/// The layer's pixels.
pub(super) fn pixels(paint: &PaintDriver, layer: sue_core::EntityId) -> Vec<u8> {
    sue_paint::doc::raster(&paint.runtime.engine.world.arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

/// Does `change` (a drag or click in Tool Property), which must change
/// the layer and be one undo step; `check` holds after it. Undo finds the
/// arena exactly as before, redo exactly as after.
pub(super) fn one_step(
    paint: &mut PaintDriver,
    layer: sue_core::EntityId,
    what: &str,
    change: impl FnOnce(&mut PaintDriver),
    check: impl Fn(&PaintDriver),
) {
    let before = arena_bytes(paint);
    let drawn = pixels(paint, layer);
    let depth = paint.runtime.engine.history.depth();
    change(paint);
    check(paint);
    assert_ne!(pixels(paint, layer), drawn, "{what}: drawn again");
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth + 1,
        "{what}: one undo step"
    );
    let after = arena_bytes(paint);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(paint) == before, "{what}: undone exactly");
    paint.command("edit.redo");
    paint.settle(3);
    assert!(arena_bytes(paint) == after, "{what}: redone exactly");
    check(paint);
}

fn imported_square(tag: &str) -> (PaintDriver, sue_core::EntityId) {
    use super::p81_figures::{added, layers};
    let mut paint = PaintDriver::new(tag);
    sue_platform::fs::create_dir_all(&paint.root).unwrap();
    let path = paint.root.join("Square.gltf");
    sue_platform::fs::write(&path, sue_paint::model3d::sample::painted_gltf(true)).unwrap();
    let previous = layers(&paint);
    paint.command("file.import.3d");
    paint.settle(2);
    let now = paint.now;
    let _ = paint.runtime.answer_pick(&path, &mut NoTextures, now);
    paint.settle(6);
    let _ = sue_platform::fs::remove_file(&path);
    let layer = added(&paint, &previous);
    show_tool_property(&mut paint);
    (paint, layer)
}

#[test]
fn sue_paint_3d_scene_picks_the_top_model_then_the_one_revealed_and_cancel_is_exact() {
    use super::p81_figures::{added, layers, on_screen};
    use sue_paint::three::{Placement, View3D};
    let (mut paint, back) = imported_square("paint-3d-scene-drag");
    let old = layers(&paint);
    paint.command("layer.duplicate");
    paint.settle(4);
    let front = added(&paint, &old);
    assert_ne!(model(&paint, front).id(), model(&paint, back).id());
    let place = |p: &PaintDriver, id| Placement::of(model(p, id));
    let view =
        |p: &PaintDriver, id| View3D::of(p.runtime.engine.world.arena.get_by_id(id).unwrap());
    let initial = place(&paint, back);
    let camera = view(&paint, back);
    click_control(&mut paint, "Move objects");
    let from = on_screen(&paint, front, [-0.4, 0.5, 0.]);
    let to = from + vec2(84., -8.);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![press(from, true)]);
    paint.step(vec![egui::Event::PointerMoved(to)]);
    assert_ne!(place(&paint, front), initial);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.step(vec![press(to, false)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    drop(before);
    one_step(
        &mut paint,
        front,
        "drag the front model",
        |p| {
            p.drag(from, to, egui::PointerButton::Primary);
        },
        |p| {
            assert_ne!(place(p, front), initial);
            assert_eq!(place(p, back), initial);
            assert_eq!(view(p, front), camera);
        },
    );
    let moved = place(&paint, front);
    let depth = paint.runtime.engine.history.depth();
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![press(from, true)]);
    paint.step(vec![press(from, false)]);
    paint.settle(3);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth,
        "selection is free"
    );
    one_step(
        &mut paint,
        back,
        "drag the newly uncovered model",
        |p| {
            p.drag(from, from + vec2(0., 36.), egui::PointerButton::Primary);
        },
        |p| {
            assert_eq!(place(p, front), moved);
            assert_ne!(place(p, back), initial);
            assert_eq!(view(p, back), camera);
        },
    );
}

#[test]
fn sue_paint_3d_scene_selects_other_layers_to_share_a_camera_in_one_step() {
    use super::p81_figures::{added, layers};
    use sue_paint::three::View3D;
    let mut paint = PaintDriver::new("paint-3d-scene-camera");
    let back = new_3d(&mut paint, "layer.new.3d");
    let old = layers(&paint);
    paint.command("layer.duplicate");
    paint.settle(4);
    let front = added(&paint, &old);
    let view =
        |p: &PaintDriver, id| View3D::of(p.runtime.engine.world.arena.get_by_id(id).unwrap());
    drag_control(&mut paint, "Orbit", vec2(45., 4.));
    let source = view(&paint, front);
    assert_ne!(source.yaw, view(&paint, back).yaw);
    click_control(&mut paint, "Select 3D layers");
    one_step(
        &mut paint,
        back,
        "copy the current camera",
        |p| {
            click_control(p, "Copy Camera to Selected");
        },
        |p| {
            assert_eq!(view(p, front), source);
            assert_eq!(view(p, back), source);
        },
    );
}

#[test]
fn sue_paint_3d_scene_reviews_cancels_and_undoes_a_snapshot_with_the_sources_selected() {
    use super::p81_figures::{added, layers};
    let (runtime, root) = runtime("paint-3d-depth");
    last_canvas(&root, 192, 160);
    let mut paint = PaintDriver::with(runtime, root);
    let first = new_3d(&mut paint, "layer.new.3d");
    let previous = layers(&paint);
    paint.command("layer.duplicate");
    paint.settle(4);
    let second = added(&paint, &previous);
    click_control(&mut paint, "Select 3D layers");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let sources = layers(&paint);
    let review = |paint: &mut PaintDriver| {
        paint.command("figure.scene.snapshot");
        let start = Instant::now();
        while paint.rect_of("Add snapshot").is_none() {
            paint.step(Vec::new());
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "Waiting for the rendered snapshot, visible controls {:?}",
                paint.texts
            );
            std::thread::sleep(Duration::from_millis(4));
        }
        paint.settle(3);
        assert!(
            arena_bytes(paint) == before,
            "review does not touch the source stack"
        );
        assert_eq!(paint.runtime.engine.history.depth(), depth);
    };
    review(&mut paint);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    review(&mut paint);
    paint.click_text("Add snapshot");
    paint.settle(5);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let snapshot = added(&paint, &sources);
    for id in [first, second] {
        let arena = &paint.runtime.engine.world.arena;
        assert!(sue_paint::three::is_3d(arena, id));
        assert!(
            !layers(&paint)
                .iter()
                .find(|info| info.id == id)
                .unwrap()
                .style
                .visible
        );
    }
    assert!(
        pixels(&paint, snapshot)
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0)
    );
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    // Reopening without a new selection requires both source layers to
    // remain selected. Review and cancel also leave Redo untouched.
    review(&mut paint);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(4);
    paint.command("edit.redo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == after);
}

#[test]
fn sue_paint_3d_surface_brush_cancel_and_undo_restore_the_whole_arena() {
    use super::p81_figures::on_screen;
    use sue_paint::three::paint::{SIDE, texture_of};
    let (mut paint, layer) = imported_square("paint-3d-surface");
    let id = model(&paint, layer).id();
    let camera =
        sue_paint::three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap());
    let pose = sue_paint::figure::Pose::of(model(&paint, layer));
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    click_control(&mut paint, "Paint on model");
    let a = on_screen(&paint, layer, [-0.15, 0.5, 0.]);
    let b = on_screen(&paint, layer, [0.15, 0.5, 0.]);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(a), press(a, true)]);
    paint.step(vec![egui::Event::PointerMoved(b)]);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.step(vec![press(b, false)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    one_step(
        &mut paint,
        layer,
        "project a brush stroke onto the visible surface",
        |p| {
            p.drag(a, b, egui::PointerButton::Primary);
        },
        |p| {
            let arena = &p.runtime.engine.world.arena;
            let id = texture_of(arena, id, 0).unwrap();
            let raster = sue_paint::doc::raster(arena, id).unwrap();
            assert_eq!([raster.width(), raster.height()], [SIDE; 2]);
            assert!(
                raster
                    .bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0)
            );
            assert_eq!(sue_paint::figure::Pose::of(model(p, layer)), pose);
            assert_eq!(
                sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap()),
                camera
            );
        },
    );
}

#[test]
fn sue_paint_3d_material_controls_edit_the_import_and_restore_exactly() {
    use sue_paint::model3d::{Materials, file_of};
    let (mut paint, layer) = imported_square("paint-3d-material");
    let source = file_of(model(&paint, layer)).unwrap().0.to_vec();
    let materials = |p: &PaintDriver| Materials::of(model(p, layer)).unwrap();
    assert!(materials(&paint).shows_picture(0));
    one_step(
        &mut paint,
        layer,
        "hide the source texture",
        |p| click_control(p, "Show texture (2 x 2)"),
        |p| {
            assert!(!materials(p).shows_picture(0));
            assert_eq!(file_of(model(p, layer)).unwrap().0, source.as_slice());
        },
    );
    let before = materials(&paint).color(0);
    one_step(
        &mut paint,
        layer,
        "change only the base color",
        |p| click_control(p, "Use drawing color"),
        |p| {
            assert_ne!(materials(p).color(0), before);
            assert!(!materials(p).shows_picture(0));
        },
    );
}

#[test]
fn sue_paint_3d_filter_reveals_one_face_control_without_changing_the_figure() {
    let mut paint = PaintDriver::new("paint-3d-filter");
    paint.command("layer.new.figure");
    paint.settle(6);
    paint.click_text("Tool Property");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let names = |paint: &mut PaintDriver| {
        step_named(paint, Vec::new())
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    let folded = names(&mut paint);
    for title in [
        "Pose and Hands",
        "Body",
        "Camera and Object",
        "Lighting",
        "Effects",
    ] {
        assert!(folded.iter().any(|label| label == title), "{title}");
    }
    assert!(!folded.iter().any(|name| name == "Nose length"));
    click_property_header(&mut paint, "Search 3D");
    paint.step(vec![egui::Event::Text("NoSe LeNgTh".to_owned())]);
    paint.settle(3);
    let found = names(&mut paint);
    assert!(found.iter().any(|name| name == "Nose length"));
    assert!(
        !found
            .iter()
            .any(|name| name == "Nose width" || name == "Camera and Object")
    );
    click_property_header(&mut paint, "Add Face to favorites");
    assert!(
        names(&mut paint)
            .iter()
            .any(|name| name == "Remove Face from favorites")
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_3d_tool_property_has_the_object_camera_light_outline_and_body_rows() {
    let mut paint = PaintDriver::new("paint-3d-rows");
    new_3d(&mut paint, "layer.new.figure");
    let named = step_named(&mut paint, Vec::new());
    let seen = every_row(&mut paint);
    let shown: Vec<&str> = seen.iter().map(String::as_str).collect();
    for text in [
        "3D object",
        "Camera",
        "Light source",
        "Outline",
        "Body shape",
        "Pose",
        "Male",
        "Female",
        "Manga Perspective",
        "Adjust head to body ratio with height",
        "Put on the ground",
        "Initialize",
        "Register body shape",
        "More muscle",
        "Less muscle",
        "Thin",
        "Fat",
    ] {
        assert!(shown.contains(&text), "{text:?} in {shown:?}");
    }
    // The controls without words of their own are named for screen
    // readers and in their tooltips.
    for name in [
        "Move",
        "Rotate",
        "Slide",
        "Orbit",
        "Pan",
        "Zoom",
        "Body shape chart",
        "Reset angle",
        "Reset position",
        "Reset scale",
        "Object scale",
        // A figure is drawn shaded when new, so the outline's width
        // shows once Draw as asks for lines (its own test below).
        "Body part",
        "Head to body ratio",
    ] {
        assert!(
            named.iter().any(|(label, _)| label == name),
            "{name:?} is named"
        );
    }
}

#[test]
fn sue_paint_3d_matches_a_ruler_and_controls_the_conversion_without_touching_the_model() {
    let mut paint = PaintDriver::new("paint-3d-ink");
    let layer = new_3d(&mut paint, "layer.new.3d");
    let picture = picture(&paint);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let drawn = pixels(&paint, layer);
    paint.command("figure.camera.ruler");
    paint.settle(2);
    let arena = &paint.runtime.engine.world.arena;
    let view = sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap());
    let tile = sue_paint::doc::raster(arena, layer).unwrap();
    let expected = view.perspective_ruler(
        [tile.width(), tile.height()],
        &sue_paint::three::Placement::of(model(&paint, layer)),
    );
    assert!(expected.is_some());
    assert_eq!(
        sue_paint::rulers::Rulers::of(arena, picture).perspective,
        expected
    );
    assert_eq!(pixels(&paint, layer), drawn);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(
        before == arena_bytes(&paint),
        "undo restores the original ruler"
    );
    paint.command("figure.lines_tones");
    paint.settle(3);
    assert!(paint.rect_of("Make editable vector lines").is_some());
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(2);
    assert!(
        before == arena_bytes(&paint),
        "cancel leaves the model alone"
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    paint.command("figure.lines_tones");
    paint.settle(3);
    paint.click_text("Make a layer of tones");
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(3);
    let stack = sue_paint::doc::layers(&paint.runtime.engine.world.arena, picture);
    assert!(stack.iter().any(|item| item.name == "Lines"));
    assert!(!stack.iter().any(|item| item.name == "Tones"));
    assert!(
        !stack
            .iter()
            .find(|item| item.id == layer)
            .unwrap()
            .style
            .visible
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert_eq!(pixels(&paint, layer), drawn);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(
        before == arena_bytes(&paint),
        "one undo restores the 3D layer"
    );
}

#[test]
fn sue_paint_3d_camera_buttons_turn_move_and_zoom_as_one_step_each() {
    let mut paint = PaintDriver::new("paint-3d-camera");
    let layer = new_3d(&mut paint, "layer.new.3d");
    let view = |paint: &PaintDriver| {
        sue_paint::three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap())
    };
    let start = view(&paint);
    one_step(
        &mut paint,
        layer,
        "turn the camera",
        |paint| drag_control(paint, "Orbit", vec2(50.0, 0.0)),
        |paint| {
            assert!(
                (view(paint).yaw - (start.yaw - 20.0)).abs() < 1.0,
                "{:?}",
                view(paint).yaw
            )
        },
    );
    let start = view(&paint);
    one_step(
        &mut paint,
        layer,
        "move the camera",
        |paint| drag_control(paint, "Pan", vec2(60.0, 0.0)),
        |paint| {
            assert!(
                view(paint).pan[0] < start.pan[0] - 0.1,
                "{:?}",
                view(paint).pan
            )
        },
    );
    let start = view(&paint);
    one_step(
        &mut paint,
        layer,
        "bring the camera nearer",
        |paint| drag_control(paint, "Zoom", vec2(0.0, -80.0)),
        |paint| assert!(view(paint).distance < start.distance * 0.8),
    );
    // Manga Perspective, on and off, from its checkbox.
    one_step(
        &mut paint,
        layer,
        "manga perspective",
        |paint| click_control(paint, "Manga Perspective"),
        |paint| assert!(view(paint).manga > 0.0),
    );
}

#[test]
fn sue_paint_3d_object_buttons_move_turn_and_slide_it_as_one_step_each() {
    let mut paint = PaintDriver::new("paint-3d-object");
    let layer = new_3d(&mut paint, "layer.new.3d");
    let place = |paint: &PaintDriver| sue_paint::three::Placement::of(model(paint, layer));
    one_step(
        &mut paint,
        layer,
        "move the object",
        |paint| drag_control(paint, "Move", vec2(0.0, -60.0)),
        |paint| assert!(place(paint).position[1] > 0.2, "up: {:?}", place(paint)),
    );
    one_step(
        &mut paint,
        layer,
        "turn the object",
        |paint| drag_control(paint, "Rotate", vec2(60.0, 0.0)),
        |paint| assert!(place(paint).turn[0] > 20.0, "{:?}", place(paint)),
    );
    let before = place(&paint);
    one_step(
        &mut paint,
        layer,
        "slide the object",
        |paint| drag_control(paint, "Slide", vec2(0.0, -60.0)),
        |paint| {
            let now = place(paint);
            assert_eq!(now.position[1], before.position[1], "on the ground's plane");
            assert!(
                (now.position[0] - before.position[0]).abs()
                    + (now.position[2] - before.position[2]).abs()
                    > 0.2,
                "{now:?}"
            );
        },
    );
}

#[test]
fn sue_paint_3d_figure_body_type_chart_and_ratio_shape_it_as_one_step_each() {
    let mut paint = PaintDriver::new("paint-3d-body");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let body = |paint: &PaintDriver| sue_paint::figure::Body::of(model(paint, layer));
    // A body type.
    one_step(
        &mut paint,
        layer,
        "body type",
        |paint| {
            let at = text_shown(paint, "Female").center();
            paint.drag(at, at, egui::PointerButton::Primary);
        },
        |paint| assert_eq!(body(paint).build, sue_paint::figure::Build::Female),
    );
    // The body shape chart: dragged to the fat side, the full body.
    one_step(
        &mut paint,
        layer,
        "body shape chart",
        |paint| drag_control(paint, "Body shape chart", vec2(40.0, 0.0)),
        |paint| assert!(body(paint).shape.0[0][0] > 0.2, "{:?}", body(paint).shape),
    );
    // The body part list: Arms picked, the chart shapes the arms alone.
    click_control(&mut paint, "Body part");
    paint.click_text("Arms");
    paint.settle(4);
    let whole = body(&paint).shape.0[0];
    one_step(
        &mut paint,
        layer,
        "arms on the chart",
        |paint| drag_control(paint, "Body shape chart", vec2(0.0, -40.0)),
        |paint| {
            let shape = body(paint).shape;
            assert!(shape.0[3][1] > 0.2, "more muscle on the arms: {shape:?}");
            assert_eq!(shape.0[0], whole, "the full body stays");
            assert_eq!(shape.0[4], [0.0, 0.0], "the legs stay");
        },
    );
    // Adjust head to body ratio with height: on, then a shorter figure
    // has a smaller ratio.
    click_control(&mut paint, "Adjust head to body ratio with height");
    assert!(body(&paint).follow);
    let heads = body(&paint).heads;
    one_step(
        &mut paint,
        layer,
        "height with the ratio",
        |paint| {
            let slider = control(paint, "Height");

            let from = slider.center();

            paint.drag(
                from,
                pos2(slider.left() + 2.0, from.y),
                egui::PointerButton::Primary,
            );
        },
        |paint| {
            let now = body(paint);
            assert!(now.height < 150.0, "shorter: {now:?}");
            assert!(now.heads < heads - 0.5, "the ratio follows: {}", now.heads);
            assert!((now.heads - sue_paint::figure::Body::heads_for(now.height)).abs() < 1e-3);
        },
    );
}

#[test]
fn sue_paint_3d_outline_width_draws_wider_lines() {
    let mut paint = PaintDriver::new("paint-3d-outline");
    let layer = new_3d(&mut paint, "layer.new.3d");
    let view = |paint: &PaintDriver| {
        sue_paint::three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap())
    };
    let ink = |paint: &PaintDriver| {
        pixels(paint, layer)
            .chunks(4)
            .filter(|pixel| pixel[3] > 0 && pixel[0] < 64)
            .count()
    };
    let thin = ink(&paint);
    let width = view(&paint).line_width;
    one_step(
        &mut paint,
        layer,
        "outline width",
        |paint| {
            let slider = control(paint, "Outline width");
            let from = slider.center();
            paint.drag(
                from,
                pos2(slider.right() - 2.0, from.y),
                egui::PointerButton::Primary,
            );
        },
        |paint| {
            assert!(
                view(paint).line_width > width * 2.0,
                "{}",
                view(paint).line_width
            )
        },
    );
    assert!(
        ink(&paint) > thin,
        "wider lines ink more: {thin} to {}",
        ink(&paint)
    );
}
