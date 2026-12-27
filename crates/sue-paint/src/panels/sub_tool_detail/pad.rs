//! A bounded sheet for comparing live brush settings without entering the
//! document, the selection, or the editor's undo and replay paths.

use std::collections::VecDeque;

use egui::{PointerButton, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use sue_brush::buffer::{AREA, TILE};
use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::{PixelFormat, RasterTile2D};
use sue_platform::stylus::{PenKind, PenSample, PenSource};
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use crate::canvas::engine::{brush_of, stream_device};
use crate::studio::SuePaint;
use crate::tools::SubTool;

// Fixed, whole tiles. Resizing the palette reveals more paper without
// stretching existing marks or changing the brush diameter.
const WIDTH: usize = TILE as usize * 10;
const HEIGHT: usize = TILE as usize * 2;
const MAX_SIZE: f32 = HEIGHT as f32;

#[derive(Default)]
pub(super) struct Pad {
    open: bool,
    dark: bool,
    failed: bool,
    seed: u64,
    paper: Option<RasterTile2D>,
    before: Option<RasterTile2D>,
    active: Option<Box<Run>>,
    texture: Option<egui::TextureHandle>,
    changed: bool,
}

impl std::fmt::Debug for Pad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pad")
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

struct Run {
    stroke: Stroke,
    source: Option<PenSource>,
    last: Sample,
}

impl Pad {
    fn undo(&mut self) {
        self.active = None;
        if let Some(paper) = self.before.take() {
            self.paper = Some(paper);
            self.changed = true;
        }
        self.failed = false;
    }

    fn clear(&mut self) {
        self.active = None;
        self.before = self.paper.take();
        self.texture = None;
        self.failed = false;
    }

    fn begin(
        &mut self,
        sub: &SubTool,
        inks: [[u8; 3]; 2],
        erase: bool,
        mut settings: Settings,
        source: Option<PenSource>,
        first: Sample,
    ) -> Option<()> {
        let mut sub = sub.clone();
        sub.tip.size = sub.tip.size.min(MAX_SIZE);
        let line = brush_of(&sub, erase || sub.tip.eraser, false)?;
        let [main, other] = inks.map(crate::color::unit);
        let resources = crate::brush::engine::resources(&line);
        let brush = Brush::new(line.preset, main).with(resources, other);
        if self.paper.is_none() {
            self.paper =
                Some(RasterTile2D::new(WIDTH as u32, HEIGHT as u32, PixelFormat::Rgba8).ok()?);
        }
        self.before = self.paper.clone();
        // Even a simple round tip should return laid RGBA for dirty tiles.
        let canvas = Canvas {
            replay: true,
            snapshot: self.before.clone(),
            ..Default::default()
        };
        self.seed = self.seed.wrapping_add(1);
        settings.seed = self.seed;
        self.active = Some(Box::new(Run {
            stroke: Stroke::on(&brush, settings, 1, canvas),
            source,
            last: first,
        }));
        Some(())
    }

    // Duplicate only the handful of tiles that the engine just repainted.
    // A moving provisional tail can withdraw from a tile altogether.
    fn ink(&mut self, mut points: VecDeque<Sample>) -> Option<()> {
        let Some(run) = self.active.as_mut() else {
            return Some(());
        };
        let Some(last) = points.back().copied() else {
            return Some(());
        };
        run.last = last;
        run.stroke.update(&mut points, None, None).ok()?;
        let live = run.stroke.live();
        let mut tile = [0_u8; AREA * 4];
        for key in run.stroke.take_dirty() {
            let [x, y] = key.origin();
            if x < 0 || y < 0 || x as usize >= WIDTH || y as usize >= HEIGHT {
                continue;
            }
            let laid = live.tile_pixels(key, &mut tile);
            let bytes = self.paper.as_mut()?.bytes_mut()?;
            let old = self.before.as_ref()?.bytes()?;
            for row in 0..TILE as usize {
                let to = ((y as usize + row) * WIDTH + x as usize) * 4;
                let len = TILE as usize * 4;
                let pixels = if laid {
                    &tile[row * len..(row + 1) * len]
                } else {
                    &old[to..to + len]
                };
                bytes[to..to + len].copy_from_slice(pixels);
            }
            self.changed = true;
        }
        if last.kind == Kind::Up || run.stroke.is_done() {
            self.active = None;
        }
        Some(())
    }

    fn show(&mut self, ui: &Ui, rect: Rect, theme: &Theme) {
        // Keep the light and dark sides of the pad consistent across themes.
        let base = if self.dark != theme.is_light() {
            theme.void
        } else {
            theme.text
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, base);
        if self.changed
            && let Some(bytes) = self.paper.as_ref().and_then(RasterTile2D::bytes)
        {
            let image = egui::ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], bytes);
            if let Some(texture) = self.texture.as_mut() {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "sue-brush-test",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.changed = false;
        }
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(
                Pos2::ZERO,
                pos2(rect.width() / WIDTH as f32, rect.height() / HEIGHT as f32),
            );
            ui.painter()
                .image(texture.id(), rect, uv, crate::panels::run_button::UNTINTED);
        }
    }

    fn tools(&mut self, ui: &mut Ui, name: Option<&str>, theme: &Theme) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
            if wm::toggle_button("sue-brush-test-open", &tr!("brush-pad-open"), self.open)
                .hint(&tr!("brush-pad-help"))
                .show(ui, theme)
                .clicked()
            {
                self.open = !self.open;
                self.active = None;
            }
            if self.open {
                let (icon, label) = if self.dark {
                    (Icon::Sun, tr!("brush-pad-light"))
                } else {
                    (Icon::Moon, tr!("brush-pad-dark"))
                };
                if wm::icon_button("sue-brush-test-light", icon, &label)
                    .show(ui, theme)
                    .clicked()
                {
                    self.dark = !self.dark;
                }
                if wm::icon_button("sue-brush-test-undo", Icon::Undo, &tr!("brush-pad-undo"))
                    .enabled(self.before.is_some())
                    .show(ui, theme)
                    .clicked()
                {
                    self.undo();
                }
                if wm::icon_button(
                    "sue-brush-test-clear",
                    Icon::Delete,
                    &tr!("brush-pad-clear"),
                )
                .enabled(self.paper.is_some())
                .show(ui, theme)
                .clicked()
                {
                    self.clear();
                }
            }
            if let Some(name) = name
                && ui.available_width() > theme.space(Space::P16)
            {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(name)
                            .font(theme.text_font(TextRole::BodyStrong))
                            .color(theme.text),
                    )
                    .truncate(),
                );
            }
        });
    }
}

