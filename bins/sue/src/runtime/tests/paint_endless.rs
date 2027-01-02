//! The endless canvas through the whole runtime: what is drawn far out and
//! what is drawn deep in are both there again, each in its place, and each
//! goes and comes back with undo and redo. The host here keeps the textures
//! it is given, so a test sees the pixels a person would see.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, Rect, TextureId, vec2};
use sue_core::clock::Instant;
use sue_paint::endless::{self, CELL, Cell, Kind, Knot, Line, World, fitted, store};
use sue_platform::TextureUpload;

use super::paint_crisp::{Real, real_frame};
use super::*;

type Textures = Arc<Mutex<HashMap<u64, ([u32; 2], u64, Vec<u8>)>>>;

/// A host that keeps what it is given.
struct Kept(Textures);

impl TextureUpload for Kept {
    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        _nearest: bool,
    ) -> Option<TextureId> {
        let mut textures = self.0.lock().unwrap();
        if channels == 4 && textures.get(&key).is_none_or(|had| had.1 != version) {
            textures.insert(key, (size, version, pixels.to_vec()));
        }
        Some(TextureId::User(key))
    }
}

/// What the canvas showed: straight pixels, one for each of the screen,
/// white where the canvas is not.
#[derive(Clone, PartialEq)]
pub(super) struct Sight {
    pub size: [usize; 2],
    pub pixels: Vec<[u8; 3]>,
}

impl Sight {
    pub fn at(&self, pos: Pos2) -> [u8; 3] {
        self.pixels[pos.y as usize * self.size[0] + pos.x as usize]
    }

    /// How many pixels in `area` are darker than half.
    pub fn dark(&self, area: Rect) -> usize {
        let mut out = 0;
        for y in area.top() as usize..area.bottom() as usize {
            for x in area.left() as usize..area.right() as usize {
                out += usize::from(self.pixels[y * self.size[0] + x][1] < 128);
            }
        }
        out
    }

    /// The largest difference to `other`, and how many pixels differ by
    /// more than `than`.
    pub fn unlike(&self, other: &Self, than: u8) -> (u8, usize) {
        let mut worst = (0, 0);
        for (a, b) in self.pixels.iter().zip(&other.pixels) {
            let by = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
            worst.0 = worst.0.max(by);
            worst.1 += usize::from(by > than);
        }
        worst
    }

    /// Saves it when `SUE_SHOT_DIR` names a folder.
    pub fn shot(&self, name: &str) {
        if let Some(dir) = std::env::var_os("SUE_SHOT_DIR") {
            let pixels: Vec<u8> = self
                .pixels
                .iter()
                .flat_map(|&[r, g, b]| [r, g, b, 255])
                .collect();
            let [w, h] = self.size.map(|v| v as u32);
            let bytes = sue_io::encode_png_rgba(w, h, &pixels).unwrap();
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                bytes,
            )
            .unwrap();
        }
    }
}

/// Sue Paint with an endless canvas in front, and what it shows.
pub(super) struct Eye {
    pub driver: PaintDriver,
    textures: Textures,
    pub area: Rect,
    pub middle: Pos2,
}

impl Eye {
    pub fn new(tag: &str) -> Self {
        Self::with(PaintDriver::new(tag))
    }

    /// With what is not saved kept on the disk.
    pub fn keeping(tag: &str) -> Self {
        let (runtime, root) = runtime(tag);
        std::fs::create_dir_all(&root).unwrap();
        Self::with(PaintDriver::with(runtime.remembering(true), root))
    }

    fn with(mut driver: PaintDriver) -> Self {
        // Edits are worked out beside the interface, as in Sue, and the
        // next step finds them done.
        sue_paint::wait_for_edits(sue_paint::Patience::NextStep);
        let textures = Textures::default();
        driver.textures = Some(Box::new(Kept(Arc::clone(&textures))));
        driver.command("file.new_endless");
        driver.command("subtool.pen.G-pen");
        driver.settle(6);
        let middle = paint_middle(&driver.runtime);
        Self {
            driver,
            textures,
            area: Rect::from_center_size(middle, vec2(720.0, 520.0)),
            middle,
        }
    }

    /// One frame; the canvas as it draws it.
    pub fn frame(&mut self, events: Vec<Event>) -> Sight {
        let driver = &mut self.driver;
        let raw = next_frame_input(&driver.ctx, events);
        driver.now += Duration::from_millis(16);
        let now = driver.now;
        let (runtime, textures) = (&mut driver.runtime, driver.textures.as_mut().unwrap());
        let output = driver
            .ctx
            .run_ui(raw, |ui| runtime.ui(ui, textures.as_mut(), now));
        driver.texts = text_rects(&output);
        let mut sight = Sight {
            size: [1440, 900],
            pixels: vec![[255; 3]; 1440 * 900],
        };
        let textures = self.textures.lock().unwrap();
        for shape in &output.shapes {
            if !shape.clip_rect.contains(self.middle) {
                continue;
            }
            let clip = shape.clip_rect.intersect(self.area);
            paint(&mut sight, &shape.shape, clip, &textures);
        }
        output.drop_without_applying_deltas();
        sight
    }

    /// Frames until nothing asks for another one, and what shows then.
    pub fn rest(&mut self) -> Sight {
        let began = Instant::now();
        let mut still = 0;
        while still < 6 {
            std::thread::sleep(Duration::from_millis(4));
            self.driver.step(Vec::new());
            let busy = self.driver.ctx.has_requested_repaint();
            still = if busy { 0 } else { still + 1 };
            assert!(began.elapsed() < Duration::from_secs(60), "never rests");
        }
        self.frame(Vec::new())
    }

