//! Tests that drive real frames through the runtime, one file for each
//! area, and the helpers they share.

use super::*;
use crate::engine::tests::temp_host;
use egui::{Pos2, vec2};
use sue_platform::{FormFactor, NoTextures};
use sue_wm::AppletId;

mod balloons;
mod hub;
mod keep_things;
mod menus;
mod old_profile;
mod p6_anim;
mod p6_brush_engine;
mod p6_p6_assets;
mod p6_p6_brush_rows;
mod p6_p6_clip;
mod p6_p6_ui;
mod p6_tools_a;
mod p6_tools_b;
mod p81_bugs;
mod p81_figures;
mod p81_issue12;
mod p81_scanner;
mod p82_figures;
mod p82_layers;
mod p83_figures;
mod p84_depth;
mod p84_print;
mod p85_comics;
mod p86_large_edits;
mod p87_cuts;
mod p87_every;
mod p87_fits;
mod p87_redo;
mod p87_transform;
mod p87_waits;
mod p87_walk;
mod p9_figure_drag;
mod p9_figure_drag_gpu;
mod p9_filter_preview;
mod p9_issue13;
mod paint_3d;
mod paint_anim;
mod paint_basics;
mod paint_brush;
mod paint_brush_engine;
mod paint_brush_long;
mod paint_canvas_chrome;
mod paint_canvas_feedback;
mod paint_canvas_keys;
mod paint_cels;
mod paint_cmd_anim;
mod paint_cmd_canvas;
mod paint_cmd_edit;
mod paint_cmd_figure;
mod paint_cmd_file;
mod paint_cmd_help;
mod paint_cmd_layer;
mod paint_cmd_story;
mod paint_cmd_tool;
mod paint_color;
mod paint_comic;
mod paint_command_bar;
mod paint_crisp;
mod paint_dialogs;
mod paint_dials;
mod paint_edit;
mod paint_endless;
mod paint_endless_brush;
mod paint_endless_correct;
mod paint_endless_cut;
mod paint_endless_lines;
mod paint_endless_pick;
mod paint_endless_raster;
mod paint_endless_restyle;
mod paint_endless_walk;
mod paint_endless_zoom;
mod paint_export;
mod paint_extras;
mod paint_figure;
mod paint_files;
mod paint_fill;
mod paint_filter;
mod paint_fit;
mod paint_gradient;
mod paint_handles;
mod paint_hub;
mod paint_jobs;
mod paint_layers;
mod paint_menus;
mod paint_palettes;
mod paint_polish;
mod paint_ramp;
mod paint_review;
mod paint_rulers;
mod paint_saving;
mod paint_select;
mod paint_shared;
mod paint_theme;
mod paint_tools;
mod paint_touch;
mod paint_vector_3d;
mod paint_vector_bench;
mod paint_view;
mod paint_window;
mod pixel_art;
mod save;
mod settings;
mod settings_screens;
mod shell;
mod shell_polish;
mod sprite_files;
mod text_launcher;
mod tutorial_animate_2025;
mod tutorial_animate_beginners;
mod tutorial_crash_tips;
mod tutorial_full_guide;
mod tutorial_timeline_pro_rigs;
mod tutorial_workspace;
mod v83_ui;
mod windows;

/// Runs `step` (one frame) until every export running in the background
/// has ended, then a few frames more, so each has said how it went.
pub(crate) fn until_exports_end(runtime: &mut Runtime, mut step: impl FnMut(&mut Runtime)) {
    let start = Instant::now();
    let mut after = 0;
    while after < 12 {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the exports end"
        );
        // The desktop's timer reads the transfers; here each frame does.
        if runtime.transfers.poll() {
            after = 0;
        } else {
            after += 1;
        }
        step(runtime);
    }
}

pub(crate) fn runtime(tag: &str) -> (Runtime, PathBuf) {
    let (host, root) = temp_host(tag);
    // A layout kept as a person's (the Timeline open under the canvas,
    // Tool Sliders docked): the tests that draw at places on the canvas
    // were written for that canvas. `fresh_runtime` starts from the
    // layout style's own arrangement.
    let paint = root.join("data").join("paint");
    sue_platform::fs::create_dir_all(&paint).unwrap();
    sue_platform::fs::write(paint.join("layout.txt"), TEST_LAYOUT).unwrap();
    let runtime = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    (runtime, root)
}