impl SuePaint {
    pub(crate) fn brush_pad(
        &mut self,
        ui: &mut Ui,
        title: Option<&str>,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let pad = &mut self.tool_palettes.pad;
        pad.tools(ui, title, theme);
        if !pad.open {
            if title.is_some() {
                self.stroke_preview(ui, cx, theme);
            }
            return;
        }
        let line = Density::of(ui).control_height();
        let width = ui.available_width().min(WIDTH as f32);
        // Reserve space for settings even on a short landscape phone.
        let height = (ui.available_height() - line * 2.5).min(HEIGHT as f32);
        if width < line || height < line {
            pad.active = None;
            return;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::drag());
        let response = response.on_hover_cursor(egui::CursorIcon::Crosshair);
        if self.pad_input(ui, &response, rect).is_none() {
            let pad = &mut self.tool_palettes.pad;
            if pad.active.is_some() {
                pad.undo();
            }
            pad.failed = true;
        }
        let pad = &mut self.tool_palettes.pad;
        pad.show(ui, rect, theme);
        if pad.failed {
            crate::dialogs::note(ui, &tr!("brush-pad-failed"), theme);
        } else if self.toolbox.current().tip.size > MAX_SIZE {
            crate::dialogs::note(ui, &tr!("brush-pad-sized", size = MAX_SIZE as u32), theme);
        }
    }

    fn pad_input(&mut self, ui: &Ui, response: &Response, rect: Rect) -> Option<()> {
        let start = response.drag_started_by(PointerButton::Primary);
        let stop = response.drag_stopped_by(PointerButton::Primary);
        if !start && !response.dragged_by(PointerButton::Primary) && !stop {
            self.tool_palettes.pad.active = None;
            return Some(());
        }
        // The palette may precede the canvas or occupy a sheet in front
        // of it. Only consume the stream while this surface owns the drag.
        self.engine_take_samples();
        let mut packets = std::mem::take(&mut self.pen_stream);
        let origin = response.interact_pointer_pos().unwrap_or(rect.center());
        let (at, now, force) = ui.input(|input| {
            let force = input.events.iter().rev().find_map(|e| match e {
                egui::Event::Touch { pos, force, .. } if rect.contains(*pos) => *force,
                _ => None,
            });
            (
                input.pointer.press_origin().unwrap_or(origin),
                input.time,
                force,
            )
        });
        let local = |pos: Pos2| local_point(pos, rect);
        let down = packets
            .iter()
            .rposition(|p| p.kind == PenKind::Down && Pos2::from(p.pos).distance(at) < 16.0);
        let alternate = if self.sub_active { self.main } else { self.sub };
        let inks = [self.drawing_color(), alternate];
        let pad = &mut self.tool_palettes.pad;
        if start {
            pad.active = None;
            if !rect.contains(at) {
                return Some(());
            }
            let mut settings = Settings::new(if force.is_some() {
                Device::Pen
            } else {
                Device::MOUSE
            });
            settings.curve = self.pen_curve;
            let mut first = Sample::new(Kind::Down, local(at), now);
            first.pressure = force;
            let mut erase = self.transparent;
            let mut source = None;
            if let Some(index) = down {
                packets.drain(..index);
                let p = packets.remove(0);
                settings.device = stream_device(&p, &packets);
                erase |= p.eraser;
                source = Some(p.source);
                first = packet(p, rect, Kind::Down);
            }
            pad.failed = false;
            pad.begin(self.toolbox.current(), inks, erase, settings, source, first)?;
        }
        let Some(run) = pad.active.as_ref() else {
            return Some(());
        };
        let mut points = VecDeque::new();
        let mut last = run.last;
        if start {
            points.push_back(last);
        }
        if let Some(source) = run.source {
            for p in packets {
                if p.source != source || p.time < last.time {
                    continue;
                }
                let kind = match p.kind {
                    PenKind::Move => Kind::Move,
                    PenKind::Up => Kind::Up,
                    PenKind::Down => break,
                };
                last = packet(p, rect, kind);
                points.push_back(last);
                if kind == Kind::Up {
                    break;
                }
            }
        } else if local(origin) != last.pos || (force.is_some() && last.pressure != force) {
            last = Sample::new(Kind::Move, local(origin), now);
            last.pressure = force;
            points.push_back(last);
        }
        if (stop || !rect.contains(origin)) && last.kind != Kind::Up {
            points.push_back(Sample::new(Kind::Up, last.pos, last.time));
        }
        pad.ink(points)
    }
}

