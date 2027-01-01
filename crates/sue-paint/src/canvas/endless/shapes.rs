//! Figures, filled shapes and the erasers that take whole lines or what
//! lies between two crossings of them, on an endless canvas.

use egui::{Pos2, Rect};
use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_picture::endless::live::Live;
use sue_picture::endless::{Cell, Kind, Knot, Line, corners, fitted, outline, store};
use sue_wm::{AppletContext, ArenaEdit};

use super::Plane;
use super::place::SIZE;
use crate::canvas::shape::{self, Guides, filled, outlined};
use crate::doc::Edit;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{POLYGON, SubTool};
use crate::vector::Erase;

/// The eraser on its way over lines.
#[derive(Debug)]
pub(crate) struct Erased {
    layer: EntityId,
    /// Where it was last, in units of `cell`, and half its width there.
    cell: Cell,
    last: [f64; 2],
    radius: f64,
    label: String,
    /// It takes whole lines, or else what lies between two crossings.
    whole: bool,
    /// It came over a filled shape, which has no crossings.
    filled: bool,
    /// What it took away so far.
    edit: Edit,
}

impl Erased {
    /// Puts back what it took away.
    pub(in crate::canvas) fn put_back(mut self, arena: &mut Arena) {
        // The lines it took are its own to give back: nothing came
        // between.
        let _ = self.edit.revert(arena);
    }

    /// What `edit` did is part of it.
    fn took(&mut self, edit: Edit) {
        let whole = std::mem::replace(&mut self.edit, Edit::new(String::new()));
        self.edit = whole.then(edit);
    }

    /// It goes along `way`, where a pixel of the screen is `pixel` units,
    /// and takes what lies between the crossings on either side of it.
    fn cut(&mut self, plane: &mut Plane, arena: &mut Arena, [from, to]: [[f64; 2]; 2], pixel: f64) {
        /// As many places on the way are looked at.
        const MOST: f64 = 200.0;
        let way = [to[0] - from[0], to[1] - from[1]];
        let steps = (way[0].hypot(way[1]) / (self.radius * 0.5))
            .ceil()
            .clamp(1.0, MOST) as u32;
        self.last = from;
        let all = plane.touched(arena, self.layer, &self.cell, [from, to], self.radius);
        // Not looked at yet: the next step starts from the same place.
        let Some(all) = all else {
            return;
        };
        if all.is_empty() {
            self.last = to;
            return;
        }
        for step in 1..=steps {
            let t = f64::from(step) / f64::from(steps);
            let at = [0, 1].map(|axis| from[axis] + way[axis] * t);
            let taken = plane.cut(
                arena,
                self.layer,
                &self.cell,
                at,
                [self.radius, pixel],
                || Edit::new(self.label.clone()),
            );
            let Some((edit, cells, filled)) = taken else {
                return;
            };
            self.last = at;
            self.filled |= filled;
            let Some(mut edit) = edit else {
                continue;
            };
            let before = arena.revision();
            if edit.apply(arena).is_err() {
                continue;
            }
            self.took(edit);
            plane.changed(arena, before, self.layer, &cells);
        }
    }
}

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

    /// The eraser that takes whole lines, or them up to an intersection,
    /// pressed at `pos`.
    pub(in crate::canvas) fn endless_erase_press(
        &mut self,
        pos: Pos2,
        sub: &SubTool,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let Some(place) = self.endless_place() else {
            return;
        };
        let at = place.view.to_picture(viewport, SIZE, pos);
        let label = crate::localize(&sub.name);
        self.gesture = Some(Gesture::EndlessErase(Box::new(Erased {
            layer,
            last: [at.x, at.y].map(f64::from),
            radius: f64::from(sub.tip.size.max(1.0)) * 0.5 / f64::from(place.view.zoom),
            cell: place.cell,
            edit: Edit::new(label.clone()),
            label,
            whole: Erase::of(sub.kind) == Erase::Whole,
            filled: false,
        })));
        self.endless_erase_drag(pos, viewport, cx);
    }

    /// It went on to `pos`: every line it touched is gone, or what it
    /// touched of them.
    pub(in crate::canvas) fn endless_erase_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let (Some(Gesture::EndlessErase(erased)), Some(plane)) = (
            self.gesture.as_mut(),
            self.docs
                .get_mut(self.active)
                .and_then(|doc| doc.endless.as_mut()),
        ) else {
            return;
        };
        // The view may have gone on to another cell.
        let mut last = erased.last;
        if let Some(map) = erased.cell.map(&place.cell) {
            last = map.at(last);
            erased.radius *= map.scale;
        }
        erased.cell = place.cell.clone();
        let to = place.view.to_picture(viewport, SIZE, pos);
        let to = [to.x, to.y].map(f64::from);
        if !erased.whole {
            let pixel = 1.0 / f64::from(place.view.zoom);
            erased.cut(plane, &mut cx.world.arena, [last, to], pixel);
            return;
        }
        let hit = plane.touched(
            &cx.world.arena,
            erased.layer,
            &place.cell,
            [last, to],
            erased.radius,
        );
        // Not looked at yet: the next step starts from the same place.
        let Some(hit) = hit else {
            erased.last = last;
            return;
        };
        erased.last = to;
        for (cell, orders) in hit {
            let mut edit = store::remove(
                &cx.world.arena,
                Edit::new(erased.label.clone()),
                cell,
                &orders,
            );
            let before = cx.world.arena.revision();
            if edit.apply(&mut cx.world.arena).is_err() {
                continue;
            }
            erased.took(edit);
            plane.changed(&cx.world.arena, before, erased.layer, &[cell]);
        }
    }

    /// It lifted: what it took away is one undo step.
    pub(in crate::canvas) fn endless_erase_release(
        &mut self,
        erased: Erased,
        cx: &mut AppletContext<'_>,
    ) {
        if !erased.edit.is_empty() {
            cx.record(ArenaEdit(erased.edit));
        } else if erased.filled && !erased.whole {
            cx.notify(tr!("endless-erase-filled"));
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