/// Makes Sue Paint's New dialog open at `width` by `height` (72 dpi, an
/// illustration), as if the last canvas made was that size, for the
/// runtime under `root` before its first frame.
pub(crate) fn last_canvas(root: &std::path::Path, width: u32, height: u32) {
    let paint = root.join("data").join("paint");
    sue_platform::fs::create_dir_all(&paint).unwrap();
    sue_platform::fs::write(
        paint.join("last_canvas.txt"),
        format!("Illustration\t{width}\t{height}\t72\t1\tproject=illustration\n"),
    )
    .unwrap();
}

/// The palette layout the runtime tests start with.
pub(crate) const TEST_LAYOUT: &str = "column left 46 1:tool
column left 236 0.44:sub_tool+tool_property+brush_grid 0.3:color+color_slider+intermediate_color+approximate_color 0.26:color_set+color_history
column left 86 1:brush_size
column right 300 0.42:navigator 0.58:layer
top 38 1:command_bar
bottom 250 1:timeline
icon material
icon layer_property
icon animation_cels
icon history
icon sub_view
icon auto_action
icon item_bank
icon info
icon quick_access
panels 1111111111
menus 1
";

/// [`runtime`] with no layout kept: Sue Paint lays its palettes out as
/// its layout style does.
pub(crate) fn fresh_runtime(tag: &str) -> (Runtime, PathBuf) {
    let (host, root) = temp_host(tag);
    let runtime = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    (runtime, root)
}

/// Runs frames of `size` until the shell sleeps, at a fixed frame time.
pub(crate) fn frames(
    runtime: &mut Runtime,
    ctx: &egui::Context,
    size: egui::Vec2,
    start: Instant,
    mut input: impl FnMut(usize) -> Vec<egui::Event>,
) -> usize {
    let mut count = 0;
    let mut now = start;
    loop {
        // egui's clock goes on from the context's last frame, so calls
        // in a row never turn it back.
        let time = ctx.input(|input| input.time) + 0.008;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
            events: input(count),
            time: Some(time),
            ..egui::RawInput::default()
        };
        ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now))
            .drop_without_applying_deltas();
        count += 1;
        now += Duration::from_millis(8);
        // As the desktop loop: timed work that is due runs first.
        if let FramePacing::WakeAt(at) = runtime.pacing(now)
            && at <= now
        {
            runtime.timer(&mut NoTextures, now);
        }
        let asleep = !matches!(runtime.pacing(now), FramePacing::Animate { .. });
        if (asleep && count > 2) || count > 2_000 {
            return count;
        }
    }
}

/// Where Sue Paint's canvas has its middle in a 1440 by 900 window: the
/// middle of the canvas's view as the last frame laid it (a fitted
/// picture's middle), else the page's middle moved by Sue Paint's
/// palettes as [`TEST_LAYOUT`] lays them.
pub(crate) fn paint_middle(runtime: &Runtime) -> Pos2 {
    runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.notice_room())
        .map_or_else(
            || runtime.shell.page_rect().center() + vec2(8.0, -63.0),
            |view| view.center(),
        )
}

pub(crate) fn frame_with(
    runtime: &mut Runtime,
    ctx: &egui::Context,
    now: Instant,
    events: Vec<egui::Event>,
) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
        events,
        ..egui::RawInput::default()
    };
    ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now))
        .drop_without_applying_deltas();
}

/// Input for the frame after `ctx`'s last one: 16 ms later, on a 1440 by
/// 900 point screen, carrying `events`.
pub(crate) fn next_frame_input(ctx: &egui::Context, events: Vec<egui::Event>) -> egui::RawInput {
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(1440.0, 900.0));
    egui::RawInput {
        events,
        time: Some(ctx.input(|input| input.time + 0.016)),
        screen_rect: Some(screen),
        ..Default::default()
    }
}

/// The main pointer button going down (`pressed`) or up at `pos`, with
/// no modifier keys.
pub(crate) fn primary(pos: Pos2, pressed: bool) -> egui::Event {
    let button = egui::PointerButton::Primary;
    let modifiers = egui::Modifiers::NONE;
    egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    }
}

