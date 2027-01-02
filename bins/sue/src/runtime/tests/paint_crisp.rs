//! View, Sharp Vector Lines through the whole runtime: closer than 100 %
//! the lines of vector layers show as sharp as the screen a moment after
//! the view rests, on the processor's canvas, the graphics card's and that
//! of a very large picture. What is drawn over them shows at once, and
//! undo brings them back. The host here keeps the textures it is given
//! and shows the finer parts by the rule of the real one: only where the
//! picture still shows what a part was made of.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, TextureId, vec2};
use sue_core::clock::Instant;
use sue_platform::{CanvasGpu, FinerView, GpuCanvas, GpuContext, TextureUpload};

use super::*;

/// A finer part as it was handed over.
#[derive(Clone, PartialEq)]
struct Part {
    key: u64,
    core: [u32; 4],
    rect: [u32; 4],
    cells: Vec<[u32; 2]>,
    detail: Vec<u8>,
}

/// What the last frame showed.
#[derive(Clone, Default)]
struct Seen {
    picture: Option<TextureId>,
    origin: u32,
    corners: [Pos2; 4],
    clip: Option<egui::Rect>,
    size: [u32; 2],
    parts: Vec<Part>,
    /// How often parts were handed over since this was last set to 0.
    asked: usize,
}

type Texture = ([u32; 2], u64, Vec<u8>);

/// A host that keeps what it is given.
struct Watch {
    gpu: Option<(GpuContext, GpuCanvas)>,
    textures: Arc<Mutex<HashMap<u64, Texture>>>,
    seen: Arc<Mutex<Seen>>,
}

impl TextureUpload for Watch {
    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        _nearest: bool,
    ) -> Option<TextureId> {
        let mut textures = self.textures.lock().unwrap();
        if channels == 4 && textures.get(&key).is_none_or(|had| had.1 != version) {
            textures.insert(key, (size, version, pixels.to_vec()));
        }
        Some(TextureId::User(key))
    }

    fn canvas_gpu(&mut self) -> Option<&mut dyn CanvasGpu> {
        self.gpu
            .as_mut()
            .map(|(_, canvas)| canvas as &mut dyn CanvasGpu)
    }

    fn canvas_gpu_suits(&self) -> Option<bool> {
        self.gpu.as_ref().map(|_| true)
    }

    fn canvas_texture(
        &mut self,
        canvas: u64,
        _changed: Option<&[[u32; 4]]>,
        _nearest: bool,
    ) -> Option<TextureId> {
        self.gpu.is_some().then_some(TextureId::User(canvas))
    }

    fn draws_finer(&self) -> bool {
        true
    }

    fn finer(&mut self, view: &FinerView<'_>) -> (Option<egui::Shape>, bool) {
        let mut seen = self.seen.lock().unwrap();
        let asked = seen.asked + 1;
        *seen = Seen {
            picture: Some(view.picture),
            origin: view.origin,
            corners: view.corners,
            clip: Some(view.clip),
            size: view.size,
            parts: view
                .parts
                .iter()
                .map(|part| Part {
                    key: part.key,
                    core: part.core,
                    rect: part.rect,
                    cells: part.cells.to_vec(),
                    detail: part.detail.to_vec(),
                })
                .collect(),
            asked,
        };
        (None, false)
    }
}

/// Which way the canvas is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Processor,
    Card,
    /// A picture of more than 16 million pixels: only a window of it.
    Large,
}