    pub fn press(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Draws through `points`, an undo step more.
    pub fn stroke(&mut self, points: &[Pos2]) {
        let steps = self.driver.runtime.engine.history.depth();
        self.driver.step(vec![Event::PointerMoved(points[0])]);
        self.driver.step(vec![Self::press(points[0], true)]);
        for &at in &points[1..] {
            self.driver.step(vec![Event::PointerMoved(at)]);
        }
        let last = points[points.len() - 1];
        self.driver.step(vec![Self::press(last, false)]);
        assert_eq!(self.driver.runtime.engine.history.depth(), steps + 1);
    }

    /// Zooms by `times` at `at`, `steps` times.
    pub fn zoom(&mut self, at: Pos2, times: f32, steps: usize) {
        self.driver.step(vec![Event::PointerMoved(at)]);
        for _ in 0..steps {
            self.driver.step(vec![Event::Zoom(times)]);
        }
    }
}

/// Paints the pictures and plain meshes of `shape`.
fn paint(
    sight: &mut Sight,
    shape: &egui::Shape,
    clip: Rect,
    textures: &HashMap<u64, ([u32; 2], u64, Vec<u8>)>,
) {
    let mesh = match shape {
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                paint(sight, shape, clip, textures);
            }
            return;
        }
        egui::Shape::Mesh(mesh) => mesh,
        _ => return,
    };
    let texture = match mesh.texture_id {
        TextureId::User(key) => match textures.get(&key) {
            Some(texture) => Some(texture),
            None => return,
        },
        TextureId::Managed(_) => None,
    };
    for corners in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|at| mesh.vertices[corners[at] as usize]);
        let cross = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
        let whole = cross(a.pos, b.pos, c.pos);
        if whole == 0.0 {
            continue;
        }
        let around = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
        for y in around.top().max(0.0) as usize..(around.bottom().ceil().max(0.0) as usize).min(900)
        {
            for x in
                around.left().max(0.0) as usize..(around.right().ceil().max(0.0) as usize).min(1440)
            {
                let at = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                let share = [
                    cross(b.pos, c.pos, at),
                    cross(c.pos, a.pos, at),
                    cross(a.pos, b.pos, at),
                ]
                .map(|part| part / whole);
                if share.iter().any(|part| *part < -1e-4) || !clip.contains(at) {
                    continue;
                }
                let [mut r, mut g, mut b2, mut alpha] = a.color.to_array().map(f32::from);
                if let Some(([w, h], _, pixels)) = texture {
                    let u = a.uv.x * share[0] + b.uv.x * share[1] + c.uv.x * share[2];
                    let v = a.uv.y * share[0] + b.uv.y * share[1] + c.uv.y * share[2];
                    let px = sample(pixels, [*w, *h], [u, v]);
                    [r, g, b2, alpha] = [
                        px[0] * px[3] / 255.0,
                        px[1] * px[3] / 255.0,
                        px[2] * px[3] / 255.0,
                        px[3],
                    ];
                }
                let under = &mut sight.pixels[y * 1440 + x];
                let over = [r, g, b2];
                for (channel, over) in under.iter_mut().zip(over) {
                    *channel = (over + f32::from(*channel) * (1.0 - alpha / 255.0)).round() as u8;
                }
            }
        }
    }
}

/// The pixel at `[u, v]`, between the four around it.
fn sample(pixels: &[u8], [w, h]: [u32; 2], [u, v]: [f32; 2]) -> [f32; 4] {
    let (x, y) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
    let mut out = [0.0; 4];
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let at = [x.floor() as i64 + dx, y.floor() as i64 + dy];
        let share = (1.0 - (x - at[0] as f32).abs()) * (1.0 - (y - at[1] as f32).abs());
        let at = [
            at[0].clamp(0, i64::from(w) - 1) as usize,
            at[1].clamp(0, i64::from(h) - 1) as usize,
        ];
        for (channel, sum) in out.iter_mut().enumerate() {
            *sum += share * f32::from(pixels[(at[1] * w as usize + at[0]) * 4 + channel]);
        }
    }
    out
}

/// A wave of 60 moves around `middle`.
pub(super) fn wave(middle: Pos2, wide: f32) -> Vec<Pos2> {
    (0..=60)
        .map(|i| {
            let t = i as f32 / 60.0 - 0.5;
            middle + vec2(t * wide, (t * 14.0).sin() * wide * 0.12)
        })
        .collect()
}

#[test]
fn what_is_drawn_sixty_levels_apart_is_all_there() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-deep");
    let blank = eye.rest();
    let area = eye.area;
    assert_eq!(blank.dark(area), 0, "a white paper");

    // One line far out.
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    let out = eye.rest();
    out.shot("endless-1-out");
    let dark = out.dark(area);
    assert!(dark > 300, "the first line shows: {dark}");

    // Sixty levels further in, next to it, on a layer of its own.
    let at = middle + vec2(60.0, -15.0);
    assert_eq!(out.at(at), [255; 3], "nothing there yet");
    eye.zoom(at, 2.0, 60);
    let deep = eye.rest();
    assert_eq!(deep.dark(area), 0, "nothing near it down there");
    eye.driver.command("layer.new.vector");
    eye.stroke(&wave(middle, 300.0));
    let deep = eye.rest();
    deep.shot("endless-2-deep");
    let there = deep.dark(area);
    assert!(there.abs_diff(dark) < 20, "as large as the first: {there}");

    // Out again: the first is where it was, the second too small to see.
    eye.zoom(at, 0.5, 60);
    let again = eye.rest();
    again.shot("endless-3-out-again");
    let (most, many) = again.unlike(&out, 24);
    assert!(many < 40, "{many} pixels off by up to {most}");

    // With the first hidden, Fit goes down to the second.
    eye.driver.command("layer.select_below");
    eye.driver.command("layer.toggle.visible");
    eye.driver.command("view.fit");
    let found = eye.rest();
    found.shot("endless-4-found");
    assert!(found.dark(area) > dark, "all of the second, large");
    eye.driver.command("layer.toggle.visible");
    eye.driver.command("view.fit");
    let all = eye.rest();
    assert!(all.dark(area) > dark, "all of both is the first, large");
    let (_, many) = all.unlike(&found, 80);
    assert!(many < 200, "they were drawn the same: {many}");

    // Undo goes back over the second line to the first, and redo there.
    let steps = eye.driver.runtime.engine.history.depth();
    for _ in 0..4 {
        eye.driver.command("edit.undo");
    }
    assert!(eye.rest() == all, "without the second");
    eye.driver.command("edit.undo");
    assert_eq!(eye.rest().dark(area), 0, "without either");
    for _ in 0..5 {
        eye.driver.command("edit.redo");
    }
    assert_eq!(eye.driver.runtime.engine.history.depth(), steps);
    assert!(eye.rest() == all, "both are back");
    eye.driver.command("layer.toggle.visible");
    eye.driver.command("view.fit");
    let back = eye.rest();
    assert!(back == found, "the second too, as it was");
}