pub(crate) fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// A click at `at` over three frames, for [`frames`].
pub(crate) fn click_at(at: egui::Pos2) -> impl FnMut(usize) -> Vec<egui::Event> {
    move |frame: usize| match frame {
        0 => vec![egui::Event::PointerMoved(at)],
        1 => vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        2 => vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        _ => Vec::new(),
    }
}

/// Where Sue START drew the card (or its Remove) that does `row`.
pub(crate) fn hub_row(runtime: &Runtime, row: &sue_wm::HubRow) -> Option<egui::Rect> {
    runtime
        .shell
        .hub_rows()
        .iter()
        .filter(|(what, _)| what == row)
        .map(|(_, rect)| *rect)
        .max_by(|a, b| a.width().total_cmp(&b.width()))
}

/// Every piece of text one frame draws, with where it starts.
pub(crate) fn texts_of(output: &egui::FullOutput) -> Vec<(String, Pos2)> {
    text_rects(output)
        .into_iter()
        .map(|(text, rect)| (text, rect.min))
        .collect()
}

/// Every piece of text one frame draws, with its rect.
pub(crate) fn text_rects(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let mut found = Vec::new();
    for clipped in &output.shapes {
        let mut look = |shape: &egui::Shape| {
            if let egui::Shape::Text(text) = shape {
                found.push((
                    text.galley.text().to_owned(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                ));
            }
        };
        match &clipped.shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(&mut look),
            shape => look(shape),
        }
    }
    found
}

/// Sue Paint at 1440 by 900 with a new canvas open, driven a frame at
/// a time with egui events, as the palette tests above drive it.
pub(crate) struct PaintDriver {
    pub(crate) runtime: Runtime,
    pub(crate) ctx: egui::Context,
    pub(crate) now: Instant,
    pub(crate) root: PathBuf,
    /// What the last frame drew: every piece of text and its rect.
    pub(crate) texts: Vec<(String, egui::Rect)>,
    /// The host's textures and GPU each frame (none: no GPU).
    pub(crate) textures: Option<Box<dyn sue_platform::TextureUpload>>,
}

impl PaintDriver {
    pub(crate) fn new(tag: &str) -> Self {
        let (runtime, root) = runtime(tag);
        Self::with(runtime, root)
    }

    /// [`Self::new`] with no palette layout kept: the layout style's own.
    pub(crate) fn fresh(tag: &str) -> Self {
        let (runtime, root) = fresh_runtime(tag);
        Self::with(runtime, root)
    }

    pub(crate) fn with(mut runtime: Runtime, root: PathBuf) -> Self {
        let ctx = egui::Context::default();
        let now = Instant::now();
        runtime.request(
            ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
            &mut NoTextures,
            now,
        );
        frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
        let mut driver = Self {
            runtime,
            ctx,
            now,
            root,
            texts: Vec::new(),
            textures: None,
        };
        driver.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
        driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        driver.rest(60);
        driver
    }

    /// As [`settle`](Self::settle), and over sooner when nothing asks to
    /// be drawn again: the clock then goes straight to the last frame.
    /// Every test starts with this, so an idle frame costs 1,700 times.
    fn rest(&mut self, count: usize) {
        let mut still = 0;
        for done in 1..count {
            self.step(Vec::new());
            let asked = self.ctx.has_requested_repaint();
            still = if asked { 0 } else { still + 1 };
            if still == 3 {
                let left = (count - done - 1) as u32;
                self.now += Duration::from_millis(16) * left;
                self.ctx
                    .input_mut(|input| input.time += 0.016 * f64::from(left));
                break;
            }
        }
        self.step(Vec::new());
    }

    /// One frame with `events`; every piece of text it draws and its
    /// rect.
    pub(crate) fn step(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let raw = next_frame_input(&self.ctx, events);
        self.now += Duration::from_millis(16);
        let runtime = &mut self.runtime;
        let now = self.now;
        let textures: &mut dyn sue_platform::TextureUpload = match self.textures.as_mut() {
            Some(textures) => textures.as_mut(),
            None => &mut NoTextures,
        };
        let output = self.ctx.run_ui(raw, |ui| runtime.ui(ui, textures, now));
        let found = text_rects(&output);
        output.drop_without_applying_deltas();
        self.texts.clone_from(&found);
        found
    }

