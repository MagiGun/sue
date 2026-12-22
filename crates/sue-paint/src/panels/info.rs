//! The Information palette: the canvas, the memory its pixels take, and
//! what is under the pointer (where, in the unit chosen, and its color),
//! with the length of a drag on the canvas while it lasts. Its palette
//! menu chooses what shows and the unit (gap WS-22 of the 0.0.8 plan);
//! the choices are kept in Sue Paint's data folder.

mod metrics;

use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use sue_wm::ui::{Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use crate::studio::SuePaint;

/// The commands of the Information palette's menu.
pub(crate) const MENU_COMMANDS: [&str; 8] = [
    "info.canvas",
    "info.memory",
    "info.coordinates",
    "info.length",
    "info.unit_px",
    "info.unit_mm",
    "info.unit_cm",
    "info.unit_in",
];

/// The unit coordinates and lengths are shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Unit {
    /// Picture pixels.
    #[default]
    Px,
    /// Millimeters at the picture's resolution.
    Mm,
    /// Centimeters.
    Cm,
    /// Inches.
    In,
}

impl Unit {
    /// Every unit, in the menu's order.
    pub(crate) const ALL: [Self; 4] = [Self::Px, Self::Mm, Self::Cm, Self::In];

    /// Its word in the file and in its command's name.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::In => "in",
        }
    }

    /// The unit called `word`.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.word() == word)
    }

    /// `pixels` picture pixels at `dpi`, in this unit, as people read it.
    pub(crate) fn show(self, pixels: f64, dpi: f64) -> String {
        let inches = pixels / dpi.max(1.0);
        match self {
            Self::Px => tr!("info-px", value = sue_lang::number(pixels, 0)),
            Self::Mm => tr!("info-mm", value = sue_lang::number(inches * 25.4, 1)),
            Self::Cm => tr!("info-cm", value = sue_lang::number(inches * 2.54, 2)),
            Self::In => tr!("info-in", value = sue_lang::number(inches, 2)),
        }
    }
}

/// What the Information palette shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InfoOptions {
    /// The canvas: its size, print size, layers, zoom and angle.
    pub canvas: bool,
    /// The memory the picture's pixels take.
    pub memory: bool,
    /// Where the pointer is, and its color.
    pub coordinates: bool,
    /// The length of a drag on the canvas.
    pub length: bool,
    /// The unit of coordinates and lengths.
    pub unit: Unit,
}

impl Default for InfoOptions {
    fn default() -> Self {
        Self {
            canvas: true,
            memory: true,
            coordinates: true,
            length: true,
            unit: Unit::Px,
        }
    }
}

impl InfoOptions {
    /// The file in Sue Paint's data folder that keeps them.
    pub(crate) const FILE: &'static str = "information.txt";

    /// Them as the file's lines (`memory 1`, `unit mm`).
    pub(crate) fn to_text(self) -> String {
        format!(
            "canvas {}\nmemory {}\ncoordinates {}\nlength {}\nunit {}\n",
            u8::from(self.canvas),
            u8::from(self.memory),
            u8::from(self.coordinates),
            u8::from(self.length),
            self.unit.word()
        )
    }

    /// Them from the file's lines; what does not read stays as it was.
    pub(crate) fn from_text(text: &str) -> Self {
        let mut options = Self::default();
        for line in text.lines() {
            let Some((word, value)) = line.trim().split_once(' ') else {
                continue;
            };
            let on = value.trim() == "1";
            match word {
                "canvas" => options.canvas = on,
                "memory" => options.memory = on,
                "coordinates" => options.coordinates = on,
                "length" => options.length = on,
                "unit" => {
                    if let Some(unit) = Unit::from_word(value.trim()) {
                        options.unit = unit;
                    }
                }
                _ => {}
            }
        }
        options
    }
}