/// Saved, opened by another run and saved again: the same picture, and
/// the file's card shows the drawing instead of a blank page.
#[test]
fn a_saved_world_opens_as_it_was() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-save");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.zoom(middle, 2.0, 25);
    eye.driver.command("layer.new");
    eye.stroke(&wave(middle, 200.0));
    eye.driver.command("view.fit");
    let seen = eye.rest();
    assert!(seen.dark(eye.area) > 300);
    let title = |driver: &PaintDriver| {
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let applet = driver.runtime.applets.get(&paint).unwrap();
        applet.window_title(&driver.runtime.engine.world.arena)
    };
    let before = title(&eye.driver).unwrap();
    assert!(before.starts_with("Endless Canvas*"), "{before}");
    assert!(!before.contains("512"), "it has no size: {before}");

    let path = eye.driver.root.join("world.sue");
    std::fs::create_dir_all(&eye.driver.root).unwrap();
    eye.driver.runtime.save_project_to(&path).unwrap();
    eye.driver.settle(4);
    let after = title(&eye.driver).unwrap();
    assert!(!after.contains('*'), "saved: {after}");
    let bytes = std::fs::read(&path).unwrap();
    let card = sue_wm::files::thumbs::preview(&bytes, sue_wm::files::thumbs::SIDE).unwrap();
    let dark = card.pixels.chunks(4).filter(|px| px[1] < 128).count();
    assert!(dark > 200, "the card shows the drawing: {dark}");

    let mut other = Eye::keeping("endless-open");
    other.driver.runtime.open_project(&path, &bytes).unwrap();
    other.driver.settle(8);
    // The driver's own canvas was saved too, and is in front.
    other.driver.click_text("Endless Canvas");
    other.driver.command("view.fit");
    let opened = other.rest();
    seen.shot("endless-5-saved");
    opened.shot("endless-5-opened");
    let there = lines(&other.driver.runtime.engine.world.arena).len();
    let texts = &other.driver.texts;
    assert!(opened == seen, "{there} lines, as saved: {texts:?}");
    // And one can go on where one was.
    let steps = other.driver.runtime.engine.history.depth();
    other.stroke(&wave(middle + vec2(0.0, 120.0), 200.0));
    assert!(other.rest().dark(other.area) > seen.dark(eye.area));
    other.driver.command("edit.undo");
    assert_eq!(other.driver.runtime.engine.history.depth(), steps);
    assert!(other.rest() == seen);
}

/// A crash loses nothing that was kept: the journal has the lines too.
#[test]
fn unsaved_lines_come_back_after_a_crash() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::keeping("endless-crash");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.driver.runtime.autosave();
    eye.driver.runtime.wait_jobs();
    // What came after the first whole keep is in its journal.
    eye.zoom(middle, 2.0, 30);
    eye.stroke(&wave(middle, 200.0));
    eye.driver.runtime.autosave();
    eye.driver.runtime.wait_jobs();
    let kept = eye.driver.runtime.engine.world.arena.clone();
    // The driver would take its folder with it.
    let data = eye.driver.runtime.engine.paths.data_dir.clone();
    let gone = eye.driver.root.join("gone");
    let crashed = std::mem::replace(&mut eye.driver.root, gone);
    drop(eye);
    let (mut other, root) = runtime("endless-crash-next");
    other.engine.paths.data_dir = data;
    let mut other = other.remembering(true);
    let offered = other.work.unsaved().next().cloned().expect("offered");
    other.recover(&offered.id, &mut NoTextures, Instant::now());
    assert_eq!(lines(&kept).len(), 2);
    assert_eq!(lines(&other.engine.world.arena), lines(&kept));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&crashed);
}

/// The view as a PNG: what the screen shows, at its size and larger.
#[test]
fn the_view_is_exported_at_any_size() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-export");
    let folder = eye.driver.root.join("exports");
    std::fs::create_dir_all(&folder).unwrap();
    let engine = &mut eye.driver.runtime.engine;
    let there = sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
        "io.convert_dir",
        sue_rice::RiceValue::Text(folder.display().to_string()),
    ));
    engine.history.apply(&mut engine.world, there).unwrap();
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.zoom(middle, 1.3, 3);
    eye.driver.command("view.rotate_right");
    let seen = eye.rest();
    let mut sizes = Vec::new();
    for (choice, times) in [("1x", 1), ("2x", 2), ("4x", 4)] {
        eye.driver.command("file.export.png");
        eye.driver.settle(3);
        let texts = eye.driver.settle(2);
        let choice = texts.iter().find(|(text, _)| text.starts_with(choice));
        let choice = choice.expect("the size to choose").0.clone();
        eye.driver.click_text(&choice);
        eye.driver.settle(2);
        eye.driver.click_text("Export");
        eye.driver.settle(2);
        eye.driver.finish_exports();
        // With nobody to ask it goes to the folder for exports, beside
        // the one before it.
        let beside = match times {
            1 => String::new(),
            2 => " (2)".to_owned(),
            _ => " (3)".to_owned(),
        };
        let path = folder.join(format!("Endless Canvas{beside}.png"));
        let bytes = std::fs::read(&path).unwrap();
        let tile = sue_io::picture_ops::read_picture(&path, &bytes).unwrap();
        let [w, h] = [tile.width(), tile.height()];
        let dark = tile
            .bytes()
            .unwrap()
            .chunks(4)
            .filter(|px| px[1] < 128)
            .count();
        sizes.push((times, w, h, dark));
        if let Some(dir) = std::env::var_os("SUE_SHOT_DIR") {
            std::fs::copy(
                &path,
                std::path::Path::new(&dir).join(format!("view-{times}.png")),
            )
            .unwrap();
        }
    }
    let (_, w, h, dark) = sizes[0];
    assert!(w > 300 && h > 300, "{w} x {h}");
    let scale = eye.driver.ctx.pixels_per_point();
    let shown = seen.dark(eye.area) as f32 * scale * scale;
    assert!(
        (dark as f32 / shown - 1.0).abs() < 0.03,
        "{dark} for {shown}"
    );
    for (times, wide, high, many) in &sizes[1..] {
        assert_eq!([*wide, *high], [w * times, h * times]);
        let as_large = *many as f32 / (times * times) as f32 / dark as f32;
        assert!((as_large - 1.0).abs() < 0.02, "{times}x: {as_large}");
    }
}

/// All lines that show, in their order, and the cells they are in.
pub(super) fn lines(arena: &sue_core::Arena) -> Vec<(Cell, Line)> {
    let Some(picture) = arena
        .iter()
        .map(|(_, entity)| entity.id())
        .find(|id| endless::is_endless(arena, *id))
    else {
        return Vec::new();
    };
    let mut world = World::default();
    world.follow(arena, picture);
    let mut lines: Vec<_> = world
        .shown()
        .map(|(cell, line)| (cell.as_ref().clone(), line.as_ref().clone()))
        .collect();
    lines.sort_by_key(|(_, line)| line.order);
    lines
}

