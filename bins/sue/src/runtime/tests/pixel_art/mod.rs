//! Pixel art in Sue Paint: what each tool leaves on a small picture,
//! pixel for pixel, with its one undo step.
//!
//! Set `SUE_PIXEL_SHOTS` to a folder to have the pictures written there
//! enlarged, for looking at by eye.

use super::*;

mod dither;
mod edit;
mod figures;
mod palette;
mod pens;
mod start;
mod tiled;

/// Sue Paint with a small picture open, fitted to the canvas.
pub(super) struct Art {
    pub paint: PaintDriver,
    view: sue_paint::view::View,
    viewport: egui::Rect,
    pub size: [u32; 2],
}

/// The colors pixels are written with in a test: nothing, and a letter
/// for each color.
pub(super) const NONE: [u8; 4] = [0; 4];

impl Art {
    /// A new picture `width` by `height`.
    pub fn new(tag: &str, width: u32, height: u32) -> Self {
        Self::with_set(tag, width, height, "")
    }

    /// [`Self::new`] with one color set, whose cells are `cells` (`-` for
    /// an empty one).
    pub fn with_set(tag: &str, width: u32, height: u32, cells: &str) -> Self {
        let (runtime, root) = runtime(tag);
        if !cells.is_empty() {
            let folder = root.join("data").join("paint");
            std::fs::create_dir_all(&folder).unwrap();
            let text = format!("# sue paint color sets 2\nMine\t{cells}\n");
            std::fs::write(folder.join("color_sets.txt"), text).unwrap();
        }
        last_canvas(&root, width, height);
        let paint = PaintDriver::with(runtime, root);
        let mut art = Self {
            paint,
            view: sue_paint::view::View::default(),
            viewport: egui::Rect::ZERO,
            size: [width, height],
        };
        art.fit();
        art
    }

    /// Fits the picture to the canvas again.
    pub fn fit(&mut self) {
        self.paint.command("view.fit");
        self.paint.settle(3);
        self.viewport = self
            .paint
            .runtime
            .applets
            .get(&AppletId::new(sue_paint::ID).unwrap())
            .and_then(|applet| applet.notice_room())
            .unwrap();
        self.view.fit(self.viewport, self.size);
    }

    /// Steps back, so there is room round the picture to draw in.
    pub fn step_back(&mut self) {
        for _ in 0..4 {
            self.command("view.zoom_out");
            let middle = self.viewport.center();
            self.view.zoom_at(self.viewport, self.size, middle, 0.8);
        }
    }

    /// Where picture point `[x, y]` is on the screen.
    pub fn at(&self, [x, y]: [f32; 2]) -> Pos2 {
        self.view
            .to_screen(self.viewport, self.size, Pos2::new(x, y))
    }

    pub fn arena(&self) -> &sue_core::Arena {
        &self.paint.runtime.engine.world.arena
    }

    pub fn picture(&self) -> sue_core::EntityId {
        self.paint
            .runtime
            .applets
            .get(&AppletId::new(sue_paint::ID).unwrap())
            .and_then(|applet| applet.focus())
            .unwrap()
    }

    /// The picture's layers, bottom first.
    pub fn layers(&self) -> Vec<sue_paint::doc::LayerInfo> {
        sue_paint::doc::layers(self.arena(), self.picture())
    }

    /// The topmost layer.
    pub fn top(&self) -> sue_core::EntityId {
        self.layers().last().unwrap().id
    }

    /// Where `layer` lies in the picture.
    pub fn offset(&self, layer: sue_core::EntityId) -> [i64; 2] {
        let layers = self.layers();
        let info = layers.iter().find(|info| info.id == layer).unwrap();
        info.style.offset
    }

    pub fn command(&mut self, command: &str) {
        self.paint.command(command);
        self.paint.settle(2);
    }

