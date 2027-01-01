//! Figures and filled shapes on an endless canvas.

use egui::{Pos2, Rect};
use sue_core::EntityId;
use sue_picture::endless::live::Live;
use sue_picture::endless::{Kind, Knot, Line, corners, fitted, outline};
use sue_wm::AppletContext;

use super::place::SIZE;
use crate::canvas::shape::{self, Guides, filled, outlined};
use crate::studio::SuePaint;
use crate::tools::{POLYGON, SubTool};

/// The knots of the figure through `points`: with `sharp` the ways
/// between them are straight, else the points are taken from a curve.
fn path(points: &[[f32; 2]], sharp: bool, radius: f64, strength: f32) -> Vec<Knot> {
    let knots: Vec<Knot> = points
        .iter()
        .map(|at| Knot {
            strength,
            ..Knot::new(at.map(f64::from), radius)
        })
        .collect();
    if sharp {
        corners(&knots)
    } else {
        fitted(&knots)
    }
}

impl SuePaint {
    /// A figure's line through `points` (picture pixels) with the sub
    /// tool's width, opacity and hardness. `false` when the picture is not
    /// an endless canvas.
    pub(in crate::canvas) fn endless_line(
        &mut self,
        points: &[[f32; 2]],
        sharp: bool,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        if !self.endless(&cx.world.arena) {
            return false;
        }
        let Some(layer) = self.endless_target(cx) else {
            return true;
        };
        if let Some(line) = self.endless_stroked(points, sharp, sub) {
            self.endless_put(layer, vec![line], &crate::localize(&sub.name), cx);
        }
        true
    }

    /// The line of `sub` through `points`; `None` when it goes nowhere.
    fn endless_stroked(&self, points: &[[f32; 2]], sharp: bool, sub: &SubTool) -> Option<Line> {
        let zoom = f64::from(self.doc()?.view.zoom);
        let radius = f64::from(sub.tip.size.max(0.5)) * 0.5 / zoom;
        let strength = sub.tip.opacity.clamp(0.0, 1.0);
        (points.len() > 1).then(|| Line {
            hardness: sub.tip.hardness.clamp(0.0, 1.0),
            knots: path(points, sharp, radius, strength),
            ..self.endless_paint(sub)
        })
    }

    /// The inside of an outline in `color`, or taken away when none is
    /// drawn with.
    fn endless_filled(&self, knots: Vec<Knot>, color: [u8; 3], opacity: f32) -> Line {
        Line {
            order: 0,
            part: 0,
            kind: if self.transparent {
                Kind::Hole
            } else {
                Kind::Shape
            },
            color: crate::color::unit(color),
            opacity: opacity.clamp(0.0, 1.0),
            hardness: 1.0,
            brushed: None,
            knots,
        }
    }

    /// The Figure tool's filled shapes, dragged from `from` to `to`.
    /// `false` when the picture is not an endless canvas.
    pub(in crate::canvas) fn endless_figure(
        &mut self,
        from: Pos2,
        to: Pos2,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        if !self.endless(&cx.world.arena) {
            return false;
        }
        let Some(layer) = self.endless_target(cx) else {
            return true;
        };
        let shift = self.modifiers.shift;
        let figure = shape::outline(
            sub,
            [from.x, from.y],
            [to.x, to.y],
            shift,
            &Guides::default(),
        );
        let mut points = figure.points;
        if figure.closed
            && let Some(first) = points.first().copied()
        {
            points.push(first);
        }
        let sharp = match sub.mode {
            2 | 4 => false,
            1 | 3 | POLYGON => sub.roundness < 0.5,
            _ => true,
        };
        let mut lines = Vec::new();
        if filled(sub) {
            // Line and fill: the inside in the other drawing color.
            let color = match (outlined(sub), self.sub_active) {
                (true, true) => self.main,
                (true, false) => self.sub,
                (false, _) => self.drawing_color(),
            };
            let knots = path(&points, sharp, 0.0, 1.0);
            lines.push(self.endless_filled(knots, color, sub.tip.opacity));
        }
        if outlined(sub) {
            lines.extend(self.endless_stroked(&points, sharp, sub));
        }
        self.endless_put(layer, lines, &crate::localize(&sub.name), cx);
        true
    }

    /// What was drawn round with Lasso fill, filled.
    pub(in crate::canvas) fn endless_lasso(
        &mut self,
        points: &[[f32; 2]],
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let points: Vec<[f64; 2]> = points.iter().map(|at| at.map(f64::from)).collect();
        let knots = outline(&points);
        if knots.is_empty() {
            return;
        }
        let line = self.endless_filled(knots, self.drawing_color(), sub.tip.opacity);
        self.endless_put(layer, vec![line], &crate::localize(&sub.name), cx);
    }

    /// Lays `lines`, in units of the cell the view is over, onto `layer`.
    /// The last one shows at once when it is no filled shape.
    fn endless_put(
        &mut self,
        layer: EntityId,
        lines: Vec<Line>,
        label: &str,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let Some(line) = lines.last() else {
            return;
        };
        let inked = lines.iter().any(|line| !line.kind.erases());
        if !line.kind.is_filled()
            && let Some(plane) = self
                .docs
                .get_mut(self.active)
                .and_then(|doc| doc.endless.as_mut())
        {
            let tiles = &mut plane.tiles;
            let paint = Line {
                knots: Vec::new(),
                ..line.clone()
            };
            tiles.begin(
                Live::new(layer, paint, place.cell.clone(), tiles.level()),
                None,
            );
            tiles.go_on(&line.flattened(), &[]);
        }
        self.endless_keep(layer, &place.cell, lines, label, cx);
        if inked {
            let color = self.drawing_color();
            self.recent.push(color);
        }
    }

    /// The color that shows at `pos`; `None` where nothing is painted yet.
    pub(in crate::canvas) fn endless_color(&self, pos: Pos2, viewport: Rect) -> Option<[u8; 3]> {
        let place = self.endless_place()?;
        let plane = self.doc()?.endless.as_ref()?;
        let at = place.view.to_picture(viewport, SIZE, pos);
        plane.color(&place.cell, [at.x, at.y].map(f64::from))
    }
}
