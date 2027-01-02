//! The Correct line tool on the canvas: control points moved, added,
//! deleted and made corners; lines pinched, simplified, connected,
//! widened and redrawn; and Remove dust. Each drag is one undo step.

use egui::{Pos2, Rect};
use sue_core::{Arena, RasterTile2D};
use sue_model::Geometry;
use sue_model::picture::{self, LayerStyle};
use sue_wm::AppletContext;

use super::Press;
use crate::canvas::fill::AreaTarget;
use crate::depth::Depth;
use crate::doc;
use crate::select::{Run, Selection};
use crate::studio::later::{Done, pixels, takes_long};
use crate::studio::{Gesture, SuePaint};
use crate::tools::{FILL_LEFTOVER, SELECT_GARBAGE, SubTool, Tool};
use crate::vector::{self, Mend, kept};

#[cfg(test)]
mod dust_tests;

impl SuePaint {
    /// The Correct line tool pressed.
    pub(super) fn correct_press(
        &mut self,
        press: &Press,
        sub: SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let Press { p, op, .. } = *press;
        let tool = Tool::CorrectLine;
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        if matches!(sub.mode, 7..=9) {
            // Remove dust, Fill leftover, Select garbage: drag a box, or
            // click for the whole layer.
            if let Err(error) = self.cleanup_target(&cx.world.arena, &sub) {
                cx.fail(error);
                return;
            }
            self.gesture = Some(Gesture::Shape {
                tool,
                sub: Box::new(sub),
                op,
                from: p,
                to: p,
            });
        } else {
            let info = match self.drawable(&cx.world.arena) {
                Ok(info) => info,
                Err(error) => {
                    cx.fail(error);
                    return;
                }
            };
            if !crate::vector::is_vector(&cx.world.arena, info.id) {
                cx.fail(tr!("not-vector-layer-correct-line-works", name = info.name));
                return;
            }
            let Some(mend) = Mend::begin(&cx.world.arena, info.id) else {
                return;
            };
            if !vector::replayable(mend.start()) {
                cx.fail(tr!("lines-cannot-replay"));
                return;
            }
            let offset = info.style.offset;
            let local = [p.x - offset[0] as f32, p.y - offset[1] as f32];
            // Control points are small: a generous reach, as in CSP.
            let reach = 12.0 / doc.view.zoom.max(0.01);
            let lines = mend.start();
            let mut grab = None;
            let mut changed = None;
            match (sub.mode, sub.kind) {
                // Add control point, Split line: where the line is.
                (0, 1 | 6) => {
                    if let Some((line, along)) = vector::line_near(lines, local, reach) {
                        changed = if sub.kind == 1 {
                            kept::with(lines, line, |line| {
                                crate::correct::add_control(line, along);
                                true
                            })
                        } else {
                            kept::split(lines, line, along)
                        };
                    }
                }
                (0, kind) => {
                    if let Some((line, index)) = kept::control_at(lines, local, reach) {
                        match kind {
                            2 => {
                                changed = kept::with(lines, line, |line| {
                                    crate::correct::delete_control(line, index)
                                });
                            }
                            3 => {
                                changed = kept::with(lines, line, |line| {
                                    crate::correct::switch_corner(line, index);
                                    true
                                });
                            }
                            _ => grab = Some((line, index, 0.0)),
                        }
                    }
                }
                (1, _) => {
                    grab = vector::line_near(lines, local, reach)
                        .map(|(line, along)| (line, 0, along));
                }
                _ => {}
            }
            let base = grab
                .and_then(|(line, _, _)| vector::line(lines, line))
                .map(Box::new);
            self.gesture = Some(Gesture::Correct {
                mend: Box::new(mend),
                grab,
                base,
                start: local,
                last: local,
                path: Vec::new(),
                done: Vec::new(),
                offset,
                label: crate::localize(&sub.name),
            });
            if let Some(lines) = changed {
                self.correct_changed(lines, cx);
            }
            if matches!(sub.mode, 2..=6) {
                self.correct_to(local, cx);
            }
        }
    }

    /// Shows `lines` as the ones the Correct Line gesture made.
    fn correct_changed(&mut self, lines: Geometry, cx: &mut AppletContext<'_>) {
        let Some(Gesture::Correct { mend, .. }) = self.gesture.as_mut() else {
            return;
        };
        let changed = mend.show(&mut cx.world.arena, lines);
        let layer = mend.layer();
        self.refresh_lines(&cx.world.arena, layer, &changed);
    }

