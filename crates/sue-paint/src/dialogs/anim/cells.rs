//! File, Import, Sprite Sheet: a picture cut into cells, each a cel of a
//! new animation, with the grid over the picture while it is set.

use std::sync::Arc;

use egui::{
    CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, pos2, vec2,
};
use sue_core::RasterTile2D;
use sue_io::ase::{Ase, Cel, Frame, Layer, Note};
use sue_io::picture_ops::{Filter, Resize, resize, resized};
use sue_io::sheet::{Cells, Grid};
use sue_wm::ui::Space;

use super::*;

/// How high the preview is, in points.
const PREVIEW: f32 = 260.0;
/// The grid is not drawn closer than this, in points.
const CLOSEST: f32 = 4.0;

/// The sheet and how it is cut.
#[derive(Clone)]
pub(crate) struct Form {
    name: String,
    sheet: Arc<RasterTile2D>,
    texture: Option<TextureHandle>,
    /// Columns and rows are set, not the cells' size.
    by_count: bool,
    cell: [u32; 2],
    count: [u32; 2],
    offset: [u32; 2],
    gap: [u32; 2],
    ms: u32,
    /// How many cells have pixels, for the grid it was counted with.
    filled: Option<(Grid, usize)>,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("name", &self.name)
            .field("grid", &self.grid())
            .finish_non_exhaustive()
    }
}

/// The cells a sheet of `size` most likely has: the largest squares that
/// fill it, of a usual size where it is a square itself.
fn guess([width, height]: [u32; 2]) -> [u32; 2] {
    let (mut side, mut rest) = (width, height);
    while rest > 0 {
        (side, rest) = (rest, side % rest);
    }
    let short = width.min(height);
    if width != height && side <= 128 && (side >= 8 || side == short) {
        return [side, side];
    }
    let usual = [64, 48, 32, 24, 16, 8].into_iter();
    let mut fits = usual.filter(|cell| side.is_multiple_of(*cell) && short > *cell);
    fits.next().map_or([width, height], |side| [side, side])
}

/// The sheet as a picture for the screen, a large one made smaller.
fn shown(sheet: &RasterTile2D) -> egui::ColorImage {
    let (width, height) = (sheet.width(), sheet.height());
    let size = resized(width, height, Resize::Fit(2048, 2048));
    let size = (size.0.min(width), size.1.min(height));
    let rgba = sheet.bytes().unwrap_or_default();
    let rgba = resize(rgba, (width, height), size, Filter::Nearest);
    egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &rgba)
}

impl Form {
    pub fn new(name: String, sheet: RasterTile2D) -> Self {
        let size = [sheet.width(), sheet.height()];
        let cell = guess(size);
        Self {
            name,
            sheet: Arc::new(sheet),
            texture: None,
            by_count: false,
            cell,
            count: [0, 1].map(|axis| (size[axis] / cell[axis].max(1)).max(1)),
            offset: [0, 0],
            gap: [0, 0],
            ms: 100,
            filled: None,
        }
    }

    fn size(&self) -> [u32; 2] {
        [self.sheet.width(), self.sheet.height()]
    }

    fn grid(&self) -> Grid {
        if self.by_count {
            Grid::by_count(self.size(), self.count, self.offset, self.gap)
        } else {
            Grid {
                cell: self.cell,
                offset: self.offset,
                gap: self.gap,
                count: [0, 0],
            }
        }
    }