/// Every command there is, on an endless canvas: one that does not work
/// there changes nothing at all, and one that does can be undone with
/// every line as it was.
#[test]
fn no_command_harms_a_world() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let begin = || {
        let mut eye = Eye::new("endless-commands");
        let middle = eye.middle;
        eye.stroke(&wave(middle, 300.0));
        eye.zoom(middle, 2.0, 4);
        eye.stroke(&wave(middle, 200.0));
        eye.driver.settle(4);
        eye
    };
    let front = |eye: &Eye| {
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let runtime = &eye.driver.runtime;
        let arena = &runtime.engine.world.arena;
        let applet = runtime.applets.get(&paint)?;
        applet.focus().filter(|id| endless::is_endless(arena, *id))
    };
    let mut eye = begin();
    let world = lines(&eye.driver.runtime.engine.world.arena);
    assert_eq!(world.len(), 2);
    let names: Vec<&str> = sue_paint::registry()
        .iter()
        .map(|command| command.name)
        .collect();
    let (works, barred): (Vec<&str>, Vec<&str>) = names
        .into_iter()
        .partition(|name| sue_paint::works_on_endless(name));
    assert!(works.len() > 100 && barred.len() > 400, "{}", works.len());

    let state = |eye: &Eye| {
        let engine = &eye.driver.runtime.engine;
        (engine.world.arena.revision(), engine.history.depth())
    };
    let before = state(&eye);
    for name in &barred {
        eye.driver.command(name);
        assert_eq!(state(&eye), before, "{name} did something");
        assert!(eye.driver.runtime.pending_pick().is_none(), "{name} asks");
    }
    eye.driver.settle(4);
    assert_eq!(state(&eye), before);
    assert!(front(&eye).is_some());

    for name in works {
        let steps = eye.driver.runtime.engine.history.depth();
        eye.driver.command(name);
        eye.driver.settle(3);
        for _ in 0..2 {
            eye.driver
                .step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        }
        eye.driver.runtime.shell.close_about();
        eye.driver.runtime.shell.close_window();
        let depth = eye.driver.runtime.engine.history.depth();
        if front(&eye).is_none() || eye.driver.runtime.shell.hub_open() || depth < steps {
            // It went to another canvas or out of this one, or undid.
            let there = lines(&eye.driver.runtime.engine.world.arena);
            assert!(
                name == "edit.undo" || there.is_empty() || there == world,
                "{name} left other lines"
            );
            eye = begin();
            continue;
        }
        for _ in steps..depth {
            eye.driver.command("edit.undo");
        }
        eye.driver.settle(2);
        let there = lines(&eye.driver.runtime.engine.world.arena);
        assert!(there == world, "{name}: {} lines after it", there.len());
    }
}

/// Each tool that draws leaves its line as one step, in the color and of
/// the kind it should be; the others say that they do not work and leave
/// nothing.
#[test]
fn each_tool_does_its_part_on_an_endless_canvas() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-tools");
    let middle = eye.middle;
    let there = |eye: &Eye| lines(&eye.driver.runtime.engine.world.arena);
    // Round a loop, so that a figure and a fill both have an inside.
    let round: Vec<Pos2> = (0..=24)
        .map(|step| {
            let (sin, cos) = (step as f32 * 0.24).sin_cos();
            middle + vec2(cos * 120.0, sin * 90.0)
        })
        .collect();
    for (tool, kind) in [
        ("subtool.pencil.Pencil", Kind::Ink),
        ("subtool.brush.Gouache", Kind::Ink),
        ("subtool.airbrush.Soft", Kind::Ink),
        ("subtool.decoration.Chain", Kind::Ink),
        ("subtool.eraser.Hard", Kind::Erase),
        ("subtool.figure.Straight_Line", Kind::Ink),
        ("subtool.figure.Rectangle", Kind::Ink),
        ("subtool.figure.Ellipse", Kind::Ink),
        ("subtool.figure.Filled_Rectangle", Kind::Shape),
        ("subtool.figure.Filled_Ellipse", Kind::Shape),
        ("subtool.figure.Lasso_fill", Kind::Shape),
    ] {
        eye.driver.command(tool);
        eye.driver.settle(3);
        let before = there(&eye);
        eye.stroke(&round);
        let after = there(&eye);
        assert_eq!(after.len(), before.len() + 1, "{tool}");
        assert_eq!(after[..before.len()], before, "{tool}");
        assert_eq!(after[before.len()].1.kind, kind, "{tool}");
        eye.driver.command("edit.undo");
        assert!(there(&eye) == before, "{tool} undone");
        eye.driver.command("edit.redo");
        assert!(there(&eye) == after, "{tool} done again");
    }
    // A polyline has a click for each corner and ends with Enter.
    eye.driver.command("subtool.figure.Polyline");
    let before = there(&eye);
    for at in [round[0], round[8], round[16]] {
        eye.driver.step(vec![Event::PointerMoved(at)]);
        eye.driver.step(vec![Eye::press(at, true)]);
        eye.driver.step(vec![Eye::press(at, false)]);
        eye.driver.settle(20);
    }
    eye.driver
        .step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    assert_eq!(there(&eye).len(), before.len() + 1, "a polyline");
    // What cannot be done there leaves all as it was.
    let (before, steps) = (there(&eye), eye.driver.runtime.engine.history.depth());
    for tool in [
        "subtool.figure.Saturated_Line",
        "subtool.selection.Lasso",
        "subtool.operation.Select_layer",
        "subtool.fill.Refer_Other_Layers",
        "subtool.fill.Close_and_fill",
        "tool.pick.gradient",
        "tool.pick.text",
        "tool.pick.balloon",
        "tool.pick.frame",
        "tool.pick.ruler",
        "tool.move_layer",
        "tool.blend",
        "tool.auto_select",
        "subtool.correct_line.Remove_dust",
    ] {
        eye.driver.command(tool);
        eye.driver.settle(2);
        eye.driver.step(vec![Event::PointerMoved(round[0])]);
        eye.driver.step(vec![Eye::press(round[0], true)]);
        for at in &round[1..] {
            eye.driver.step(vec![Event::PointerMoved(*at)]);
        }
        eye.driver.step(vec![Eye::press(round[24], false)]);
        eye.driver.settle(3);
        let depth = eye.driver.runtime.engine.history.depth();
        assert_eq!((there(&eye) == before, depth), (true, steps), "{tool}");
    }
    // The Eyedropper takes the color of a line for the next one.
    let last = |eye: &Eye| there(eye).last().unwrap().1.color;
    let far = middle + vec2(-300.0, 200.0);
    eye.driver.command("subtool.figure.Filled_Rectangle");
    eye.stroke(&[far, far + vec2(80.0, 40.0)]);
    let black = last(&eye);
    eye.driver.command("color.swap");
    eye.stroke(&[far + vec2(200.0, 0.0), far + vec2(260.0, 40.0)]);
    assert_ne!(last(&eye), black);
    eye.rest();
    eye.driver.command("tool.eyedropper");
    let at = far + vec2(40.0, 20.0);
    eye.driver.step(vec![Event::PointerMoved(at)]);
    eye.driver.step(vec![Eye::press(at, true)]);
    eye.driver.step(vec![Eye::press(at, false)]);
    eye.driver.command("subtool.pen.G-pen");
    eye.stroke(&wave(middle, 200.0));
    assert_eq!(last(&eye), black);
    // The eraser that takes whole lines takes the one it is drawn over.
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(4);
    for _ in 0..2 {
        // The first time it goes, if it is behind another one.
        if eye.driver.rect_of("Erase up to intersection").is_none() {
            eye.driver.command("window.tool_property");
            eye.driver.settle(4);
        }
    }
    eye.driver.click_text("Erase up to intersection");
    eye.driver.settle(3);
    eye.driver.click_text("Whole line");
    eye.driver.settle(3);
    let before = there(&eye);
    let filled = before.len() - 3;
    eye.stroke(&[at, at + vec2(4.0, 2.0), at + vec2(8.0, 4.0)]);
    let mut left = before.clone();
    left.remove(filled);
    assert!(
        there(&eye) == left,
        "{} of {}",
        there(&eye).len(),
        before.len()
    );
    eye.driver.command("edit.undo");
    assert!(there(&eye) == before);
}