    /// A Correct Line press or drag at `local` (layer pixels): reworks the
    /// lines as the sub tool says.
    pub(super) fn correct_to(&mut self, local: [f32; 2], cx: &mut AppletContext<'_>) {
        use crate::correct::{self, Widen};
        let sub = self.toolbox.current().clone();
        let pressure = self.pressing_now();
        let Some(Gesture::Correct {
            mend,
            base,
            grab,
            start,
            last,
            path,
            done,
            ..
        }) = self.gesture.as_mut()
        else {
            return;
        };
        let lines = mend.shown();
        let radius = (sub.tip.size / 2.0).max(1.0);
        let by = [local[0] - start[0], local[1] - start[1]];
        let edited = match sub.mode {
            0 | 1 => {
                let (Some((line, index, along)), Some(base)) = (*grab, base.as_deref()) else {
                    *last = local;
                    return;
                };
                kept::with(lines, line, |line| {
                    if sub.mode == 1 {
                        *line = correct::pinch(
                            base,
                            along,
                            by,
                            sub.amount.max(1.0),
                            sub.level,
                            sub.kind,
                        );
                        return true;
                    }
                    *line = base.clone();
                    match sub.kind {
                        // Up widens (or makes more opaque), down narrows.
                        4 | 5 => correct::shape_control(
                            line,
                            index,
                            (-by[1] / 60.0).exp(),
                            sub.kind == 5,
                        ),
                        _ => correct::move_control(line, index, by),
                    }
                    true
                })
            }
            2..=4 => {
                // Every half brush along the way.
                let step = (radius * 0.5).max(0.5);
                let length = (local[0] - last[0]).hypot(local[1] - last[1]);
                let count = (length / step).ceil().max(1.0) as usize;
                let points: Vec<[f32; 2]> = (1..=count)
                    .map(|n| {
                        let t = n as f32 / count as f32;
                        [
                            last[0] + (local[0] - last[0]) * t,
                            last[1] + (local[1] - last[1]) * t,
                        ]
                    })
                    .collect();
                match sub.mode {
                    2 => kept::simplify(lines, &points, radius, sub.level, sub.whole),
                    3 => kept::connect(lines, &points, radius),
                    _ => kept::adjust_width(
                        lines,
                        &points,
                        radius,
                        Widen::of(sub.kind),
                        sub.amount,
                        sub.whole.then_some(&mut *done),
                    ),
                }
            }
            _ => {
                path.push((local, pressure));
                None
            }
        };
        *last = local;
        if let Some(lines) = edited {
            self.correct_changed(lines, cx);
        }
    }