    /// Presses at the first of `path`, goes through the rest with a few
    /// moves on each leg, and lets go; picture points.
    pub fn drag(&mut self, path: &[[f32; 2]], modifiers: egui::Modifiers) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let first = self.at(path[0]);
        self.paint.step(vec![egui::Event::PointerMoved(first)]);
        self.paint.step(vec![button(first, true)]);
        for leg in path.windows(2) {
            for step in 1..=6 {
                let t = step as f32 / 6.0;
                let point = [0, 1].map(|i| leg[0][i] + (leg[1][i] - leg[0][i]) * t);
                let at = self.at(point);
                self.paint.step(vec![egui::Event::PointerMoved(at)]);
            }
        }
        let last = self.at(*path.last().unwrap());
        self.paint.step(vec![button(last, false)]);
        self.paint.settle(4);
    }

    pub fn stroke(&mut self, path: &[[f32; 2]]) {
        self.drag(path, egui::Modifiers::NONE);
    }

    /// The pixels of `layer` in the picture, straight RGBA.
    pub fn pixels(&self, layer: sue_core::EntityId) -> Vec<[u8; 4]> {
        let offset = self
            .layers()
            .into_iter()
            .find(|info| info.id == layer)
            .map_or([0, 0], |info| info.style.offset);
        let raster = sue_paint::doc::raster(self.arena(), layer).unwrap();
        let (width, height) = (i64::from(raster.width()), i64::from(raster.height()));
        let bytes = raster.bytes().unwrap();
        let [w, h] = self.size.map(i64::from);
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x - offset[0], y - offset[1])))
            .map(|(x, y)| {
                if x < 0 || y < 0 || x >= width || y >= height {
                    return NONE;
                }
                let i = ((y * width + x) * 4) as usize;
                [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
            })
            .collect()
    }

    /// The top layer as rows of text: `.` for a clear pixel, `#` for a
    /// full one. A pixel between the two fails.
    pub fn ink(&self) -> Vec<String> {
        let pixels = self.pixels(self.top());
        pixels
            .chunks(self.size[0] as usize)
            .map(|row| {
                row.iter()
                    .map(|pixel| match pixel[3] {
                        0 => '.',
                        255 => '#',
                        soft => panic!("a soft pixel, alpha {soft}"),
                    })
                    .collect()
            })
            .collect()
    }

    /// Makes `hex` the main color, through Color Settings.
    pub fn color(&mut self, hex: &str) {
        use super::paint_color::{click, control, look, type_over};
        self.command("color.settings");
        self.paint.settle(4);
        look(&mut self.paint);
        let field = control(&mut self.paint, "Hex");
        click(
            &mut self.paint,
            field.center(),
            egui::PointerButton::Primary,
        );
        type_over(&mut self.paint, hex);
        self.paint.click_text("OK");
        self.paint.settle(3);
    }

    /// Clicks the Tool Property row, menu entry or button `label`,
    /// rolling the palette until it shows.
    pub fn click(&mut self, label: &str) {
        self.paint.click_text("Tool Property");
        for turn in 0..40 {
            let texts = self.paint.settle(2);
            let found = texts.iter().find(|(text, rect)| {
                text == label && rect.left() < 300.0 && (130.0..520.0).contains(&rect.center().y)
            });
            if let Some((_, rect)) = found {
                let at = rect.center();
                self.paint.step(vec![egui::Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    self.paint.step(vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                self.paint.settle(3);
                return;
            }
            self.paint.step(vec![
                egui::Event::PointerMoved(Pos2::new(100.0, 400.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, if turn < 20 { -40.0 } else { 40.0 }),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                },
            ]);
        }
        panic!("{label:?} never showed: {:?}", self.paint.texts);
    }

    pub fn depth(&self) -> usize {
        self.paint.runtime.engine.history.depth()
    }

    /// What `does` leaves is one undo step: undone the top layer is as it
    /// was, redone as it became.
    pub fn one_step(&mut self, does: impl FnOnce(&mut Self)) {
        let (before, depth) = (self.pixels(self.top()), self.depth());
        does(self);
        let after = self.pixels(self.top());
        assert!(before != after, "it changed the layer");
        assert_eq!(self.depth(), depth + 1, "one undo step");
        self.command("edit.undo");
        assert!(self.pixels(self.top()) == before, "undone");
        self.command("edit.redo");
        assert!(self.pixels(self.top()) == after, "redone");
    }

    /// Writes `pixels` enlarged as `name` when pictures are asked for.
    pub fn shoot(&self, name: &str, pixels: &[[u8; 4]]) {
        let Ok(folder) = std::env::var("SUE_PIXEL_SHOTS") else {
            return;
        };
        let [w, h] = self.size;
        let by = (640 / w.max(h)).max(1);
        let mut out = Vec::with_capacity((w * h * by * by * 4) as usize);
        for y in 0..h * by {
            for x in 0..w * by {
                let (px, py) = (x / by, y / by);
                let [r, g, b, a] = pixels[(py * w + px) as usize];
                // Clear pixels as a light and a white checker.
                let ground = if (px + py) % 2 == 0 { 255 } else { 236 };
                let mix = |v: u8| {
                    ((u32::from(v) * u32::from(a) + ground * (255 - u32::from(a))) / 255) as u8
                };
                out.extend([mix(r), mix(g), mix(b), 255]);
            }
        }
        let png = sue_io::encode_png_rgba(w * by, h * by, &out).unwrap();
        sue_platform::fs::create_dir_all(std::path::Path::new(&folder)).unwrap();
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
        sue_platform::fs::write(path, png).unwrap();
    }
}