/// A view kept as a place is gone back to as it was, from far out and
/// from another place just as deep.
#[test]
fn a_kept_place_is_found_again() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-places");
    let middle = eye.middle;
    let kept = |eye: &Eye| {
        let arena = &eye.driver.runtime.engine.world.arena;
        let picture = arena.iter().map(|(_, entity)| entity.id());
        let picture = picture
            .into_iter()
            .find(|id| endless::is_endless(arena, *id))
            .unwrap();
        endless::places::kept(arena, picture)
    };
    let keep = |eye: &mut Eye| {
        eye.driver.command("view.places");
        eye.driver.settle(4);
        eye.driver.click_text("Keep This View");
        eye.driver.settle(3);
        eye.driver
            .step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        eye.driver.settle(3);
        eye.rest()
    };
    let go = |eye: &mut Eye, name: &str| {
        eye.driver.command("view.places");
        eye.driver.settle(4);
        eye.driver.click_text(name);
        eye.driver.settle(2);
        eye.driver.click_text("Go There");
        eye.driver.settle(3);
        eye.rest()
    };
    eye.stroke(&wave(middle, 500.0));
    eye.zoom(middle + vec2(-190.0, 30.0), 2.0, 60);
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("view.rotate_right");
    let one = keep(&mut eye);
    assert!(one.dark(eye.area) > 500, "a line shows there");
    eye.driver.command("view.fit");
    let all = eye.rest();
    assert!(all.unlike(&one, 60).1 > 500, "another view");
    eye.zoom(middle + vec2(210.0, -20.0), 2.0, 45);
    eye.stroke(&wave(middle + vec2(0.0, 90.0), 200.0));
    let two = keep(&mut eye);
    let names: Vec<String> = kept(&eye).into_iter().map(|spot| spot.name).collect();
    assert_eq!(names, ["Place 1", "Place 2"]);
    for (name, seen) in [("Place 1", &one), ("Place 2", &two), ("Place 1", &one)] {
        let now = go(&mut eye, name);
        let (worst, many) = now.unlike(seen, 24);
        assert!(many < 40, "{name}: {many} pixels, {worst} at most");
    }
    // Kept with the drawing, a step each.
    eye.driver.command("edit.undo");
    assert_eq!(kept(&eye).len(), 1);
    eye.driver.command("edit.redo");
    assert_eq!(kept(&eye).len(), 2);
    // Another name for one, and the other one gone.
    eye.driver.command("view.places");
    eye.driver.settle(4);
    eye.driver.click_text("Place 2");
    eye.driver.settle(2);
    let field = eye.driver.texts.iter().rev();
    let field = field.filter(|(text, _)| text == "Place 2").count();
    assert!(field > 1, "its name is ready to be typed over");
    eye.driver
        .step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
}

/// Zoom Movie flies from one kept place to another and writes a movie of
/// it, which shows at its start and end what the two views show.
#[test]
fn a_flight_between_two_places_is_written_as_a_movie() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-movie");
    let folder = eye.driver.root.join("exports");
    std::fs::create_dir_all(&folder).unwrap();
    let engine = &mut eye.driver.runtime.engine;
    let there = sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
        "io.convert_dir",
        sue_rice::RiceValue::Text(folder.display().to_string()),
    ));
    engine.history.apply(&mut engine.world, there).unwrap();
    let middle = eye.middle;
    let keep = |eye: &mut Eye| {
        eye.driver.command("view.places");
        eye.driver.settle(4);
        eye.driver.click_text("Keep This View");
        eye.driver.settle(3);
        eye.driver
            .step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        eye.driver.settle(3);
    };
    eye.stroke(&wave(middle, 500.0));
    keep(&mut eye);
    eye.zoom(middle + vec2(-60.0, 10.0), 2.0, 6);
    eye.stroke(&wave(middle, 300.0));
    keep(&mut eye);
    let steps = eye.driver.runtime.engine.history.depth();

    eye.driver.command("view.places");
    eye.driver.settle(4);
    eye.driver.click_text("Zoom Movie...");
    let texts = eye.driver.settle(4);
    for text in ["Zoom Movie", "Place 1", "Place 2", "Export"] {
        assert!(texts.iter().any(|(there, _)| there == text), "{text}");
    }
    eye.driver.click_text("Export");
    eye.driver.settle(2);
    eye.driver.finish_exports();
    let made: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    let [path] = made.as_slice() else {
        panic!("one movie: {made:?}");
    };
    assert_eq!(path.file_stem().unwrap(), "Endless Canvas");
    let bytes = std::fs::metadata(path).unwrap().len();
    assert!(bytes > 20_000, "{bytes} bytes");
    assert_eq!(eye.driver.runtime.engine.history.depth(), steps);
    if let Some(dir) = std::env::var_os("SUE_SHOT_DIR") {
        let to = std::path::Path::new(&dir).join("zoom");
        std::fs::copy(path, to.with_extension(path.extension().unwrap())).unwrap();
    }
}