/// The memory `bytes` take, as people read it.
fn megabytes(bytes: u64) -> String {
    // Use decimal units consistently with the detailed readout.
    sue_lang::number(
        bytes as f64 / 1_000_000.0,
        match bytes {
            0 => 0,
            1..1_000 => 6,
            1_000..1_000_000 => 3,
            _ => 1,
        },
    )
}

/// The canvas's lines: its size, print size, layers, zoom and angle
/// (`view`).
fn canvas_lines(
    lines: &mut Vec<String>,
    size: [u32; 2],
    dpi: f64,
    layers: usize,
    view: (f32, f32),
) {
    lines.push(tr!(
        "canvas-x-px-dpi",
        value = size[0],
        value2 = size[1],
        dpi = sue_lang::number(dpi, 0)
    ));
    lines.push(tr!(
        "print-size-x-cm",
        value = sue_lang::number(f64::from(size[0]) / dpi * 2.54, 1),
        value2 = sue_lang::number(f64::from(size[1]) / dpi * 2.54, 1)
    ));
    lines.push(tr!("layers-2", count = layers));
    lines.push(tr!(
        "zoom-percent-angle",
        value = sue_lang::number(f64::from(view.0 * 100.0), 0),
        rotation = sue_lang::number(f64::from(view.1), 0)
    ));
}

