//! The endless canvas through the whole runtime: what is drawn far out and
//! what is drawn deep in are both there again, each in its place, and each
//! goes and comes back with undo and redo. The host here keeps the textures
//! it is given, so a test sees the pixels a person would see.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, Rect, TextureId, vec2};
use sue_core::clock::Instant;
use sue_platform::TextureUpload;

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
    fn dark(&self, area: Rect) -> usize {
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
    fn unlike(&self, other: &Self, than: u8) -> (u8, usize) {
        let mut worst = (0, 0);
        for (a, b) in self.pixels.iter().zip(&other.pixels) {
            let by = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
            worst.0 = worst.0.max(by);
            worst.1 += usize::from(by > than);
        }
        worst
    }

    /// Saves it when `SUE_SHOT_DIR` names a folder.
    fn shot(&self, name: &str) {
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
    fn keeping(tag: &str) -> Self {
        let (runtime, root) = runtime(tag);
        std::fs::create_dir_all(&root).unwrap();
        Self::with(PaintDriver::with(runtime.remembering(true), root))
    }

    fn with(mut driver: PaintDriver) -> Self {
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
fn wave(middle: Pos2, wide: f32) -> Vec<Pos2> {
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
    eye.driver.command("layer.new");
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
fn lines(arena: &sue_core::Arena) -> Vec<(sue_paint::endless::Cell, sue_paint::endless::Line)> {
    let Some(picture) = arena
        .iter()
        .map(|(_, entity)| entity.id())
        .find(|id| sue_paint::endless::is_endless(arena, *id))
    else {
        return Vec::new();
    };
    let mut world = sue_paint::endless::World::default();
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
        applet
            .focus()
            .filter(|id| sue_paint::endless::is_endless(arena, *id))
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
    assert_eq!(front(&eye).is_some(), true);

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