    /// Where the last frame drew `text`: the topmost, then the leftmost
    /// when it is drawn more than once.
    /// A palette's name that its folded tab in a dock header shows only
    /// as an icon is found at that tab.
    pub(crate) fn rect_of(&self, text: &str) -> Option<egui::Rect> {
        self.texts
            .iter()
            .filter(|(found, _)| found == text)
            .map(|(_, rect)| *rect)
            .min_by(|a, b| {
                a.top()
                    .total_cmp(&b.top())
                    .then(a.left().total_cmp(&b.left()))
            })
            .or_else(|| sue_wm::dock::tab_place_named(&self.ctx, text))
    }

    /// A click in the middle of `text`, found where the last frame drew
    /// it and never by a fixed position; what the frames after draw.
    pub(crate) fn click_text(&mut self, text: &str) -> Vec<(String, egui::Rect)> {
        let at = self
            .rect_of(text)
            .unwrap_or_else(|| panic!("{text:?} is on screen: {:?}", self.texts))
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.step(vec![egui::Event::PointerMoved(at)]);
        self.step(vec![press(true)]);
        self.step(vec![press(false)]);
        self.settle(4)
    }

    /// Rolls the menu open under the menu bar's `title` with the wheel
    /// until it shows `entry` (a menu taller than the window scrolls);
    /// where it shows, if it does.
    pub(crate) fn scroll_menu_to(&mut self, title: egui::Rect, entry: &str) -> Option<egui::Rect> {
        for _ in 0..8 {
            if let Some(rect) = self.rect_of(entry) {
                return Some(rect);
            }
            self.step(vec![
                egui::Event::PointerMoved(egui::pos2(title.left() + 40.0, title.bottom() + 300.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -400.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                },
            ]);
            self.settle(12);
        }
        self.rect_of(entry)
    }

    /// `count` frames with nothing new; what the last one draws.
    pub(crate) fn settle(&mut self, count: usize) -> Vec<(String, egui::Rect)> {
        let mut texts = Vec::new();
        for _ in 0..count {
            texts = self.step(Vec::new());
        }
        texts
    }

    /// Runs one of Sue Paint's commands, as its menus do.
    pub(crate) fn command(&mut self, command: &str) {
        self.runtime.request(
            ShellRequest::AppletCommand {
                applet: AppletId::new(sue_paint::ID).unwrap(),
                command: command.to_owned(),
            },
            &mut NoTextures,
            self.now,
        );
    }

    /// Animation, New Timeline with the settings it offers: since P4-7 the
    /// command asks first, and Enter takes what the dialog shows.
    pub(crate) fn new_timeline(&mut self) {
        self.command("anim.timeline.new");
        self.settle(2);
        self.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        self.settle(2);
    }

    /// Presses `button` at `from`, moves to `to` in 20 steps and lets
    /// go; what the frames after draw.
    pub(crate) fn drag(
        &mut self,
        from: Pos2,
        to: Pos2,
        held: egui::PointerButton,
    ) -> Vec<(String, egui::Rect)> {
        let edge = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: held,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let path = (0..=20).map(|step| from.lerp(to, step as f32 / 20.0));
        for (step, at) in path.enumerate() {
            let mut events = vec![egui::Event::PointerMoved(at)];
            if step == 0 {
                // Arrive first, press on the next frame.
                self.step(events);
                events = vec![edge(from, true)];
            }
            self.step(events);
        }
        self.step(vec![edge(to, false)]);
        self.settle(10)
    }

    /// The page's top, under Sue's own bar.
    pub(crate) fn page_top(&self) -> f32 {
        self.runtime.shell.page_rect().top()
    }

    /// Frames until every export running in the background has ended
    /// and said how it went.
    pub(crate) fn finish_exports(&mut self) {
        let start = Instant::now();
        // The desktop's timer reads the transfers; here each frame does.
        while self.runtime.transfers.poll() {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "the exports end"
            );
            self.step(Vec::new());
        }
        self.settle(12);
    }
}

impl Drop for PaintDriver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Where `name` is drawn in `area`, the leftmost first.
pub(crate) fn text_in(
    texts: &[(String, egui::Rect)],
    name: &str,
    area: egui::Rect,
) -> Option<egui::Rect> {
    texts
        .iter()
        .filter(|(text, rect)| text == name && area.contains(rect.center()))
        .map(|(_, rect)| *rect)
        .min_by(|a, b| a.left().total_cmp(&b.left()))
}