/// Two fingers on the glass zoom about the place between them, also while
/// a line was begun by the first of them.
#[test]
fn two_fingers_zoom_an_endless_canvas_and_leave_no_line() {
    let mut eye = Eye::new("endless-fingers");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.rest();
    let there = |eye: &Eye| lines(&eye.driver.runtime.engine.world.arena);
    let world = there(&eye);
    let touch = |id: u64, phase, pos| Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    };
    let steps = eye.driver.runtime.engine.history.depth();
    let zoom = |eye: &Eye| {
        let texts = eye.driver.texts.iter();
        texts
            .filter_map(|(text, _)| text.strip_suffix('%')?.replace(',', "").parse::<f32>().ok())
            .fold(0.0, f32::max)
    };
    let before = zoom(&eye);
    let at = |far: f32| [middle - vec2(far, 0.0), middle + vec2(far, 0.0)];
    let [a, b] = at(40.0);
    eye.driver.step(vec![
        touch(1, egui::TouchPhase::Start, a),
        Event::PointerMoved(a),
        Eye::press(a, true),
    ]);
    eye.driver.step(vec![touch(2, egui::TouchPhase::Start, b)]);
    for step in 1..=12 {
        let [a, b] = at(40.0 + step as f32 * 20.0);
        eye.driver.step(vec![
            touch(1, egui::TouchPhase::Move, a),
            Event::PointerMoved(a),
            touch(2, egui::TouchPhase::Move, b),
        ]);
    }
    let [a, b] = at(280.0);
    eye.driver.step(vec![
        touch(2, egui::TouchPhase::End, b),
        touch(1, egui::TouchPhase::End, a),
        Eye::press(a, false),
    ]);
    eye.rest();
    let depth = eye.driver.runtime.engine.history.depth();
    assert!(there(&eye) == world && depth == steps, "no line came of it");
    let after = zoom(&eye);
    assert!(after > before * 4.0, "{before} % to {after} %");
}

/// A layer's copy has lines of its own, and goes with them.
#[test]
fn a_copied_layer_has_its_own_lines() {
    let mut eye = Eye::new("endless-copy");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.zoom(middle, 2.0, 4);
    eye.stroke(&wave(middle, 200.0));
    let arena = |eye: &Eye| eye.driver.runtime.engine.world.arena.clone();
    let one = arena(&eye);
    eye.driver.command("layer.duplicate");
    let two = lines(&arena(&eye));
    assert_eq!(two.len(), 4);
    // The copy is in front now: a line more goes to it alone.
    eye.stroke(&wave(middle + vec2(0.0, 40.0), 200.0));
    assert_eq!(lines(&arena(&eye)).len(), 5);
    eye.driver.command("layer.delete");
    eye.driver.settle(2);
    let there = arena(&eye);
    assert_eq!(lines(&there), lines(&one));
    assert_eq!(there.iter().count(), one.iter().count(), "no cell is left");
    eye.driver.command("edit.undo");
    assert_eq!(lines(&arena(&eye)).len(), 5);
}

/// Beside another canvas it shows all of its drawing, not a blank page.
#[test]
fn beside_another_canvas_it_shows_its_drawing() {
    let room = |eye: &Eye| {
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let applet = eye.driver.runtime.applets.get(&paint).unwrap();
        applet.notice_room().unwrap()
    };
    let mut eye = Eye::new("endless-beside");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("file.new_endless");
    let full = room(&eye);
    assert_eq!(eye.rest().dark(eye.area), 0, "the new one is empty");
    eye.driver.command("window.tile");
    eye.rest();
    // The rest of the canvas area is the others' (the driver's own empty
    // canvas has a part of it too).
    let own = room(&eye);
    assert!(own.width() * own.height() < full.width() * full.height() * 0.8);
    let mut dark = 0;
    for x in 0..6 {
        for y in 0..6 {
            let at = full.lerp_inside(vec2(x as f32 + 0.5, y as f32 + 0.5) / 6.0);
            if own.contains(at) {
                continue;
            }
            (eye.middle, eye.area) = (at, Rect::from_center_size(at, full.size() / 6.0));
            dark += eye.frame(Vec::new()).dark(eye.area);
        }
    }
    assert!(dark > 300, "the drawing shows beside: {dark}");
}

/// 100,000 lines over many levels, some places full of them; 20,000 that
/// go as those of `like` do if there are any.
pub(super) fn many(levels: u32, like: &[Line]) -> HashMap<Cell, Vec<Line>> {
    let mut chance = 5_u64;
    let mut next = || {
        chance = chance
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (chance >> 40) as f64 / f64::from(1 << 24)
    };
    let mut lines: HashMap<Cell, Vec<Line>> = HashMap::new();
    let count = if like.is_empty() { 100_000 } else { 20_000 };
    for order in 0..count {
        let mut cell = Cell::new(0, 0, 0);
        for step in 0..(next() * f64::from(levels)) as i64 {
            let by = [i64::from(step % 2 == 0), i64::from(step % 3 == 0)];
            cell = cell.below(1).beside(by);
        }
        let cell = cell.beside([(next() * 4.0) as i64 - 1, (next() * 4.0) as i64 - 1]);
        let (x, y, long) = (next() * CELL, next() * CELL, 10.0 + next() * 200.0);
        if !like.is_empty() {
            let mut line = like[order as usize % like.len()].clone();
            line.order = order;
            line.color = [next() as f32, next() as f32, 0.5];
            let first = line.knots[0].at;
            for knot in &mut line.knots {
                knot.at = [knot.at[0] - first[0] + x, knot.at[1] - first[1] + y];
            }
            let (cell, line) = store::settled(&cell, line);
            lines.entry(cell).or_default().push(line);
            continue;
        }
        let (turn, bow) = (next() * 6.3, next() * 3.0 - 1.5);
        let path: Vec<Knot> = (0..24)
            .map(|at| {
                let t = f64::from(at) / 23.0;
                let way = turn + bow * t;
                Knot::new(
                    [x + long * t * way.cos(), y + long * t * way.sin()],
                    1.0 + 3.0 * t,
                )
            })
            .collect();
        let (cell, line) = store::settled(
            &cell,
            Line {
                order,
                part: 0,
                kind: Kind::Ink,
                color: [next() as f32, next() as f32, 0.5],
                opacity: 1.0,
                hardness: 1.0,
                brushed: None,
                knots: fitted(&path),
            },
        );
        lines.entry(cell).or_default().push(line);
    }
    lines
}