    /// A Correct line drag carried on to `pos`.
    pub(super) fn correct_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let Some(Gesture::Correct { offset, .. }) = &self.gesture else {
            return;
        };
        let offset = *offset;
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let p = view.to_picture(viewport, size, pos);
        self.correct_to([p.x - offset[0] as f32, p.y - offset[1] as f32], cx);
    }

    /// A Correct line drag let go: the lines it changed as one undo step.
    pub(super) fn correct_release(&mut self, gesture: Gesture, cx: &mut AppletContext<'_>) {
        let Gesture::Correct {
            mut mend,
            base,
            grab,
            path,
            label,
            ..
        } = gesture
        else {
            return;
        };
        // Redraw vector line and its width act on the whole trace.
        let sub = self.toolbox.current().clone();
        let reach = (8.0
            / self
                .docs
                .get(self.active)
                .map_or(1.0, |doc| doc.view.zoom)
                .max(0.01))
        .max(sub.tip.size / 2.0);
        // What letting go adds to what the drag did.
        let mut last: Option<Geometry> = None;
        match (sub.mode, grab) {
            (5, _) => {
                let points: Vec<[f32; 2]> = path.iter().map(|(point, _)| *point).collect();
                // Simplify: the trace smoothed before it is laid.
                let points = if sub.amount > 0.0 && points.len() > 2 {
                    crate::correct::simplified_points(&points, sub.amount)
                } else {
                    points
                };
                last = kept::redraw(mend.shown(), &points, reach, sub.kind == 1);
                if sub.connect
                    && let (Some(redrawn), Some(end)) = (&last, points.last())
                    && let Some((line, _)) = vector::line_near(redrawn, *end, reach)
                    && let Some(joined) = kept::connect_ends(redrawn, line, reach)
                {
                    last = Some(joined);
                }
            }
            (6, _) => last = kept::redraw_width(mend.shown(), &path, reach),
            // Pinch: a control point where it was pulled (Add control
            // point), and its ends joined to lines they reach (Connect
            // lines).
            (1, Some((line, _, along))) if mend.is_changed() => {
                if sub.add_points
                    && let Some(base) = base.as_deref()
                {
                    last = kept::with(mend.shown(), line, |line| {
                        crate::correct::add_control_after(line, base, along);
                        true
                    });
                }
                if sub.connect
                    && let Some(joined) =
                        kept::connect_ends(last.as_ref().unwrap_or(mend.shown()), line, reach)
                {
                    last = Some(joined);
                }
            }
            // An end dragged onto the line's other end, or onto another
            // line's end, joins it.
            (0, Some((line, index, _))) if sub.kind == 0 && mend.is_changed() => {
                last = kept::join_end(mend.shown(), line, index, reach);
            }
            _ => {}
        }
        if let Some(lines) = last {
            let changed = mend.show(&mut cx.world.arena, lines);
            self.refresh_lines(&cx.world.arena, mend.layer(), &changed);
        }
        self.keep_mended(*mend, &label, cx);
    }

    /// Filling holes and removing dust change coverage, so neither can
    /// run on locked alpha. Select garbage only reads the target.
    pub(in crate::canvas) fn cleanup_target(
        &self,
        arena: &Arena,
        sub: &SubTool,
    ) -> Result<AreaTarget, String> {
        let target = self.area_target(arena)?;
        if self.doc().is_some_and(|doc| doc.mask_edit) && !target.mask {
            return Err(tr!("why-needs-a-mask"));
        }
        if let Some(layer) = self.layer() {
            for folder in doc::folders_around(arena, layer) {
                let entity = arena
                    .get_by_id(folder)
                    .map_err(|_| tr!("pick-layer-draw-first"))?;
                if picture::is_locked(entity) {
                    return Err(tr!("is-locked", name = entity.name()));
                }
                if !LayerStyle::of(entity).visible {
                    return Err(tr!("is-hidden", name = entity.name()));
                }
            }
        }
        if target.alpha_lock && !(sub.tool == Tool::CorrectLine && sub.mode == SELECT_GARBAGE) {
            return Err(tr!("dust-alpha-locked"));
        }
        if sub.leftover_pen() && target.color.is_none() {
            return Err(tr!("leftover-pen-needs-color"));
        }
        if sub.mode == FILL_LEFTOVER && target.color.is_none() {
            return Err(tr!("leftover-needs-color"));
        }
        Ok(target)
    }

    /// Remove dust, Fill leftover or Select garbage over the box from
    /// `from` to `to` (picture pixels), or the whole layer for a click.
    pub(super) fn remove_dust(
        &mut self,
        from: Pos2,
        to: Pos2,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let target = match self.cleanup_target(&cx.world.arena, sub) {
            Ok(target) => target,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let offset = target.offset;
        let Some(raster) = doc::raster(&cx.world.arena, target.id) else {
            return;
        };
        let (width, height) = (raster.width(), raster.height());
        let rect = if (to - from).length() < 3.0 {
            [0, 0, width, height]
        } else {
            let local = |value: f32, by: i64, top: u32| {
                ((value - by as f32).round().max(0.0) as u32).min(top)
            };
            let (min, max) = (from.min(to), from.max(to));
            [
                local(min.x, offset[0], width),
                local(min.y, offset[1], height),
                local(max.x, offset[0], width),
                local(max.y, offset[1], height),
            ]
        };
        let size = sub.amount.round().max(1.0) as u32;
        let mode = sub.mode;
        let label = crate::localize(&sub.name);
        let selection = self.doc().and_then(|doc| doc.selection.clone());
        let picture = self.picture();
        let long = takes_long(pixels([rect[2] - rect[0], rect[3] - rect[1]]));
        self.later(cx, &label.clone(), long, move |arena, _| {
            // Measure whole connected components before taking the selection
            // into account. Its edge must never cut a line into specks.
            let (specks, found) = doc::raster_to_edit(arena, target.id)
                .and_then(|raster| specks_in(&raster, rect, size, mode != FILL_LEFTOVER))
                .ok_or(tr!("layer-not-8-bit"))?;
            if mode == SELECT_GARBAGE {
                let size = picture
                    .and_then(|id| arena.get_by_id(id).ok())
                    .and_then(picture::size);
                return Ok(garbage(&specks, found, offset, size.unwrap_or_default()));
            }
            if found == 0 {
                let words = if mode == FILL_LEFTOVER {
                    tr!("no-leftover-that-small-there")
                } else {
                    tr!("no-dust-that-small-there")
                };
                return Ok(Box::new(move |_, cx| cx.notify(words)));
            }
            let place = |at: u32, by: i64| u32::try_from(i64::from(at).saturating_add(by)).ok();
            let specks = Selection::from_runs(width, height, &specks, |x, y| {
                let Some(selection) = &selection else {
                    return 255;
                };
                match (place(x, offset[0]), place(y, offset[1])) {
                    (Some(x), Some(y)) => selection.value(x, y),
                    _ => 0,
                }
            });
            let color = target.color.filter(|_| mode == FILL_LEFTOVER);
            let edit = doc::rewrite_where(
                arena,
                target.id,
                &label,
                [0, 0],
                &specks,
                |pixels, over| crate::at_depth!(pixels, pixels => mend(pixels, over.mask, color)),
            )?;
            let label = label.clone();
            Ok(Box::new(move |_, cx| match edit {
                Some(edit) => {
                    Self::apply(cx, edit);
                }
                None => cx.notify(tr!("nothing-changed", label = label)),
            }))
        });
    }
}