/// Sue Paint with a new picture, a vector layer on it and one wave drawn
/// there with the G-pen, seen at 100 %.
struct Bench {
    driver: PaintDriver,
    textures: Arc<Mutex<HashMap<u64, Texture>>>,
    seen: Arc<Mutex<Seen>>,
    middle: Pos2,
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Bench {
    /// `None` without a graphics card where one is asked for.
    fn new(way: Way) -> Option<Self> {
        let gpu = if way == Way::Card {
            match GpuContext::quick_for_tests() {
                Ok(gpu) => {
                    println!("sharp lines on {}", gpu.adapter_label());
                    let canvas = GpuCanvas::new(&gpu);
                    Some((gpu, canvas))
                }
                Err(error) => {
                    println!("skipped on the GPU: {error}");
                    return None;
                }
            }
        } else {
            None
        };
        let (mut runtime, root) = runtime(&format!("paint-crisp-{way:?}"));
        let on = if way == Way::Card { "on" } else { "off" };
        let set = sue_rice::RiceValue::Text(on.to_owned());
        let rice = &mut runtime.engine.world.rice;
        rice.set(sue_paint::GPU_COMPOSITING, set).unwrap();
        let [width, height] = match way {
            Way::Processor => [900, 700],
            Way::Card => [2400, 1800],
            Way::Large => [5000, 4000],
        };
        last_canvas(&root, width, height);
        let mut driver = PaintDriver::with(runtime, root);
        let (textures, seen) = <(Arc<Mutex<HashMap<_, _>>>, Arc<Mutex<Seen>>)>::default();
        driver.textures = Some(Box::new(Watch {
            gpu,
            textures: Arc::clone(&textures),
            seen: Arc::clone(&seen),
        }));
        driver.command("layer.new.vector");
        driver.command("view.actual");
        driver.command("subtool.pen.G-pen");
        driver.settle(6);
        let middle = paint_middle(&driver.runtime);
        let mut bench = Self {
            driver,
            textures,
            seen,
            middle,
        };
        if way == Way::Card {
            let began = Instant::now();
            while !sue_paint::canvas_compositing().contains("GPU") {
                assert!(
                    began.elapsed() < Duration::from_secs(240),
                    "the GPU shows the picture: {}",
                    sue_paint::canvas_compositing()
                );
                bench.driver.settle(1);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        bench.stroke(&wave(middle));
        Some(bench)
    }

    /// Draws `points` and waits until the stroke is in history.
    fn stroke(&mut self, points: &[Pos2]) {
        let steps = self.driver.runtime.engine.history.depth();
        self.driver.step(vec![Event::PointerMoved(points[0])]);
        self.driver.step(vec![button(points[0], true)]);
        for &at in &points[1..] {
            self.driver.step(vec![Event::PointerMoved(at)]);
        }
        self.lift(*points.last().unwrap(), steps);
    }

    fn lift(&mut self, at: Pos2, steps: usize) {
        self.driver.step(vec![button(at, false)]);
        let began = Instant::now();
        while self.driver.runtime.engine.history.depth() == steps {
            assert!(began.elapsed() < Duration::from_secs(60), "never landed");
            self.driver.step(Vec::new());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// One frame; what it showed.
    fn frame(&mut self) -> Seen {
        self.seen.lock().unwrap().asked = 0;
        self.driver.step(Vec::new());
        let seen = self.seen.lock().unwrap().clone();
        if seen.asked == 0 {
            return Seen::default();
        }
        seen
    }

    /// Frames until the sharp parts have been the same for a while.
    fn rest(&mut self) -> Seen {
        let began = Instant::now();
        let mut last = self.frame();
        let mut same = 0;
        while same < 25 {
            std::thread::sleep(Duration::from_millis(4));
            let next = self.frame();
            let keys = |seen: &Seen| seen.parts.iter().map(|part| part.key).collect::<Vec<_>>();
            same = if keys(&next) == keys(&last) {
                same + 1
            } else {
                0
            };
            last = next;
            assert!(began.elapsed() < Duration::from_secs(60), "never rests");
        }
        last
    }

    /// The pixels of the picture's texture, and their size.
    fn texture(&mut self, seen: &Seen) -> ([u32; 2], Vec<u8>) {
        let Some(TextureId::User(key)) = seen.picture else {
            panic!("the picture has a texture");
        };
        if let Some((size, _, pixels)) = self.textures.lock().unwrap().get(&key) {
            return (*size, pixels.clone());
        }
        let gpu = self.driver.textures.as_mut().unwrap().canvas_gpu();
        let [width, height] = seen.size;
        let pixels = gpu.unwrap().read(key, [0, 0, width, height]).unwrap();
        (seen.size, pixels)
    }

    /// How many pixels of the parts have finer ones, and how many of those
    /// the picture shows otherwise by now, so that they stay away.
    fn count(&mut self, seen: &Seen) -> [usize; 2] {
        let ([width, height], pixels) = self.texture(seen);
        let mut out = [0; 2];
        for part in &seen.parts {
            let across = part.rect[2] - part.rect[0];
            for y in part.core[1]..part.core[3] {
                for x in part.core[0]..part.core[2] {
                    let at = (y - part.rect[1]) * across + x - part.rect[0];
                    let [color, block] = part.cells[at as usize];
                    if block == 0 {
                        continue;
                    }
                    let at = [(x + seen.origin) % width, (y + seen.origin) % height];
                    let at = (at[1] * width + at[0]) as usize * 4;
                    let same = pixels[at..at + 3]
                        .iter()
                        .zip(color.to_le_bytes())
                        .all(|(now, then)| now.abs_diff(then) <= 2);
                    out[usize::from(!same)] += 1;
                }
            }
        }
        out
    }
}

/// A wave of 60 moves around `middle`.
fn wave(middle: Pos2) -> Vec<Pos2> {
    (0..=60)
        .map(|i| middle + vec2(i as f32 * 3.0 - 90.0, (i as f32 * 0.2).sin() * 14.0))
        .collect()
}

fn comes_and_goes(way: Way) {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let Some(mut bench) = Bench::new(way) else {
        return;
    };
    assert!(bench.rest().parts.is_empty(), "nothing finer at 100 %");
    // The host tells the zoom only once a part shows.
    let middle = bench.middle;
    bench
        .driver
        .step(vec![Event::PointerMoved(middle), Event::Zoom(4.0)]);
    for _ in 0..4 {
        assert!(bench.frame().parts.is_empty(), "the view has not rested");
    }
    let sharp = bench.rest();
    assert!(!sharp.parts.is_empty(), "{way:?}: sharp lines");
    // It is shown the way that is meant: by the card's own canvas, by a
    // window whose edges meet, or by the processor's image.
    let Some(TextureId::User(key)) = sharp.picture else {
        panic!("the picture has a texture");
    };
    let kept = bench.textures.lock().unwrap().contains_key(&key);
    assert_eq!(kept, way != Way::Card, "{way:?}");
    assert_eq!(sharp.origin != 0, way == Way::Large, "{way:?}");
    let [finer, changed] = bench.count(&sharp);
    assert!(finer > 200, "{way:?}: {finer} pixels");
    assert_eq!(changed, 0, "{way:?}: they are made of what shows");
    let ctx = bench.driver.ctx.clone();
    assert!(!ctx.has_requested_repaint(), "{way:?}: all is at rest");
    // Every part has more in it than the picture's own pixels.
    let detail = &sharp.parts[0].detail;
    let shades = detail.chunks(4).map(|pixel| pixel[0]);
    let shades: std::collections::BTreeSet<u8> = shades.collect();
    assert!(shades.len() > 4, "{shades:?}");

    // Another line across the first: it shows while it is drawn, the rest
    // of the first stays sharp and nothing is made meanwhile.
    let steps = bench.driver.runtime.engine.history.depth();
    let across: Vec<Pos2> = (0..=20)
        .map(|i| middle + vec2(i as f32 * 2.0 - 20.0, i as f32 * 10.0 - 100.0))
        .collect();
    let driver = &mut bench.driver;
    driver.command("layer.new.raster");
    driver.command("subtool.pen.G-pen");
    driver.settle(2);
    let steps = steps.max(driver.runtime.engine.history.depth());
    let sharp = bench.rest();
    let driver = &mut bench.driver;
    driver.step(vec![Event::PointerMoved(across[0])]);
    driver.step(vec![button(across[0], true)]);
    for &at in &across[1..] {
        driver.step(vec![Event::PointerMoved(at)]);
    }
    driver.settle(4);
    let drawing = bench.frame();
    assert!(drawing.parts == sharp.parts, "{way:?}: none made meanwhile");
    let [still, under] = bench.count(&drawing);
    assert!(under > 10, "{way:?}: the stroke shows, {under}");
    assert!(still > finer / 2, "{way:?}: the others stay sharp, {still}");
    bench.lift(*across.last().unwrap(), steps);
    let after = bench.rest();
    let [finer, changed] = bench.count(&after);
    assert!(finer > 200 && changed == 0, "{way:?}: {finer}, {changed}");
    assert!(after.parts != sharp.parts);

    // Undone, the picture and its sharp lines are as before.
    bench.driver.command("edit.undo");
    let undone = bench.rest();
    assert_eq!(bench.count(&undone)[1], 0);
    let made = |seen: &Seen| {
        let parts = seen.parts.iter().cloned();
        let mut parts: Vec<_> = parts.map(|part| Part { key: 0, ..part }).collect();
        parts.sort_by_key(|part| part.core);
        parts
    };
    assert!(made(&undone) == made(&sharp), "{way:?}: undone");

    // Switched off, only the picture's own pixels show.
    bench.driver.command("view.sharp_lines");
    assert!(bench.frame().parts.is_empty() && bench.rest().parts.is_empty());
    bench.driver.command("view.sharp_lines");
    assert!(made(&bench.rest()) == made(&sharp), "{way:?}: on again");
}

#[test]
fn vector_lines_show_sharp_once_the_view_rests() {
    comes_and_goes(Way::Processor);
}

#[test]
fn vector_lines_show_sharp_over_the_graphics_cards_picture() {
    comes_and_goes(Way::Card);
}

#[test]
fn vector_lines_show_sharp_on_a_very_large_picture() {
    comes_and_goes(Way::Large);
}

/// Turned over, turned round and zoomed in between whole numbers: every
/// pixel of the line that is on the screen has a finer part. While the
/// colors are proofed there is none.
#[test]
fn sharp_lines_follow_the_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut bench = Bench::new(Way::Processor).unwrap();
    let middle = bench.middle;
    bench
        .driver
        .step(vec![Event::PointerMoved(middle), Event::Zoom(3.3)]);
    for command in [
        "view.flip_h",
        "view.rotate_right",
        "view.flip_v",
        "view.rotate_right",
    ] {
        bench.driver.command(command);
        let seen = bench.rest();
        let ([width, _], pixels) = bench.texture(&seen);
        let clip = seen.clip.unwrap();
        let [from, right, _, down] = seen.corners;
        let mut line = 0;
        for (index, pixel) in pixels.chunks(4).enumerate() {
            let [x, y] = [index as u32 % width, index as u32 / width];
            let at = from
                + (right - from) * ((x as f32 + 0.5) / seen.size[0] as f32)
                + (down - from) * ((y as f32 + 0.5) / seen.size[1] as f32);
            // The rim of the line: no part need have its middle.
            if !(60..200).contains(&pixel[0]) || !clip.contains(at) {
                continue;
            }
            line += 1;
            let has = seen.parts.iter().any(|part| {
                let [x0, y0, x1, y1] = part.core;
                (x0..x1).contains(&x) && (y0..y1).contains(&y)
            });
            assert!(has, "{command}: ({x}, {y}) on the screen at {at}");
        }
        assert!(line > 50, "{command}: {line}");
        assert_eq!(bench.count(&seen)[1], 0, "{command}");
    }
    bench.driver.command("view.profile_preview");
    assert!(bench.rest().parts.is_empty(), "a proof is of the pixels");
    bench.driver.command("view.profile_preview");
    assert!(!bench.rest().parts.is_empty());
}

/// The switch is in the View menu, on from the start.
#[test]
fn sharp_vector_lines_is_in_the_view_menu() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("paint-crisp-menu");
    let on = |driver: &PaintDriver| {
        let rice = &driver.runtime.engine.world.rice;
        rice.get_bool("sue_paint.sharp_vector_lines")
    };
    assert_eq!(on(&driver), Some(true));
    let view = driver.rect_of("View").expect("the View menu");
    driver.click_text("View");
    assert!(driver.scroll_menu_to(view, "Sharp Vector Lines").is_some());
    driver.click_text("Sharp Vector Lines");
    assert_eq!(on(&driver), Some(false));
}

/// The painter the window has, and what finer parts it was given.
pub(super) struct Real {
    painter: sue_platform::EguiPainter,
    keys: Vec<u64>,
    view: egui::Rect,
    bytes: usize,
    /// The longest a frame took to send parts and set up their drawing.
    sending: Duration,
    /// What the last frame looked like, as [`REAL`] is large.
    pub(super) seen: Vec<u8>,
}

/// The pixels of a [`real_frame`].
pub(super) const REAL: [u32; 2] = [2600, 1330];

impl Real {
    pub(super) fn new(gpu: &GpuContext) -> Self {
        Self {
            painter: sue_platform::EguiPainter::new(
                gpu,
                sue_platform::wgpu::TextureFormat::Rgba8UnormSrgb,
            ),
            keys: Vec::new(),
            view: egui::Rect::ZERO,
            bytes: 0,
            sending: Duration::ZERO,
            seen: Vec::new(),
        }
    }
}

impl TextureUpload for Real {
    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
    ) -> Option<TextureId> {
        self.painter
            .texture(key, version, size, channels, pixels, nearest)
    }

    fn texture_changed(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<TextureId> {
        self.painter
            .texture_changed(key, version, size, channels, pixels, nearest, changed)
    }

    fn texture_wrapped(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<TextureId> {
        self.painter
            .texture_wrapped(key, version, size, pixels, nearest, changed)
    }

    fn draws_finer(&self) -> bool {
        true
    }

    fn finer(&mut self, view: &FinerView<'_>) -> (Option<egui::Shape>, bool) {
        self.keys = view.parts.iter().map(|part| part.key).collect();
        self.view = view.clip;
        let sizes = view.parts.iter();
        self.bytes = sizes
            .map(|part| part.cells.len() * 8 + part.detail.len())
            .sum();
        let start = Instant::now();
        let out = self.painter.finer(view);
        self.sending = self.sending.max(start.elapsed());
        out
    }
}

/// One frame of a window with a canvas of about 1920 by 1080, painted by
/// the graphics card, at 60 frames a second: what the interface's thread
/// took to make it.
pub(super) fn real_frame(
    driver: &mut PaintDriver,
    host: &mut Real,
    events: Vec<Event>,
) -> Duration {
    const SIZE: [u32; 2] = REAL;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            vec2(SIZE[0] as f32, SIZE[1] as f32),
        )),
        ..next_frame_input(&driver.ctx, events)
    };
    driver.now += Duration::from_millis(16);
    let (runtime, now) = (&mut driver.runtime, driver.now);
    let start = Instant::now();
    let output = driver.ctx.run_ui(raw, |ui| runtime.ui(ui, host, now));
    let took = start.elapsed();
    let painted = host.painter.paint_offscreen(
        &driver.ctx,
        SIZE,
        egui::Color32::BLACK,
        output.shapes,
        output.textures_delta,
        output.pixels_per_point,
    );
    host.seen = painted.expect("a frame");
    std::thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
    took
}

/// A command, without the frame [`PaintDriver::command`] has painted by
/// nobody.
pub(super) fn real_command(driver: &mut PaintDriver, host: &mut Real, command: &str) {
    let request = ShellRequest::AppletCommand {
        applet: AppletId::new(sue_paint::ID).unwrap(),
        command: command.to_owned(),
    };
    driver.runtime.request(request, host, driver.now);
}

/// What sharp lines cost at 400 % on a canvas of 1920 by 1080 with 5,000
/// lines: how long until they are all there, and the longest frame of
/// resting, panning and drawing with them and without. Run it as on a
/// small computer: `SUE_CORES=2 cargo test -p sue --release --lib --
/// --ignored --nocapture sharp_lines_cost`; `SUE_CRISP_SIDE=5000` makes
/// the picture a very large one.
#[test]
#[ignore = "a benchmark: prints what sharp vector lines cost"]
fn sharp_lines_cost() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    // As the window's own loop does.
    sue_platform::serve_interface_first();
    let gpu = GpuContext::quick_for_tests().expect("a graphics card");
    let side = std::env::var("SUE_CRISP_SIDE").ok();
    let side = side.and_then(|side| side.parse().ok()).unwrap_or(4000);
    let (runtime, root) = runtime("paint-crisp-cost");
    last_canvas(&root, side, side);
    let mut driver = PaintDriver::with(runtime, root);
    driver.command("layer.new.vector");
    driver.command("view.actual");
    driver.command("subtool.pen.G-pen");
    driver.settle(6);
    let middle = paint_middle(&driver.runtime);
    let steps = driver.runtime.engine.history.depth();
    let points = wave(middle);
    driver.step(vec![button(points[0], true)]);
    for &at in &points[1..] {
        driver.step(vec![Event::PointerMoved(at)]);
    }
    driver.step(vec![button(points[60], false)]);
    while driver.runtime.engine.history.depth() == steps {
        driver.step(Vec::new());
    }
    super::paint_vector_bench::fill(&mut driver, 5_000, [side, side]);
    let mut host = Real::new(&gpu);
    // The frames so far went nowhere: this painter starts with its own.
    driver.ctx = egui::Context::default();
    for _ in 0..60 {
        real_frame(&mut driver, &mut host, Vec::new());
    }
    println!(
        "{side} by {side} on {}, {} cores",
        gpu.adapter_label(),
        sue_core::cores()
    );
    let middle = paint_middle(&driver.runtime);
    let ms = |time: Duration| format!("{:.1}", time.as_secs_f64() * 1000.0);
    let worst = |mut frames: Vec<Duration>| {
        frames.sort();
        let half = frames[frames.len() / 2];
        format!(
            "{} ms, half under {}",
            ms(frames[frames.len() - 1]),
            ms(half)
        )
    };
    for on in [false, true] {
        let rice = &mut driver.runtime.engine.world.rice;
        rice.set(
            "sue_paint.sharp_vector_lines",
            sue_rice::RiceValue::Bool(on),
        )
        .unwrap();
        real_command(&mut driver, &mut host, "view.actual");
        for _ in 0..30 {
            real_frame(&mut driver, &mut host, Vec::new());
        }
        println!("== sharp vector lines {}", if on { "on" } else { "off" });
        let began = Instant::now();
        let mut frames = Vec::new();
        let zoom = vec![Event::PointerMoved(middle), Event::Zoom(4.0)];
        frames.push(real_frame(&mut driver, &mut host, zoom));
        host.keys.clear();
        let (mut first, mut last, mut count) = (None, Duration::ZERO, 0);
        for _ in 0..150 {
            frames.push(real_frame(&mut driver, &mut host, Vec::new()));
            if host.keys.len() != count {
                count = host.keys.len();
                last = began.elapsed();
                first.get_or_insert(last);
            }
        }
        println!(
            "zoomed to 400 % and rested: longest frame {}",
            worst(frames)
        );
        if let Some(first) = first {
            println!(
                "canvas {:?}: first after {} ms, all {count} after {} ms, {} KB, sent in {} ms a frame at most",
                host.view.size(),
                ms(first),
                ms(last),
                host.bytes >> 10,
                ms(host.sending)
            );
        }
        // The wheel moves the view, a little each frame.
        let mut frames = Vec::new();
        for step in 0..90 {
            let wheel = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(if step < 45 { 24.0 } else { -24.0 }, 6.0),
                modifiers: Modifiers::ALT,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            };
            frames.push(real_frame(&mut driver, &mut host, vec![wheel]));
        }
        println!("moving the view: longest frame {}", worst(frames));
        for _ in 0..60 {
            real_frame(&mut driver, &mut host, Vec::new());
        }
        let steps = driver.runtime.engine.history.depth();
        let points = wave(middle);
        let mut frames = vec![real_frame(
            &mut driver,
            &mut host,
            vec![button(points[0], true)],
        )];
        for &at in &points[1..] {
            let moved = vec![Event::PointerMoved(at)];
            frames.push(real_frame(&mut driver, &mut host, moved));
        }
        frames.push(real_frame(
            &mut driver,
            &mut host,
            vec![button(points[60], false)],
        ));
        while driver.runtime.engine.history.depth() == steps {
            frames.push(real_frame(&mut driver, &mut host, Vec::new()));
        }
        println!("a stroke: longest frame {}", worst(frames));
        let mut frames = Vec::new();
        for _ in 0..60 {
            frames.push(real_frame(&mut driver, &mut host, Vec::new()));
        }
        println!("after it: longest frame {}", worst(frames));
        real_command(&mut driver, &mut host, "edit.undo");
        for _ in 0..30 {
            real_frame(&mut driver, &mut host, Vec::new());
        }
    }
}
