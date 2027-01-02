//! Object edits for speech. Moving a body carries only its own words
//! and tails. Grabbing the lettering or a tail tip edits just that part.

use super::*;
use crate::canvas::marks;
use crate::studio::Gesture;
use egui::{Painter, Stroke};
use sue_wm::Theme;

/// What a press looks for speech on: every layer but the paper.
pub(super) const ON_SPEECH: crate::fill::Exclude = crate::fill::Exclude {
    drafts: false,
    text: false,
    paper: true,
    locked: false,
    editing: false,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Corner(usize),
    Tip,
    Words,
}

/// Coordinates stay in picture space throughout a drag. Pixels and
/// geometry are changed once on release in the same transaction.
#[derive(Clone, Debug)]
pub(crate) struct Drag {
    layer: EntityId,
    part: Part,
    index: usize,
    start: Pos2,
    by: Point,
    snap: bool,
    base: Vec<Shape>,
    tails: Vec<Option<usize>>,
    text: Option<(EntityId, Bounds)>,
}

fn corners([x0, y0, x1, y1]: Bounds) -> [Point; 4] {
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn center([x0, y0, x1, y1]: Bounds) -> Point {
    [(x0 + x1) * 0.5, (y0 + y1) * 0.5]
}

fn shifted([x, y]: Point, [dx, dy]: Point) -> Point {
    [x + dx, y + dy]
}

fn resize([mut x0, mut y0, mut x1, mut y1]: Bounds, [dx, dy]: Point, corner: usize) -> Bounds {
    if matches!(corner, 0 | 3) {
        x0 = (x0 + dx).min(x1 - 4.);
    } else {
        x1 = (x1 + dx).max(x0 + 4.);
    }
    if corner < 2 {
        y0 = (y0 + dy).min(y1 - 4.);
    } else {
        y1 = (y1 + dy).max(y0 + 4.);
    }
    [x0, y0, x1, y1]
}

impl Drag {
    pub(crate) fn to(&mut self, p: Pos2) {
        let delta = p - self.start;
        let movement = if self.snap && matches!(self.part, Part::Body | Part::Words) {
            let step = std::f32::consts::FRAC_PI_4;
            egui::Vec2::angled((delta.angle() / step).round() * step) * delta.length()
        } else {
            delta
        };
        self.by = [movement.x.round(), movement.y.round()];
    }

    /// Scale the position of the words without scaling their font.
    fn map(&self, point: Point) -> Point {
        let Part::Corner(corner) = self.part else {
            return shifted(point, self.by);
        };
        let bounds @ [x0, y0, x1, y1] = self.base[self.index].bounds();
        let [a, b, c, d] = resize(bounds, self.by, corner);
        [
            a + (point[0] - x0) * (c - a) / (x1 - x0).max(1.),
            b + (point[1] - y0) * (d - b) / (y1 - y0).max(1.),
        ]
    }

    fn text_delta(&self, bounds: Bounds) -> Point {
        let [x, y] = center(bounds);
        let [a, b] = self.map([x, y]);
        [a - x, b - y]
    }

    fn affects(&self, i: usize) -> bool {
        i == self.index || (self.part != Part::Tip && self.tails[i] == Some(self.index))
    }

    fn carried(&self, shape: &Shape) -> Shape {
        match shape {
            Shape::Tail([a, b, tip]) if self.part == Part::Tip => {
                Shape::Tail([*a, *b, shifted(*tip, self.by)])
            }
            shape => shape.mapped(&|point| self.map(point)),
        }
    }

    /// Its shapes where the drag puts them.
    fn shapes(&self) -> Vec<Shape> {
        let all = self.base.iter().enumerate();
        all.map(|(i, shape)| {
            if self.affects(i) {
                self.carried(shape)
            } else {
                shape.clone()
            }
        })
        .collect()
    }

    pub(crate) fn outlines(&self) -> Vec<Vec<Point>> {
        let moved = self.base.iter().enumerate();
        let moved = moved.filter(|(i, _)| self.affects(*i));
        let mut paths: Vec<_> = moved
            .map(|(_, shape)| match self.carried(shape) {
                Shape::Tail(points) => points.to_vec(),
                Shape::Drawn(points) => points,
                shape => corners(shape.bounds()).to_vec(),
            })
            .collect();
        if let Some((_, bounds)) = self.text {
            let by = self.text_delta(bounds);
            paths.push(corners(bounds).map(|p| shifted(p, by)).to_vec());
        }
        paths
    }

    fn unlocked(&self, arena: &Arena) -> bool {
        editable(arena, self.layer) && self.text.is_none_or(|(text, _)| editable(arena, text))
    }

    /// The edit that keeps the drag. It fails on a layer that is locked or
    /// changed meanwhile.
    pub(super) fn edit(&self, arena: &Arena, size: [u32; 2]) -> Result<Edit, String> {
        let protected = || tr!("balloon-protected");
        if !self.unlocked(arena) {
            return Err(protected());
        }
        let mut edit = if self.part == Part::Words {
            Edit::new(tr!("edit-text"))
        } else {
            if world_shapes(arena, self.layer) != self.base {
                return Err(protected());
            }
            let label = match self.part {
                Part::Corner(_) => tr!("balloon-resize"),
                Part::Tip => tr!("balloon-tail"),
                _ => tr!("balloon-move"),
            };
            redraw(arena, self.layer, &self.shapes(), &label)?
        };
        if let Some((id, bounds)) = self.text {
            let by = self.text_delta(bounds);
            if by != [0., 0.] {
                let words = arena.get_by_id(id).ok().and_then(Lettering::of);
                let moved = words
                    .map(|words| words.moved(by, 1.0))
                    .and_then(|words| lettering::retext(arena, id, &words, size[0], size[1]));
                edit = edit.then(moved.ok_or_else(protected)?);
            }
        }
        Ok(edit)
    }
}

/// Hit the part under the pointer. A tail emerging through a body must
/// not steal drags from that body's interior.
fn hit(
    shapes: &[Shape],
    tails: &[Option<usize>],
    selected: Option<usize>,
    p: Point,
    reach: f32,
    line: f32,
) -> Option<(usize, Part)> {
    let near = |[x, y]: Point| (x - p[0]).hypot(y - p[1]) <= reach;
    if let Some(index) = selected {
        for (i, s) in shapes.iter().enumerate().rev() {
            if tails[i] == Some(index)
                && let Shape::Tail([_, _, tip]) = s
                && near(*tip)
            {
                return Some((i, Part::Tip));
            }
        }
        if let Some(bounds) = shapes.get(index).and_then(Shape::balloon)
            && let Some(corner) = corners(bounds).into_iter().position(near)
        {
            return Some((index, Part::Corner(corner)));
        }
    }
    if let Some(i) = shapes.iter().enumerate().rev().find_map(|(i, shape)| {
        (tails[i].is_none() && shape.balloon().is_some() && shape.distance(p) <= line).then_some(i)
    }) {
        return Some((i, Part::Body));
    }
    shapes.iter().enumerate().rev().find_map(|(i, shape)| {
        if shape.distance(p) > line {
            return None;
        }
        Some((
            i,
            if matches!(shape, Shape::Tail(_)) {
                Part::Tip
            } else {
                Part::Body
            },
        ))
    })
}

impl SuePaint {
    fn selected_body(
        &self,
        arena: &Arena,
        layer: EntityId,
        shapes: &[Shape],
        tails: &[Option<usize>],
    ) -> Option<usize> {
        if self.layer() != Some(layer) {
            return self
                .layer()
                .and_then(|id| Body::of_text(arena, id))
                .filter(|body| body.layer == layer)
                .map(|body| body.index)
                .filter(|&i| i < shapes.len());
        }
        self.comic_picked
            .as_ref()
            .filter(|(id, _)| *id == layer)
            .and_then(|(_, list)| list.first().copied())
            .filter(|&i| shapes.get(i).and_then(Shape::balloon).is_some() && tails[i].is_none())
            .or_else(|| {
                shapes.iter().enumerate().rev().find_map(|(i, shape)| {
                    (tails[i].is_none() && shape.balloon().is_some()).then_some(i)
                })
            })
    }

    pub(super) fn balloon_drag_at(
        &self,
        arena: &Arena,
        layer: EntityId,
        p: Pos2,
        reach: f32,
        snap: bool,
    ) -> Option<Drag> {
        let current = arena.get_by_id(layer).ok()?;
        let speech = match current.class() {
            manga::BALLOON => Some(layer),
            doc::TEXT => Body::of_text(arena, layer).map(|body| body.layer),
            _ => return None,
        };
        // The text hit box includes spaces between glyphs.
        let text = |id: EntityId| {
            let bounds = word_box(arena.get_by_id(id).ok()?)?;
            (visible(arena, id) && contains(bounds, p, 0.)).then_some((id, bounds))
        };
        if let Some((id, bounds)) = text(layer).or_else(|| {
            let balloon = speech?;
            arena
                .relations()
                .targets(balloon, WORDS)
                .into_iter()
                .filter(|&id| Body::of_text(arena, id).is_some_and(|body| body.layer == balloon))
                .find_map(text)
        }) {
            return Some(Drag {
                layer: id,
                part: Part::Words,
                index: 0,
                start: p,
                by: [0.; 2],
                snap,
                base: Vec::new(),
                tails: Vec::new(),
                text: Some((id, bounds)),
            });
        }
        let layer = speech?;
        if !visible(arena, layer) {
            return None;
        }
        let shapes = world_shapes(arena, layer);
        let tails = owners(arena, layer, &shapes);
        let selected = self.selected_body(arena, layer, &shapes, &tails);
        let (index, part) = hit(
            &shapes,
            &tails,
            selected,
            [p.x, p.y],
            reach,
            doc::comic::balloon_line(arena, layer),
        )?;
        let words = if part == Part::Tip {
            None
        } else if let Some(id) = (Body { layer, index }).words(arena) {
            // Text that is fully outside the canvas has no ink box.
            // Keep it attached so moving the balloon back recovers it.
            let entity = arena.get_by_id(id).ok()?;
            let bounds = word_box(entity).or_else(|| {
                let [x, y] = shifted(Lettering::of(entity)?.at, offset(arena, id));
                Some([x, y, x, y])
            })?;
            Some((id, bounds))
        } else {
            None
        };
        Some(Drag {
            layer,
            part,
            index,
            start: p,
            by: [0.; 2],
            snap,
            base: shapes,
            tails,
            text: words,
        })
    }

    pub(crate) fn balloon_object_press(
        &mut self,
        p: Pos2,
        zoom: f32,
        snap: bool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let arena = &cx.world.arena;
        let Some(active) = self.layer() else {
            return false;
        };
        if self
            .doc()
            .is_some_and(|doc| doc.mask_edit || !doc.picked.is_empty())
        {
            return false;
        }
        let active_speech = arena
            .get_by_id(active)
            .is_ok_and(|e| matches!(e.class(), manga::BALLOON | doc::TEXT));
        let reach = 9. / zoom.max(0.01);
        let pressed = if active_speech {
            self.balloon_drag_at(arena, active, p, reach, snap)
        } else {
            None
        };
        let found = pressed.or_else(|| {
            // Keep existing vector and raster object drags on their own
            // visible paint. A speech layer elsewhere can be picked by
            // clicking directly on it, including after reopening a page.
            if !active_speech
                && (crate::vector::is_vector(arena, active)
                    || !picture::layers(arena, self.picture()?).iter().any(|&id| {
                        arena
                            .get_by_id(id)
                            .is_ok_and(|e| e.class() == manga::BALLOON)
                    }))
            {
                return None;
            }
            let top = self.layer_painted_at(arena, p, ON_SPEECH)?;
            if top == active || doc::folder_of(arena, top) != self.speech_folder(arena) {
                return None;
            }
            self.balloon_drag_at(arena, top, p, reach, snap)
        });
        let Some(drag) = found else {
            // A missed speech shape must not turn into a raster move.
            return active_speech;
        };
        if !drag.unlocked(arena) {
            cx.fail(tr!("balloon-protected"));
            return true;
        }
        self.pick_layers(arena, &[drag.layer], crate::select::Op::Replace);
        if drag.part != Part::Words {
            let index = drag.tails[drag.index].unwrap_or(drag.index);
            self.comic_picked = Some((drag.layer, vec![index]));
        }
        self.gesture = Some(Gesture::Comic(Box::new(ComicEdit::Balloon(drag))));
        true
    }

    pub(crate) fn finish_balloon_drag(&mut self, drag: Drag, cx: &mut AppletContext<'_>) {
        if drag.by == [0.; 2] {
            return;
        }
        let Some((_, size, _)) = self.page(&cx.world.arena) else {
            return;
        };
        let work = move |arena: &Arena| Ok((drag.edit(arena, size)?, ()));
        self.comic_step(cx, &tr!("balloon-move"), work, |_, _, ()| ());
    }

    pub(crate) fn balloon_handles(
        &self,
        painter: &Painter,
        screen: &impl Fn(Point) -> Pos2,
        arena: &Arena,
        theme: &Theme,
    ) {
        let sub = self.toolbox.current();
        if sub.mode != 0 || sub.objects & crate::tools::PICKS_COMIC == 0 {
            return;
        }
        let Some(active) = self.layer() else { return };
        let layer = Body::of_text(arena, active).map_or(active, |b| b.layer);
        if !arena
            .get_by_id(layer)
            .is_ok_and(|e| e.class() == manga::BALLOON)
            || !editable(arena, layer)
        {
            return;
        }
        let shapes = world_shapes(arena, layer);
        let tails = owners(arena, layer, &shapes);
        let Some(index) = self.selected_body(arena, layer, &shapes, &tails) else {
            return;
        };
        let stroke = Stroke::new(theme.focus_stroke().width, theme.selection.to_opaque());
        let path = corners(shapes[index].bounds()).map(screen);
        painter.add(egui::Shape::closed_line(path.to_vec(), stroke));
        for (corner, point) in path.into_iter().enumerate() {
            marks::handle(painter, point, false, theme);
            crate::launchers::note_mark(painter.ctx(), &format!("balloon.corner.{corner}"), point);
        }
        for (i, shape) in shapes.iter().enumerate() {
            if tails[i] == Some(index)
                && let Shape::Tail([_, _, tip]) = shape
            {
                let point = screen(*tip);
                marks::dot(painter, point, false, theme);
                crate::launchers::note_mark(painter.ctx(), &format!("balloon.tip.{i}"), point);
            }
        }
    }
}