fn local_point(pos: Pos2, rect: Rect) -> [f32; 2] {
    [
        (pos.x - rect.left()).clamp(0.0, rect.width()),
        (pos.y - rect.top()).clamp(0.0, rect.height()),
    ]
}

fn packet(p: PenSample, rect: Rect, kind: Kind) -> Sample {
    let mut sample = Sample::new(kind, local_point(p.pos.into(), rect), p.time);
    sample.pressure = p.pressure;
    sample.tilt = p.tilt;
    sample.twist = p.twist;
    sample
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Tool, Toolbox};

    fn line(pad: &mut Pad, sub: &SubTool, pressure: f32, erase: bool) {
        let points = (0..=32)
            .map(|i| {
                let kind = match i {
                    0 => Kind::Down,
                    32 => Kind::Up,
                    _ => Kind::Move,
                };
                Sample::new(kind, [15.0 + 5.0 * i as f32, 64.0], i as f64 * 0.01).pressing(pressure)
            })
            .collect::<Vec<_>>();
        pad.begin(
            sub,
            [[16, 20, 60], [200, 30, 20]],
            erase,
            Settings::new(Device::Pen),
            None,
            points[0],
        )
        .unwrap();
        for group in points.chunks(4) {
            pad.ink(group.iter().copied().collect()).unwrap();
        }
        assert!(pad.active.is_none());
    }

    fn pixels(pad: &Pad) -> &[u8] {
        pad.paper.as_ref().unwrap().bytes().unwrap()
    }

    fn coverage(pad: &Pad) -> u64 {
        pixels(pad)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u64::from(p[3]))
            .sum()
    }

    #[test]
    fn pressure_erase_and_undo_use_only_the_test_sheet() {
        let mut tools = Toolbox::default();
        tools.pick(Tool::Pen);
        let pen = tools.current_mut();
        pen.tip.size = 26.0;
        let mut pad = Pad::default();
        line(&mut pad, pen, 0.24, false);
        let light = coverage(&pad);
        assert!(light > 0);
        pad.clear();
        assert!(pad.paper.is_none());
        pad.undo();
        assert_eq!(coverage(&pad), light);
        pad.clear();
        line(&mut pad, pen, 0.95, false);
        let dark = coverage(&pad);
        assert!(dark > light, "{dark} should exceed {light}");
        let stored = pixels(&pad).to_vec();
        line(&mut pad, pen, 1.0, true);
        assert!(coverage(&pad) < dark);
        pad.undo();
        assert_eq!(pixels(&pad), stored);
        assert!(pad.before.is_none());
        assert_eq!(pen.tip.size, 26.0);
    }

    #[test]
    fn comparison_strokes_vary_without_changing_the_pencil_or_replaying_on_idle() {
        let mut tools = Toolbox::default();
        tools.pick(Tool::Pencil);
        let pencil = tools.current_mut();
        pencil.tip.size = 20.0;
        let before = pencil.clone();
        let mut pad = Pad::default();
        line(&mut pad, pencil, 0.7, false);
        let initial = pixels(&pad).to_vec();
        pad.changed = false;
        pad.ink(VecDeque::new()).unwrap();
        assert!(!pad.changed);
        assert_eq!(pixels(&pad), initial);
        pad.clear();
        line(&mut pad, pencil, 0.7, false);
        assert_ne!(pixels(&pad), initial);
        assert_eq!(*pencil, before);
    }

    #[test]
    fn test_packet_preserves_clock_force_and_orientation() {
        let mut p = PenSample::at(PenSource::WinTab, [110.0, 19.5], 1.25);
        p.pressure = Some(0.42);
        p.tilt = Some([0.4, -0.1]);
        p.twist = Some(91.0);
        let rect = Rect::from_min_size(pos2(70.0, 16.0), vec2(150.0, 100.0));
        let m = packet(p, rect, Kind::Down);
        assert_eq!(m.pos, [40.0, 3.5]);
        assert_eq!(
            (m.time, m.pressure, m.tilt, m.twist),
            (p.time, p.pressure, p.tilt, p.twist)
        );
    }
}