impl SuePaint {
    /// Turns an Information option on or off, or picks its unit, and
    /// keeps the choice.
    pub(crate) fn set_info(
        &mut self,
        cx: &mut AppletContext<'_>,
        change: impl FnOnce(&mut InfoOptions),
    ) {
        change(&mut self.extras.info);
        let text = self.extras.info.to_text();
        let folder = crate::colorsets::folder(cx);
        if let Err(error) = crate::extras::write(folder.as_deref(), InfoOptions::FILE, &text) {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
    }

    /// The lines the Information palette shows now.
    fn info_lines(
        &self,
        cx: &AppletContext<'_>,
        pointer: Option<Pos2>,
        pressed: Option<Pos2>,
        storage: metrics::Storage,
        pages: Option<u64>,
    ) -> Vec<String> {
        let options = self.extras.info;
        let mut lines = Vec::new();
        let viewport = self.viewport;
        let Some(doc) = self.doc() else {
            lines.push(tr!("no-canvas"));
            return lines;
        };
        let arena = &cx.world.arena;
        let entity = arena.get_by_id(doc.picture).ok();
        let size = entity.and_then(sue_model::picture::size).unwrap_or([0, 0]);
        let dpi = entity
            .and_then(|entity| entity.property(sue_model::picture::DPI))
            .and_then(sue_core::Value::as_f64)
            .unwrap_or(72.0);
        let unit = options.unit;
        if options.coordinates {
            if let Some(pointer) = pointer.filter(|pointer| viewport.contains(*pointer)) {
                let at = doc.view.to_picture(viewport, size, pointer);
                lines.push(tr!(
                    "info-pointer",
                    x = unit.show(f64::from(at.x), dpi),
                    y = unit.show(f64::from(at.y), dpi)
                ));
                let shown = (at.x >= 0.0 && at.y >= 0.0)
                    .then(|| doc.screen_pixel(arena, at.x as u32, at.y as u32))
                    .flatten();
                if let Some(rgba) = shown {
                    lines.push(tr!(
                        "color-r-g-b-a",
                        value = rgba[0],
                        value2 = rgba[1],
                        value3 = rgba[2],
                        value4 = rgba[3],
                        value5 = format!("{:02X}", rgba[0]),
                        value6 = format!("{:02X}", rgba[1]),
                        value7 = format!("{:02X}", rgba[2])
                    ));
                }
            } else {
                lines.push(tr!("pointer-off-the-canvas"));
            }
        }
        if options.length
            && let (Some(from), Some(to)) = (pressed, pointer)
            && viewport.contains(from)
        {
            let a = doc.view.to_picture(viewport, size, from);
            let b = doc.view.to_picture(viewport, size, to);
            let length = f64::from((b - a).length());
            lines.push(tr!("info-length", value = unit.show(length, dpi)));
        }
        if options.canvas {
            let view = (doc.view.zoom, doc.view.rotation);
            canvas_lines(&mut lines, size, dpi, storage.layers, view);
        }
        if options.memory {
            lines.push(tr!("info-memory", value = megabytes(storage.pixels)));
            metrics::details(&mut lines, doc, arena, storage, pages);
        }
        lines
    }

    /// The Information palette.
    pub(crate) fn info_tab(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let pad = theme.space(Space::P8);
        if body.width() <= 2.0 * pad || body.height() <= 2.0 * pad {
            return;
        }
        let options = self.extras.info;
        if options.memory
            && let Some(doc) = self.doc_mut()
        {
            doc.canvas_report.watch(cx.view.now);
        }
        let (storage, pages) = self
            .doc()
            .filter(|_| options.canvas || options.memory)
            .map(|doc| {
                metrics::sample(
                    ui.ctx(),
                    &cx.world.arena,
                    doc,
                    &self.gpu,
                    options.memory,
                    cx.view.now,
                )
            })
            .unwrap_or_default();
        let pressed = ui.ctx().input(|input| {
            input
                .pointer
                .primary_down()
                .then(|| input.pointer.press_origin())
                .flatten()
        });
        let lines = self.info_lines(cx, self.pointer, pressed, storage, pages);
        let mut inner = super::child(ui, body.shrink(pad), "picture-info");
        sue_wm::ui::ScrollView::vertical("sue-paint-info")
            .on(theme.panel)
            .show(&mut inner, theme, |ui| {
                ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
                for line in &lines {
                    property(ui, theme, line);
                }
            });
        // Pointer motion already requests a new frame. Refresh the
        // throttled measurements while idle only when they are visible.
        if self.doc().is_none() || (!options.memory && !options.canvas) {
            return;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }
}

/// A property row may be several lines high on a narrow dock. Give the
/// complete line to assistive technology even when its label is elided.
fn property(ui: &mut Ui, theme: &Theme, line: &str) {
    let Some((label, value)) = line.split_once("  ") else {
        crate::dialogs::note(ui, line, theme);
        return;
    };
    let density = Density::of(ui);
    let grid = sue_wm::ui::property_grid();
    let width = ui.available_width().max(1.0);
    let trial = Rect::from_min_size(ui.next_widget_position(), vec2(width, density.row()));
    let room = grid.cells(trial, density).field().width().max(1.0);
    let font = theme.text_font(TextRole::Body);
    let galley = ui
        .painter()
        .layout(value.to_owned(), font.clone(), theme.text, room);
    let height = density.row().max(galley.size().y + density.gap());
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, line));
    let row = grid.cells(rect, density);
    sue_wm::ui::property_label(ui, theme, row.label, label);
    let field = row.field();
    let top = if galley.rows.len() == 1 {
        sue_wm::ui::cap_centered_top(field.center().y, font.size)
    } else {
        field.center().y - galley.size().y * 0.5
    };
    ui.painter()
        .galley(pos2(field.left(), top), galley, theme.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn information_options_round_trip_as_text() {
        let options = InfoOptions {
            canvas: false,
            memory: false,
            coordinates: true,
            length: false,
            unit: Unit::Mm,
        };
        assert_eq!(InfoOptions::from_text(&options.to_text()), options);
        // An empty or broken file keeps the defaults.
        assert_eq!(InfoOptions::from_text(""), InfoOptions::default());
        assert_eq!(
            InfoOptions::from_text("unit furlong\nmemory"),
            InfoOptions::default()
        );
    }

    #[test]
    fn lengths_read_in_every_unit() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        // 300 pixels at 300 dpi are an inch.
        assert_eq!(Unit::Px.show(300.0, 300.0), "300 px");
        assert_eq!(Unit::In.show(300.0, 300.0), "1.00 in");
        assert_eq!(Unit::Cm.show(300.0, 300.0), "2.54 cm");
        assert_eq!(Unit::Mm.show(300.0, 300.0), "25.4 mm");
    }
}