/// What a world of 100,000 lines costs on a canvas of about 1920 by 1080:
/// the longest frame of opening, zooming, moving, drawing and undoing, and
/// how long until all is sharp. Run it as on a computer of two cores
/// (`SUE_CORES=2`, bound to two of them, `--ignored --nocapture
/// endless_cost`); `SUE_ENDLESS_LEVELS=1` puts all of them in one place,
/// and `SUE_ENDLESS_BRUSHES=pencil.Pencil,brush.Gouache` has them, and what
/// is drawn, painted with those brushes.
#[test]
#[ignore = "a benchmark: prints what an endless canvas costs"]
fn endless_cost() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    // As the window's own loop does.
    sue_platform::serve_interface_first();
    let gpu = sue_platform::GpuContext::quick_for_tests().expect("a graphics card");
    let levels = std::env::var("SUE_ENDLESS_LEVELS").ok();
    let levels = levels.and_then(|v| v.parse().ok()).unwrap_or(40);
    let (runtime, root) = runtime("endless-cost");
    std::fs::create_dir_all(&root).unwrap();
    let mut driver = PaintDriver::with(runtime.remembering(true), root);
    let command = |driver: &mut PaintDriver, command: &str| {
        let request = ShellRequest::AppletCommand {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            command: command.to_owned(),
        };
        driver.runtime.request(request, &mut NoTextures, driver.now);
    };
    driver.command("file.new_endless");
    driver.command("subtool.pen.G-pen");
    driver.settle(4);
    let brushes = std::env::var("SUE_ENDLESS_BRUSHES").unwrap_or_default();
    let brushes: Vec<String> = (brushes.split(',').filter(|name| !name.is_empty()))
        .map(|name| format!("subtool.{name}"))
        .collect();
    for name in &brushes {
        command(&mut driver, name);
        let points = wave(paint_middle(&driver.runtime), 200.0);
        driver.step(vec![Event::PointerMoved(points[0])]);
        driver.step(vec![Eye::press(points[0], true)]);
        for at in &points {
            driver.step(vec![Event::PointerMoved(*at)]);
        }
        driver.step(vec![Eye::press(points[60], false)]);
        driver.settle(4);
    }
    let like: Vec<Line> = (lines(&driver.runtime.engine.world.arena).into_iter())
        .map(|(_, line)| line)
        .collect();
    let mut host = Real::new(&gpu);
    // What people get: no frame waits for an edit.
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    // The frames so far went nowhere: this painter starts with its own.
    driver.ctx = egui::Context::default();
    for _ in 0..60 {
        real_frame(&mut driver, &mut host, Vec::new());
    }
    println!(
        "on {}, {} cores, {levels} levels",
        gpu.adapter_label(),
        sue_core::cores()
    );
    let ms = |time: Duration| format!("{:.1}", time.as_secs_f64() * 1000.0);
    // Frames with what `events` has for them, then until all is there or
    // `SUE_ENDLESS_WAIT` seconds are over.
    let longest = std::env::var("SUE_ENDLESS_WAIT").ok();
    let longest = longest.and_then(|v| v.parse().ok()).unwrap_or(60);
    let longest = Duration::from_secs(longest);
    let mut run = |driver: &mut PaintDriver, name: &str, events: Vec<Vec<Event>>| {
        let began = Instant::now();
        let mut frames: Vec<Duration> = Vec::new();
        for events in events {
            frames.push(real_frame(driver, &mut host, events));
        }
        let (moved, mut still, mut sharp) = (began.elapsed(), 0, began.elapsed());
        while still < 20 && began.elapsed() < moved + longest {
            frames.push(real_frame(driver, &mut host, Vec::new()));
            if driver.ctx.has_requested_repaint() {
                (still, sharp) = (0, began.elapsed());
            } else {
                still += 1;
            }
        }
        frames.sort();
        let count = frames.len();
        println!(
            "{name}: longest frame {} ms, 99 of 100 under {}, half under {}; sharp {} ms after it ended",
            ms(frames[count - 1]),
            ms(frames[count * 99 / 100]),
            ms(frames[count / 2]),
            ms(sharp.saturating_sub(moved))
        );
    };
    run(&mut driver, "an empty one, at rest", vec![Vec::new(); 60]);
    let lines = many(levels, &like);
    let arena = &driver.runtime.engine.world.arena;
    let layer = arena
        .iter()
        .map(|(_, entity)| entity.id())
        .find(|id| endless::is_endless(arena, *id))
        .into_iter()
        .flat_map(|picture| sue_model::picture::layers(arena, picture))
        .find(|layer| store::takes_lines(arena, *layer))
        .expect("a layer");
    let mut edit = sue_paint::doc::Edit::new("Lines");
    for (cell, lines) in &lines {
        edit = store::add(edit, layer, None, cell, lines).0;
    }
    let engine = &mut driver.runtime.engine;
    let edit = sue_wm::ArenaEdit(edit);
    engine.history.apply(&mut engine.world, edit).unwrap();
    let count: usize = lines.values().map(Vec::len).sum();
    println!("{count} lines in {} cells", lines.len());
    drop(lines);
    run(&mut driver, "read and shown", Vec::new());
    command(&mut driver, "view.fit");
    run(&mut driver, "all of it (Fit)", Vec::new());
    let middle = paint_middle(&driver.runtime);
    let at = |x: f32, y: f32| middle + vec2(x, y);
    let zoom = |times: f32, count: usize| -> Vec<Vec<Event>> {
        std::iter::once(vec![Event::PointerMoved(at(7.0, 11.0))])
            .chain((0..count).map(|_| vec![Event::Zoom(times)]))
            .collect()
    };
    // `SUE_ENDLESS_DRAW=1`: only the drawing; `SUE_ENDLESS_PICK=1`: only
    // lines in the hand.
    let only = |name: &str| std::env::var_os(name).is_some();
    let all = !only("SUE_ENDLESS_DRAW") && !only("SUE_ENDLESS_ZOOM");
    if all {
        command(&mut driver, "select.all");
        run(&mut driver, "all lines picked", Vec::new());
        let drag = |from: Pos2, by: egui::Vec2| {
            let mut events = vec![
                vec![Event::PointerMoved(from)],
                vec![Eye::press(from, true)],
            ];
            events.extend((1..=120).map(|step| {
                let at = from + by * (step as f32 / 120.0);
                vec![Event::PointerMoved(at)]
            }));
            events.push(vec![Eye::press(from + by, false)]);
            events
        };
        run(
            &mut driver,
            "all lines moved",
            drag(at(30.0, 40.0), vec2(90.0, 30.0)),
        );
        run(
            &mut driver,
            "and back",
            drag(at(80.0, 60.0), vec2(-90.0, -30.0)),
        );
        for name in ["edit.undo", "edit.undo", "select.none"] {
            command(&mut driver, name);
            run(&mut driver, name, Vec::new());
        }
        let from = at(-140.0, -90.0);
        let click = vec![vec![Eye::press(from, true)], vec![Eye::press(from, false)]];
        run(&mut driver, "a line picked", click);
        run(&mut driver, "a line moved", drag(from, vec2(60.0, 20.0)));
        command(&mut driver, "edit.undo");
        run(&mut driver, "edit.undo", Vec::new());
    }
    if only("SUE_ENDLESS_PICK") {
        return;
    }
    if all {
        run(&mut driver, "zooming in for 4 s", zoom(1.06, 240));
        run(&mut driver, "zooming out for 4 s", zoom(1.0 / 1.06, 240));
        run(&mut driver, "zooming in for 1 s", zoom(1.06, 60));
        let wheel = |x: f32| Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(x, 6.0),
            modifiers: Modifiers::ALT,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        let there = (0..180).map(|step| vec![wheel(if step < 90 { 24.0 } else { -24.0 })]);
        run(&mut driver, "moving the view for 3 s", there.collect());
    }
    let usual = [
        ("a line", "subtool.pen.G-pen"),
        ("an eraser line", "tool.eraser"),
    ];
    let given = brushes.iter().map(|name| (&name[8..], name.as_str()));
    for (name, tool) in usual.into_iter().chain(given) {
        command(&mut driver, tool);
        let points = wave(middle, 500.0);
        let mut stroke = vec![
            vec![Event::PointerMoved(points[0])],
            vec![Eye::press(points[0], true)],
        ];
        for pair in points.windows(2) {
            stroke.push(vec![Event::PointerMoved(pair[0].lerp(pair[1], 0.5))]);
            stroke.push(vec![Event::PointerMoved(pair[1])]);
        }
        stroke.push(vec![Eye::press(points[points.len() - 1], false)]);
        run(&mut driver, name, stroke);
    }
    for name in ["edit.undo", "edit.redo", "edit.undo"]
        .into_iter()
        .filter(|_| all)
    {
        command(&mut driver, name);
        run(&mut driver, name, Vec::new());
    }
    // One that never lifts, and the largest brush.
    let scribble = |turns: f32, count: usize| {
        let at = |step: usize| {
            let t = step as f32 / count as f32;
            let (sin, cos) = (t * turns * std::f32::consts::TAU).sin_cos();
            middle + vec2(cos * 420.0 * (0.4 + t), sin * 300.0 * (0.4 + t))
        };
        let mut stroke = vec![
            vec![Event::PointerMoved(at(0))],
            vec![Eye::press(at(0), true)],
        ];
        stroke.extend((1..=count).map(|step| vec![Event::PointerMoved(at(step))]));
        stroke.push(vec![Eye::press(at(count), false)]);
        stroke
    };
    // One that goes on while the view zooms, 9 levels in and out again.
    let zoomed = |times: f32| {
        let mut stroke = scribble(16.0, 600);
        for (at, events) in stroke[2..].iter_mut().enumerate().take(600) {
            let out = at / 150 % 2 == 1;
            events.push(Event::Zoom(if out { 1.0 / times } else { times }));
        }
        stroke
    };
    let usual = [
        ("subtool.pen.G-pen", "a line"),
        ("tool.pick.airbrush", "a soft one"),
        ("tool.eraser", "an eraser line"),
    ];
    let given = brushes.iter().map(|name| (name.as_str(), &name[8..]));
    for (tool, name) in usual.into_iter().chain(given) {
        command(&mut driver, tool);
        run(
            &mut driver,
            &format!("{name} while zooming"),
            zoomed(1.0425),
        );
    }
    if only("SUE_ENDLESS_ZOOM") {
        return;
    }
    command(&mut driver, "subtool.pen.G-pen");
    run(&mut driver, "a scribble of 15 s", scribble(20.0, 900));
    // Each press is a fifth more, from 10 px and from 100.
    for (tool, name, presses) in [
        ("subtool.pen.G-pen", "a line 220 px wide", 17),
        ("subtool.pen.G-pen", "one 2000 px wide", 13),
        ("tool.pick.airbrush", "a soft one", 0),
        ("tool.pick.airbrush", "a soft one 5 times as wide", 9),
    ] {
        command(&mut driver, tool);
        for _ in 0..presses {
            command(&mut driver, "brush.bigger");
        }
        run(&mut driver, name, scribble(1.0, 90));
    }
    // Keeping the work, with the pen down meanwhile, saving and opening.
    command(&mut driver, "tool.eraser");
    for name in ["the whole work", "what is new"] {
        let began = Instant::now();
        driver.runtime.autosave();
        let asked = began.elapsed();
        let doing = format!("a line while {name} is kept");
        run(&mut driver, &doing, scribble(1.0, 90));
        driver.runtime.wait_jobs();
        println!("asked for in {} ms", ms(asked));
    }
    let path = driver.root.join("large.sue");
    let began = Instant::now();
    driver.runtime.save_project_to(&path).unwrap();
    let saved = began.elapsed();
    let bytes = std::fs::read(&path).unwrap();
    let mut other = PaintDriver::new("endless-cost-open");
    let began = Instant::now();
    other.runtime.open_project(&path, &bytes).unwrap();
    println!(
        "saved in {} ms, {:.1} MB, opened in {} ms",
        ms(saved),
        bytes.len() as f64 / 1e6,
        ms(began.elapsed())
    );
}