/// The specks (or, not `ink`, the holes) of a layer, whatever its depth.
fn specks_in(
    raster: &RasterTile2D,
    rect: [u32; 4],
    size: u32,
    ink: bool,
) -> Option<(Vec<Run>, usize)> {
    let (width, height) = (raster.width(), raster.height());
    Some(if raster.is_deep() {
        crate::correct::specks(&raster.samples16()?, width, height, rect, size, ink)
    } else {
        crate::correct::specks(raster.bytes()?, width, height, rect, size, ink)
    })
}

/// Takes specks away as `mask` covers them, or fills holes with `color`.
fn mend<S: Depth>(pixels: &mut [S], mask: &[u8], color: Option<[f32; 3]>) {
    for (pixel, &cover) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
        match (cover, color) {
            (0, _) => {}
            // A hole starts clear. Keep straight color at soft edges.
            (_, Some([r, g, b])) => {
                *pixel = doc::samples_of([r, g, b, f32::from(cover) / 255.0]);
            }
            (255, None) => *pixel = [S::ZERO; 4],
            (_, None) => {
                pixel[3] = S::round(pixel[3].level() * (1.0 - f32::from(cover) / 255.0));
            }
        }
    }
}

/// Select garbage: the specks of a layer at `offset` become the selection
/// of its picture, of `size`; the layer is left alone.
fn garbage(specks: &[Run], found: usize, offset: [i64; 2], size: [u32; 2]) -> Done {
    let place = |at: u32, by: i64, end: u32| {
        i64::from(at).saturating_add(by).clamp(0, i64::from(end)) as u32
    };
    let shown: Vec<Run> = specks
        .iter()
        .filter(|run| (0..i64::from(size[1])).contains(&i64::from(run.y).saturating_add(offset[1])))
        .map(|run| Run {
            y: place(run.y, offset[1], size[1]),
            x0: place(run.x0, offset[0], size[0]),
            x1: place(run.x1, offset[0], size[0]),
        })
        .filter(|run| run.x0 < run.x1)
        .collect();
    if shown.is_empty() {
        let words = tr!("no-dust-that-small-there");
        return Box::new(move |_, cx| cx.notify(words));
    }
    let shape = Selection::from_runs(size[0], size[1], &shown, |_, _| 255);
    Box::new(move |paint, cx| {
        if let Some(doc) = paint.doc_mut() {
            doc.set_selection(Some(shape));
        }
        cx.notify(tr!("garbage-selected", count = found));
    })
}