    /// How many of `cells` have pixels.
    fn filled(&mut self, grid: Grid, cells: &Cells) -> usize {
        if let Some((known, count)) = self.filled
            && known == grid
        {
            return count;
        }
        let rgba = self.sheet.bytes().unwrap_or_default();
        let width = self.sheet.width() as usize;
        let wide = grid.cell[0] as usize * 4;
        let count = cells
            .corners
            .iter()
            .filter(|corner| {
                (corner[1]..corner[1] + grid.cell[1]).any(|y| {
                    let at = (y as usize * width + corner[0] as usize) * 4;
                    let line = rgba.get(at..at + wide).unwrap_or_default();
                    line.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0)
                })
            })
            .count();
        self.filled = Some((grid, count));
        count
    }

    pub fn ui(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let mut outcome = Outcome::Open;
        let grid = self.grid();
        let cells = grid.cells(self.size());
        self.preview(ui, &grid, &cells, theme);
        let [width, height] = self.size();
        wm_ui::form_grid(ui, "anim-cells-form", theme, |form| {
            form.row(&tr!("cells-by"), |ui| {
                let ways = [tr!("cells-by-size"), tr!("cells-by-count")];
                let now = usize::from(self.by_count);
                let strip = wm_ui::segmented("anim-cells-by", &ways, Some(now));
                if let Some(way) = strip.show(ui, theme).picked {
                    // What is seen stays when the way changes.
                    if way == 1 {
                        self.count = cells.count.map(|count| count.max(1));
                    } else {
                        self.cell = grid.cell;
                    }
                    self.by_count = way == 1;
                }
            });
            let mut pair = |salt: &str, name: &str, both: &mut [u32; 2], least, unit| {
                form.row(name, |ui| {
                    ui.horizontal(|ui| {
                        for (axis, value) in both.iter_mut().enumerate() {
                            let salt = format!("anim-cells-{salt}-{axis}");
                            let most = [width, height][axis].max(least);
                            whole(ui, &salt, value, least..=most, unit, theme);
                        }
                    });
                });
            };
            if self.by_count {
                pair("count", &tr!("cells-count"), &mut self.count, 1, "");
            } else {
                pair("size", &tr!("cells-size"), &mut self.cell, 1, " px");
            }
            pair("offset", &tr!("cells-offset"), &mut self.offset, 0, " px");
            pair("gap", &tr!("cells-gap"), &mut self.gap, 0, " px");
            form.row(&tr!("cells-time"), |ui| {
                whole(
                    ui,
                    "anim-cells-time",
                    &mut self.ms,
                    1..=60_000,
                    " ms",
                    theme,
                );
            });
        });
        let grid = self.grid();
        let cells = grid.cells([width, height]);
        let count = self.filled(grid, &cells);
        let [wide, high] = grid.cell;
        let note = if count > 0 {
            tr!("cells-made", count = count, width = wide, height = high)
        } else {
            tr!("cells-none")
        };
        help(ui, &note, theme);
        ok_cancel(ui, &mut outcome);
        if count == 0 {
            Outcome::Invalid
        } else {
            outcome
        }
    }

    fn preview(&mut self, ui: &mut Ui, grid: &Grid, cells: &Cells, theme: &Theme) {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), PREVIEW), Sense::hover());
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        painter.rect_filled(area, theme.control_radius, theme.pill);
        let [width, height] = self.size();
        let well = area.shrink(theme.space(Space::P8));
        let scale = (well.width() / width as f32).min(well.height() / height as f32);
        // Whole pixels where there is room for them.
        let scale = if scale >= 1.0 { scale.floor() } else { scale };
        let sheet =
            Rect::from_center_size(well.center(), vec2(width as f32, height as f32) * scale);
        if self.texture.is_none() {
            self.texture = Some(ui.ctx().load_texture(
                "sue-sprite-sheet",
                shown(&self.sheet),
                TextureOptions::NEAREST,
            ));
        }
        sue_wm::checker_fill(&painter, sheet, 0.0, theme.space(Space::P8));
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                sheet,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                crate::panels::run_button::UNTINTED,
            );
        }
        let closest = (0..2)
            .map(|axis| (grid.cell[axis] + grid.gap[axis]) as f32 * scale)
            .fold(f32::MAX, f32::min);
        if closest < CLOSEST {
            return;
        }
        // Light over dark, so it shows on every picture.
        let lines = [
            Stroke::new(Theme::STRONG_STROKE, theme.panel),
            Stroke::new(wm_ui::hairline_width(), theme.text),
        ];
        let square = CornerRadius::default();
        let [wide, high] = grid.cell;
        let side = vec2(wide as f32, high as f32) * scale;
        for [x, y] in &cells.corners {
            let corner = sheet.min + vec2(*x as f32, *y as f32) * scale;
            let cell = Rect::from_min_size(corner, side);
            for line in lines {
                painter.rect_stroke(cell, square, line, StrokeKind::Inside);
            }
        }
    }

    /// The cells as a file of one layer, the empty ones left out. Cells
    /// that look the same are one cel.
    fn cut(&self) -> Ase {
        let (grid, size) = (self.grid(), self.size());
        let rgba = self.sheet.bytes().unwrap_or_default();
        let mut ase = Ase {
            width: grid.cell[0],
            height: grid.cell[1],
            layers: vec![Layer {
                name: tr!("animation-folder-2"),
                ..Layer::default()
            }],
            ..Ase::default()
        };
        let mut known: Vec<usize> = Vec::new();
        for corner in grid.cells(size).corners {
            let pixels = grid.take(size, rgba, corner);
            if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
                continue;
            }
            let same = known.iter().copied();
            let mut same = same.filter(|at| *ase.drawings[*at].rgba == *pixels);
            let drawing = same.next().unwrap_or_else(|| {
                let at = ase.add(grid.cell[0], grid.cell[1], pixels);
                known.push(at);
                at
            });
            ase.frames.push(Frame {
                ms: u16::try_from(self.ms).unwrap_or(u16::MAX),
                cels: vec![Cel {
                    layer: 0,
                    drawing,
                    at: [0, 0],
                    opacity: 255,
                    note: Note::default(),
                }],
            });
        }
        ase
    }

    pub fn apply(self, paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
        paint.open_cells(cx, &self.name, &self.cut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::PixelFormat;

    #[test]
    fn a_sheet_is_cut_as_it_most_likely_was_made() {
        for (size, cell) in [
            ([128, 32], [32, 32]),
            ([16, 64], [16, 16]),
            ([128, 64], [64, 64]),
            ([192, 128], [64, 64]),
            ([288, 192], [96, 96]),
            ([512, 256], [64, 64]),
            ([64, 64], [32, 32]),
            ([96, 80], [16, 16]),
            ([50, 37], [50, 37]),
            ([1, 1], [1, 1]),
        ] {
            assert_eq!(guess(size), cell, "{size:?}");
        }
    }

    #[test]
    fn empty_cells_are_left_out_and_equal_ones_are_one_cel() {
        // Four cells of 2 by 2: red, nothing, blue, red.
        let mut rgba = vec![0; 8 * 2 * 4];
        for (cell, color) in [
            (0, [255, 0, 0, 255]),
            (2, [0, 0, 255, 255]),
            (3, [255, 0, 0, 255]),
        ] {
            for y in 0..2 {
                for x in 0..2 {
                    rgba[(y * 8 + cell * 2 + x) * 4..][..4].copy_from_slice(&color);
                }
            }
        }
        let sheet = RasterTile2D::from_bytes(8, 2, PixelFormat::Rgba8, rgba).unwrap();
        let mut form = Form::new("Walk".to_owned(), sheet);
        let grid = form.grid();
        assert_eq!(form.filled(grid, &grid.cells([8, 2])), 3);
        let ase = form.cut();
        assert_eq!((ase.width, ase.height), (2, 2));
        assert_eq!(ase.drawings.len(), 2);
        let shown: Vec<usize> = ase
            .frames
            .iter()
            .map(|frame| frame.cels[0].drawing)
            .collect();
        assert_eq!(shown, [0, 1, 0]);
        assert!(ase.frames.iter().all(|frame| frame.ms == 100));
    }
}
