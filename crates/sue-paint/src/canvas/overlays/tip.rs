//! The resting brush footprint. Sample the selected mask in tip space,
//! then place its outer contour on the canvas. Paper, pressure and random
//! per-dab dynamics do not move the cursor as the pointer travels.

use super::marks;
use crate::{brush::TipShape, tools::SubTool, view::View};
use egui::{Painter, Pos2, Rect, Shape, Vec2, emath::Rot2};
use sue_brush::pixel::PixelTip;
use sue_wm::Theme;

pub(super) struct Outline<'a> {
    pub sub: &'a SubTool,
    pub view: View,
    pub mask: bool,
    /// Where the canvas is on the screen and how large the picture is, so
    /// a pixel tip shows the pixels it would lay.
    pub canvas: Option<(Rect, [u32; 2])>,
}

impl Outline<'_> {
    pub fn radius(&self, theme: &Theme) -> f32 {
        let tip = &self.sub.tip;
        let scale = if tip.screen_size { 1.0 } else { self.view.zoom };
        (tip.size * 0.5 * scale).max(marks::speck_mid(theme))
    }

    pub fn paint(&self, painter: &Painter, at: Pos2, theme: &Theme) {
        let radius = self.radius(theme);
        let [dark, light] = marks::outline_strokes(theme);
        if let Some(path) = self.pixels(at, theme) {
            painter.add(Shape::closed_line(path.clone(), dark));
            painter.add(Shape::closed_line(path, light));
            return;
        }
        if let Some(path) = self.path(at, radius) {
            painter.add(Shape::closed_line(path.clone(), dark));
            painter.add(Shape::closed_line(path, light));
        } else {
            painter.circle_stroke(at, radius, dark);
            painter.circle_stroke(at, radius, light);
        }
        painter.circle_filled(at, marks::speck(theme), marks::outline_tones()[2]);
    }

    /// The outline of the pixels a pixel tip lays with the pen at `at`;
    /// `None` where they are too small on the screen to tell apart.
    fn pixels(&self, at: Pos2, theme: &Theme) -> Option<Vec<Pos2>> {
        let pixel = self.sub.brush_rows.pixel?;
        let (viewport, size) = self.canvas?;
        let tip = pixel.pixels(self.sub.tip.size);
        if tip.size() as f32 * self.view.zoom < marks::speck_mid(theme) * 4.0 {
            return None;
        }
        let place = self.view.to_picture(viewport, size, at);
        let [x, y] = PixelTip::corner(self.sub.tip.size, [place.x, place.y]);
        let screen = |column: i32, row: i32| {
            let place = egui::pos2((x + column) as f32, (y + row) as f32);
            self.view.to_screen(viewport, size, place)
        };
        // Down the right side, and back up the left one.
        let rows = || (0..tip.size()).filter_map(|row| Some((row, tip.row(row)?)));
        let right = rows().flat_map(|(row, (_, to))| [(to, row), (to, row + 1)]);
        let left = rows()
            .rev()
            .flat_map(|(row, (from, _))| [(from, row + 1), (from, row)]);
        let mut corners: Vec<(i32, i32)> = right.chain(left).collect();
        corners.dedup();
        Some(corners.into_iter().map(|(x, y)| screen(x, y)).collect())
    }

    fn path(&self, at: Pos2, radius: f32) -> Option<Vec<Pos2>> {
        if self.mask {
            return None;
        }
        let tip = &self.sub.tip;
        let rows = self.sub.brush_rows.preset.as_ref();
        let id = rows
            .and_then(|r| r.tips.first())
            .copied()
            .unwrap_or(tip.shape);
        let shape = crate::brush::shape(id)?;
        let aspect = rows.map_or(1.0, |r| r.thickness.clamp(0.01, 1.0));
        let angle = tip.angle - rows.map_or(0.0, |r| r.unturned(0.0));
        let turn = Rot2::from_angle(angle.to_radians());
        let rotate = Rot2::from_angle(self.view.rotation.to_radians());
        let flip = Vec2::new(
            if self.view.flip_h { -radius } else { radius },
            if self.view.flip_v { -radius } else { radius },
        );
        let points = contour(&shape);
        (points.len() >= 3).then(|| {
            points
                .into_iter()
                .map(|p| {
                    let oriented = turn * Vec2::new(p.x, p.y * aspect);
                    at + rotate * (oriented * flip)
                })
                .collect()
        })
    }
}

/// Cast from the outside so small holes in the face do not break the
/// outline. The sampling budget is independent of brush size and zoom.
fn contour(shape: &TipShape) -> Vec<Vec2> {
    const RAYS: usize = 72;
    const STEPS: usize = 56;
    let mut path = Vec::with_capacity(RAYS);
    for i in 0..RAYS {
        let ray = Vec2::angled(i as f32 * std::f32::consts::TAU / RAYS as f32);
        let edge = ray / ray.x.abs().max(ray.y.abs());
        for step in (1..=STEPS).rev() {
            let p = edge * (step as f32 / STEPS as f32);
            if shape.at(p.x, p.y) >= 0.30 {
                path.push(p);
                break;
            }
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;

    #[test]
    fn selected_lead_drives_the_outline_and_masks_stay_round() {
        let sub = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
        let mut lead = Outline {
            sub: &sub,
            view: View::default(),
            mask: false,
            canvas: None,
        };
        let path = lead.path(Pos2::ZERO, 11.25).unwrap();
        let shape = crate::brush::shape(sub.tip.shape).unwrap();
        assert!(path.len() >= 64);
        let radial = path.iter().map(|p| p.to_vec2().length());
        assert!(radial.clone().fold(f32::INFINITY, f32::min) + 1.0 < radial.fold(0.0, f32::max));
        for p in path {
            assert!(shape.at(p.x / 11.25, p.y / 11.25) > 0.29);
        }
        lead.mask = true;
        assert!(lead.path(Pos2::ZERO, 11.25).is_none());
    }

    #[test]
    fn a_pixel_tip_shows_the_very_pixels_it_lays() {
        let mut sub = SubTool::builtin(Tool::Pen, "Pixel pen").unwrap();
        sub.tip.size = 2.0;
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(320.0));
        let view = View {
            zoom: 10.0,
            ..View::default()
        };
        let tip = Outline {
            sub: &sub,
            view,
            mask: false,
            canvas: Some((viewport, [32, 32])),
        };
        let theme = Theme::from_rice(&sue_rice::RiceSchema::new());
        // Anywhere in the middle of four pixels: the square of the four.
        for place in [egui::pos2(9.6, 20.4), egui::pos2(10.4, 19.7)] {
            let at = view.to_screen(viewport, [32, 32], place);
            let path = tip.pixels(at, &theme).unwrap();
            let shown = Rect::from_points(&path);
            let want = Rect::from_min_max(
                view.to_screen(viewport, [32, 32], egui::pos2(9.0, 19.0)),
                view.to_screen(viewport, [32, 32], egui::pos2(11.0, 21.0)),
            );
            assert!(shown.min.distance(want.min) < 0.01 && shown.max.distance(want.max) < 0.01);
        }
    }
}
