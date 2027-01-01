//! Vector lines on the canvas beyond the eraser of `tools/vector.rs`:
//!
//! - the Object tool's loop drawn round lines to pick several, and the
//!   box round what is picked, whose eight handles scale it (Mode:
//!   Scale) or move its corners one by one (Mode: Free transform), with
//!   Adjust line thickness when scaling;
//! - Tool Property's changes to picked lines (colors, brush size, shape
//!   and recorded input), shown while a control is dragged and kept as one step when
//!   it is let go;
//! - figures laid on a vector layer as lines with the sub tool's brush;
//! - the Vector eraser over every picked vector layer at once;
//! - Layer, Update Lines to New Brush Engine.

use egui::{Painter, Pos2, Rect, Shape, Stroke, Vec2};
use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_model::Geometry;
use sue_model::picture::LayerStyle;
use sue_wm::ui::tokens::Space;
use sue_wm::{AppletContext, ArenaEdit, Call, Theme};

use crate::doc;
use crate::pixel_art::figure;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;
use crate::vector::{self, Erase, Line, Mend, Restyle, kept};

/// A gesture on vector lines that this file runs.
#[derive(Debug)]
pub(crate) enum LinesGesture {
    /// A loop drawn round lines to pick them: the layer, the loop (layer
    /// pixels), and whether it adds to what is picked (Shift).
    Loop {
        layer: EntityId,
        path: Vec<[f32; 2]>,
        add: bool,
        offset: [f32; 2],
    },
    /// A handle of the picked lines' box dragged.
    Box(Box<BoxDrag>),
    /// The Vector eraser over several picked vector layers.
    Erase {
        layers: Vec<ErasedLayer>,
        /// Where the eraser last was, in picture pixels.
        last: [f32; 2],
        radius: f32,
        mode: Erase,
        label: String,
    },
}

/// A handle of the picked lines' box being dragged.
#[derive(Debug)]
pub(crate) struct BoxDrag {
    mend: Mend,
    picked: Vec<usize>,
    /// The box as the drag began (layer pixels).
    from: [f32; 4],
    /// Which handle: 0 to 3 the corners from the top left round, 4 to 7
    /// the middles of the top, right, bottom and left edges.
    handle: usize,
    start: [f32; 2],
    /// The box's corners now.
    to: [[f32; 2]; 4],
    offset: [f32; 2],
    free: bool,
    thicken: bool,
}

/// One layer under the Vector eraser over several layers.
#[derive(Debug)]
pub(crate) struct ErasedLayer {
    mend: Mend,
    offset: [f32; 2],
}

impl LinesGesture {
    /// The layers whose lines it changes.
    pub(super) fn mends(self) -> Vec<Mend> {
        match self {
            Self::Loop { .. } => Vec::new(),
            Self::Box(drag) => vec![drag.mend],
            Self::Erase { layers, .. } => layers.into_iter().map(|layer| layer.mend).collect(),
        }
    }
}

/// What Tool Property shows while a control is dragged: the lines as they
/// were, so the change can be shown on them and kept as one step.
#[derive(Debug)]
pub(crate) struct LinePreview {
    mend: Mend,
    input_only: bool,
}

/// A change Tool Property asks of the picked lines: shown now, and kept
/// as one step when `keep`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineChange {
    pub(crate) restyle: Restyle,
    pub(crate) keep: bool,
}

/// How near a handle a press must land, in screen points.
const HANDLE_REACH: f32 = 9.0;

/// Moves the corners `to` of a box for its `handle` dragged by `by`:
/// in Scale mode the box stays a box, the far corner or edge where it
/// is; in Free transform the corner (or the edge's two corners) moves
/// alone.
fn drag_corners(
    to: &mut [[f32; 2]; 4],
    from: &[[f32; 2]; 4],
    handle: usize,
    by: [f32; 2],
    free: bool,
) {
    let add = |a: [f32; 2], d: [f32; 2]| [a[0] + d[0], a[1] + d[1]];
    let x = [by[0], 0.0];
    let y = [0.0, by[1]];
    *to = *from;
    if free {
        let moved: &[usize] = match handle {
            0..=3 => &[handle][..],
            4 => &[0, 1],
            5 => &[1, 2],
            6 => &[2, 3],
            _ => &[3, 0],
        };
        let by = match handle {
            4 | 6 => y,
            5 | 7 => x,
            _ => by,
        };
        for corner in moved {
            to[*corner] = add(from[*corner], by);
        }
        return;
    }
    // Scale: the box's edges as the handle moves them.
    let [mut left, mut top] = from[0];
    let [mut right, mut bottom] = from[2];
    match handle {
        0 => (left, top) = (left + by[0], top + by[1]),
        1 => (right, top) = (right + by[0], top + by[1]),
        2 => (right, bottom) = (right + by[0], bottom + by[1]),
        3 => (left, bottom) = (left + by[0], bottom + by[1]),
        4 => top += by[1],
        5 => right += by[0],
        6 => bottom += by[1],
        _ => left += by[0],
    }
    *to = vector::corners([left, top, right, bottom]);
}

/// How far the corner `handle` (0 to 3, from the top left round) of the
/// box `from` (`[left, top, right, bottom]`) moves when it is dragged by
/// `by` with Shift: as far as keeps the box in proportion, along the
/// side the pointer moved it most. A side with no length (one level
/// line) has no proportion to keep, so the other side alone says it.
fn in_proportion(from: [f32; 4], handle: usize, by: [f32; 2]) -> [f32; 2] {
    let (w, h) = (from[2] - from[0], from[3] - from[1]);
    let s = match handle {
        0 => [-1.0, -1.0],
        1 => [1.0, -1.0],
        2 => [1.0, 1.0],
        _ => [-1.0, 1.0],
    };
    let part = |length: f32, by: f32| (length > f32::EPSILON).then(|| (length + by) / length);
    let grow = match (part(w, by[0] * s[0]), part(h, by[1] * s[1])) {
        (Some(x), Some(y)) if (x - 1.0).abs() >= (y - 1.0).abs() => x,
        (Some(_), Some(y)) => y,
        (Some(x), None) => x,
        (None, Some(y)) => y,
        (None, None) => 1.0,
    };
    [(grow - 1.0) * w * s[0], (grow - 1.0) * h * s[1]]
}

/// The eight handles of a box with corners `quad`: its corners, then the
/// middles of its edges from the top round.
fn handles(quad: &[[f32; 2]; 4]) -> [[f32; 2]; 8] {
    let middle = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    [
        quad[0],
        quad[1],
        quad[2],
        quad[3],
        middle(quad[0], quad[1]),
        middle(quad[1], quad[2]),
        middle(quad[2], quad[3]),
        middle(quad[3], quad[0]),
    ]
}

impl SuePaint {
    /// Apply one frame of eraser movement: the lines left, `None` when
    /// it passed over none.
    pub(super) fn erased_between(
        lines: &Geometry,
        from: [f32; 2],
        to: [f32; 2],
        offset: [f32; 2],
        radius: f32,
        mode: Erase,
    ) -> Option<Geometry> {
        let step = (radius * 0.5).max(0.5);
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let count = (length / step).ceil().max(1.0) as usize;
        let mut result: Option<Geometry> = None;
        for n in 1..=count {
            let t = n as f32 / count as f32;
            let at = [
                from[0] + (to[0] - from[0]) * t - offset[0],
                from[1] + (to[1] - from[1]) * t - offset[1],
            ];
            if let Some(left) = kept::erase(result.as_ref().unwrap_or(lines), at, radius, mode) {
                result = Some(left);
            }
        }
        result
    }

    /// Shows the canvas what changed on the vector `layer`: `rects` of
    /// its own pixels, `[x0, y0, x1, y1]`; none when only what it keeps
    /// beside its pixels did.
    pub(crate) fn refresh_lines(&mut self, arena: &Arena, layer: EntityId, rects: &[[u32; 4]]) {
        let offset = arena
            .get_by_id(layer)
            .map_or([0, 0], |entity| LayerStyle::of(entity).offset);
        let placed: Vec<[u32; 4]> = rects
            .iter()
            .map(|rect| {
                let at =
                    |v: u32, by: i64| u32::try_from((i64::from(v) + by).max(0)).unwrap_or(u32::MAX);
                [
                    at(rect[0], offset[0]),
                    at(rect[1], offset[1]),
                    at(rect[2], offset[0]),
                    at(rect[3], offset[1]),
                ]
            })
            .collect();
        let (visible, step) = self.on_screen;
        if let Some(doc) = self.docs.get_mut(self.active) {
            if placed.is_empty() {
                doc.compositor.accept(arena, layer);
            } else {
                doc.compositor
                    .refresh_view(arena, &placed, Some(layer), visible, step);
            }
        }
    }

    /// Keeps the change `mend` made to its layer's lines as one undo
    /// step, when it made any.
    pub(crate) fn keep_mended(&mut self, mend: Mend, label: &str, cx: &mut AppletContext<'_>) {
        let layer = mend.layer();
        match mend.keep(&mut cx.world.arena, label) {
            Ok(edit) => {
                cx.record(ArenaEdit(edit));
                self.refresh_lines(&cx.world.arena, layer, &[]);
            }
            Err(rects) => self.refresh_lines(&cx.world.arena, layer, &rects),
        }
    }

    /// Puts layers whose lines were changing back as they were.
    pub(super) fn cancel_mended(
        &mut self,
        mends: impl IntoIterator<Item = Mend>,
        cx: &mut AppletContext<'_>,
    ) {
        for mend in mends {
            let layer = mend.layer();
            let rects = mend.cancel(&mut cx.world.arena);
            self.refresh_lines(&cx.world.arena, layer, &rects);
        }
    }

    /// The picked lines of the vector layer `layer`, when some are.
    pub(crate) fn picked_on(&self, layer: EntityId) -> Option<Vec<usize>> {
        self.picked_lines
            .as_ref()
            .filter(|(on, picked)| *on == layer && !picked.is_empty())
            .map(|(_, picked)| picked.clone())
    }

    /// The Object tool pressed at `local` (layer pixels) on the vector
    /// `layer` with lines picked: a handle of their box starts scaling
    /// or bending it, a press inside the box (Shift not held) moves them.
    /// `true` when the press was the box's.
    #[expect(
        clippy::too_many_arguments,
        reason = "a press on a line box needs the layer, the point, the zoom and the lines with their offset, all in the hands of its one caller"
    )]
    pub(crate) fn line_box_press(
        &mut self,
        layer: EntityId,
        local: [f32; 2],
        zoom: f32,
        geometry: &Geometry,
        offset: [i64; 2],
        shift: bool,
        cx: &AppletContext<'_>,
    ) -> bool {
        let Some(picked) = self.picked_on(layer) else {
            return false;
        };
        let Some(from) = vector::bounds_of(geometry, &picked) else {
            return false;
        };
        let Some(mend) = Mend::begin(&cx.world.arena, layer) else {
            return false;
        };
        let reach = HANDLE_REACH / zoom.max(0.01);
        let quad = vector::corners(from);
        let near = handles(&quad)
            .iter()
            .enumerate()
            .map(|(index, at)| (index, (at[0] - local[0]).hypot(at[1] - local[1])))
            .filter(|(_, away)| *away <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index);
        if let Some(handle) = near {
            self.gesture = Some(Gesture::Lines(Box::new(LinesGesture::Box(Box::new(
                BoxDrag {
                    mend,
                    picked,
                    from,
                    handle,
                    start: local,
                    to: quad,
                    offset: offset.map(|value| value as f32),
                    free: self.line_free,
                    thicken: self.line_thicken,
                },
            )))));
            return true;
        }
        let inside = local[0] >= from[0] - reach
            && local[0] <= from[2] + reach
            && local[1] >= from[1] - reach
            && local[1] <= from[3] + reach;
        if inside && !shift {
            self.gesture = Some(Gesture::MoveLines {
                mend: Box::new(mend),
                start: local,
                offset,
            });
            return true;
        }
        false
    }

    /// The Object tool pressed on no line of the vector `layer`: a drag
    /// from here draws a loop round the lines to pick (with Shift, to add
    /// to what is picked).
    pub(crate) fn line_loop_press(
        &mut self,
        layer: EntityId,
        local: [f32; 2],
        offset: [i64; 2],
        add: bool,
    ) {
        self.gesture = Some(Gesture::Lines(Box::new(LinesGesture::Loop {
            layer,
            path: vec![local],
            add,
            offset: offset.map(|value| value as f32),
        })));
    }

    /// A gesture of this file carried on to `pos` (on screen).
    pub(crate) fn lines_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let shift = self.modifiers.shift;
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let p = view.to_picture(viewport, size, pos);
        let Some(Gesture::Lines(gesture)) = self.gesture.as_mut() else {
            return;
        };
        let mut painted = Vec::new();
        match gesture.as_mut() {
            LinesGesture::Loop { path, offset, .. } => {
                let at = [p.x - offset[0], p.y - offset[1]];
                let step = 1.5 / view.zoom.max(0.01);
                if path
                    .last()
                    .is_none_or(|last| (last[0] - at[0]).hypot(last[1] - at[1]) > step)
                {
                    path.push(at);
                }
            }
            LinesGesture::Box(drag) => {
                let at = [p.x - drag.offset[0], p.y - drag.offset[1]];
                let by = [at[0] - drag.start[0], at[1] - drag.start[1]];
                let from = vector::corners(drag.from);
                // Shift keeps a corner's box in proportion while scaling.
                let by = if shift && !drag.free && drag.handle < 4 {
                    in_proportion(drag.from, drag.handle, by)
                } else {
                    by
                };
                drag_corners(&mut drag.to, &from, drag.handle, by, drag.free);
                let lines = kept::transformed(
                    drag.mend.start(),
                    &drag.picked,
                    drag.from,
                    &drag.to,
                    drag.thicken,
                );
                let changed = drag.mend.show(&mut cx.world.arena, lines);
                painted.push((drag.mend.layer(), changed));
            }
            LinesGesture::Erase {
                layers,
                last,
                radius,
                mode,
                ..
            } => {
                let to = [p.x, p.y];
                for layer in layers.iter_mut() {
                    let mend = &mut layer.mend;
                    if let Some(left) =
                        Self::erased_between(mend.shown(), *last, to, layer.offset, *radius, *mode)
                    {
                        let changed = mend.show(&mut cx.world.arena, left);
                        painted.push((mend.layer(), changed));
                    }
                }
                *last = to;
            }
        }
        for (layer, changed) in painted {
            self.refresh_lines(&cx.world.arena, layer, &changed);
        }
    }

    /// A gesture of this file ended: the loop picks, the box and the
    /// eraser keep what they did as one step.
    pub(crate) fn lines_release(&mut self, gesture: LinesGesture, cx: &mut AppletContext<'_>) {
        match gesture {
            LinesGesture::Loop {
                layer, path, add, ..
            } if self.endless(&cx.world.arena) => self.endless_loop(layer, &path, add),
            LinesGesture::Loop {
                layer, path, add, ..
            } => {
                let lines = vector::geometry(&cx.world.arena, layer);
                let found = kept::in_loop(&lines, &path);
                let mut picked = match self.picked_lines.take() {
                    Some((on, picked)) if on == layer && add => picked,
                    _ => Vec::new(),
                };
                for index in found {
                    if !picked.contains(&index) {
                        picked.push(index);
                    }
                }
                self.picked_lines = Some((layer, picked));
            }
            LinesGesture::Box(drag) => {
                self.keep_mended(drag.mend, &tr!("transform-lines"), cx);
            }
            LinesGesture::Erase { layers, label, .. } => {
                let mut step = crate::doc::Edit::new(&label);
                for ErasedLayer { mend, .. } in layers {
                    let layer = mend.layer();
                    let rects = match mend.keep(&mut cx.world.arena, &label) {
                        Ok(edit) => {
                            step = step.then(edit);
                            Vec::new()
                        }
                        Err(rects) => rects,
                    };
                    self.refresh_lines(&cx.world.arena, layer, &rects);
                }
                if !step.is_empty() {
                    cx.record(ArenaEdit(step));
                }
            }
        }
    }

    /// Tool Property's change to the picked lines, and keeping a shown
    /// change when nothing holds it any more (`held`: a pointer button
    /// is down). Called once a frame by Tool Property.
    pub(crate) fn line_changes(&mut self, held: bool, cx: &mut AppletContext<'_>) {
        let change = self.pending_lines.take();
        let Some(change) = change else {
            if !held && self.line_preview.is_some() {
                self.finish_line_preview(cx);
            }
            return;
        };
        let Some((layer, picked)) = self.picked_lines.clone() else {
            self.finish_line_preview(cx);
            return;
        };
        if change.restyle.is_empty() || picked.is_empty() {
            return;
        }
        let input_only = change.restyle.input_only();
        if self.line_preview.as_ref().is_some_and(|preview| {
            preview.mend.layer() != layer || preview.input_only != input_only
        }) {
            self.finish_line_preview(cx);
        }
        if self.line_preview.is_none() {
            self.line_preview =
                Mend::begin(&cx.world.arena, layer).map(|mend| LinePreview { mend, input_only });
        }
        let Some(LinePreview { mend, .. }) = self.line_preview.as_mut() else {
            return;
        };
        let lines = kept::restyled(mend.start(), &picked, &change.restyle);
        let changed = mend.show(&mut cx.world.arena, lines);
        let back = !mend.is_changed();
        self.refresh_lines(&cx.world.arena, layer, &changed);
        if change.keep || back {
            self.finish_line_preview(cx);
        }
    }

    /// Keeps the change Tool Property showed as one step; one that came
    /// all the way back leaves the layer exactly as it was.
    fn finish_line_preview(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(LinePreview { mend, .. }) = self.line_preview.take() {
            self.keep_mended(mend, &tr!("line-style"), cx);
        }
    }

    /// A figure on a vector layer: `points` (picture pixels) laid as one
    /// vector line with the sub tool's brush shape (its tapers off, as the
    /// Figure tool's lines on a raster layer), in the drawing color, as
    /// one step; with `corners` each point a corner Correct Line keeps
    /// sharp. `false` when the current layer is not a vector layer (the
    /// figure is painted as before).
    pub(crate) fn figure_on_vector(
        &mut self,
        points: &[[f32; 2]],
        corners: bool,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        if self.endless_line(points, corners, sub, cx) {
            return true;
        }
        let arena = &cx.world.arena;
        let Some(info) = self
            .layer_info(arena)
            .filter(|info| vector::is_vector(arena, info.id))
        else {
            return false;
        };
        if let Err(error) = self.drawable(arena) {
            cx.fail(error);
            return true;
        }
        if points.len() < 2 {
            return true;
        }
        let Some(mut mend) = Mend::begin(arena, info.id) else {
            return true;
        };
        if !vector::replayable(mend.start()) {
            cx.fail(tr!("lines-cannot-replay"));
            return true;
        }
        let offset = info.style.offset.map(|value| value as f32);
        let local: Vec<[f32; 2]> = points
            .iter()
            .map(|p| [p[0] - offset[0], p[1] - offset[1]])
            .collect();
        let tip = crate::brush::Tip {
            taper_start: 0.0,
            taper_end: 0.0,
            mix: 0.0,
            eraser: false,
            ..sub.tip
        };
        let colors = [
            crate::color::unit(self.drawing_color()),
            crate::color::unit(if self.sub_active { self.main } else { self.sub }),
        ];
        let mut line = if figure::whole(sub) {
            vector::figure_pixel_line(&local, (tip, figure::tip(sub, true)), colors, corners)
        } else {
            vector::figure_engine_line(&local, tip, colors, corners)
        };
        if self.vector_magnet {
            let reach = self.magnet_reach(tip.size);
            kept::snap_ends(&mut line, mend.start(), reach);
        }
        let line = self.tiled_line(line, &cx.world.arena);
        let changed = mend.show(&mut cx.world.arena, vector::with_line(mend.start(), line));
        self.refresh_lines(&cx.world.arena, info.id, &changed);
        self.keep_mended(mend, &sub.name, cx);
        true
    }

    /// A pen, pencil or brush stroke `line` just laid on the vector
    /// `layer`, painted in place as `pixels`: it is kept with the others,
    /// for one step. With Vector magnet on, an end that lands near the
    /// end of another line (or near its own start) goes onto it, and the
    /// line is painted again so the joined ends show.
    pub(crate) fn keep_stroke(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        line: Line,
        mut pixels: sue_core::txn::RasterEdit,
        label: &str,
    ) -> crate::doc::Edit {
        let arena = &mut cx.world.arena;
        let lines = vector::geometry(arena, layer);
        let mut snapped = line.clone();
        let reach = self.magnet_reach(line.tip.size);
        if self.vector_magnet
            && !line.tip.eraser
            && kept::snap_ends(&mut snapped, &lines, reach)
            && vector::replayable(&lines)
            // The layer as it was before the stroke, to paint it from.
            && pixels.revert(arena).is_ok()
        {
            let back: Vec<[u32; 4]> = pixels
                .patches()
                .iter()
                .map(|patch| {
                    [
                        patch.x,
                        patch.y,
                        patch.x + patch.width,
                        patch.y + patch.height,
                    ]
                })
                .collect();
            if let Some(mut mend) = Mend::begin(arena, layer) {
                let mut changed = mend.show(arena, vector::with_line(&lines, snapped));
                let kept = mend.keep(arena, label);
                changed.extend(back);
                self.refresh_lines(&cx.world.arena, layer, &changed);
                if let Ok(edit) = kept {
                    return edit;
                }
            }
            let _ = pixels.apply(&mut cx.world.arena);
        }
        vector::put(
            &mut cx.world.arena,
            layer,
            vector::with_line(&lines, line),
            Some(pixels),
            label,
        )
    }

    /// How far, in layer pixels, the Vector magnet reaches for a line
    /// with a brush `size` across: half the brush, and never less than
    /// [`MAGNET_REACH`] screen points at the current zoom.
    fn magnet_reach(&self, size: f32) -> f32 {
        let zoom = self
            .docs
            .get(self.active)
            .map_or(1.0, |doc| doc.view.zoom)
            .max(0.01);
        (size * 0.5).max(MAGNET_REACH / zoom)
    }

    /// The Vector eraser pressed at `p` (picture pixels) while other
    /// layers are picked beside the current one: it erases
    /// the lines of every picked vector layer it passes over, as one
    /// step. `false` when fewer than two picked layers are vector layers
    /// (the eraser works on the current layer as before).
    pub(crate) fn vector_erase_layers_press(
        &mut self,
        p: Pos2,
        tip_size: f32,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let arena = &cx.world.arena;
        let Some(doc) = self.docs.get(self.active) else {
            return false;
        };
        let Some(current) = doc.layer else {
            return false;
        };
        // The current layer is picked with the others `doc.picked` names.
        if doc.picked.is_empty() {
            return false;
        }
        let layers: Vec<ErasedLayer> = doc::layers(arena, doc.picture)
            .into_iter()
            .filter(|info| {
                (info.id == current || doc.picked.contains(&info.id))
                    && vector::is_vector(arena, info.id)
                    && !info.locked
                    && info.style.visible
            })
            .filter_map(|info| {
                Some(ErasedLayer {
                    mend: Mend::begin(arena, info.id)?,
                    offset: info.style.offset.map(|value| value as f32),
                })
            })
            .collect();
        if layers.len() < 2 {
            return false;
        }
        if layers
            .iter()
            .any(|layer| !vector::replayable(layer.mend.start()))
        {
            cx.fail(tr!("lines-cannot-replay"));
            return true;
        }
        self.gesture = Some(Gesture::Lines(Box::new(LinesGesture::Erase {
            layers,
            last: [p.x, p.y],
            radius: (tip_size / 2.0).max(0.5),
            mode: Erase::of(sub.kind),
            label: crate::localize(&sub.name),
        })));
        true
    }

    /// The picked lines over the canvas: each line traced, their box with
    /// its eight handles (as it is being dragged), and the loop being
    /// drawn, in the theme's colors with a dark edge so they read on any
    /// picture. `seen` is the part of the picture on screen.
    pub(crate) fn lines_overlay(
        &self,
        painter: &Painter,
        screen: &dyn Fn([f32; 2]) -> Pos2,
        arena: &Arena,
        seen: [f32; 4],
        theme: &Theme,
    ) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let Some(current) = doc.layer else {
            return;
        };
        let light = Stroke::new(theme.border_width, theme.border_active);
        let dark = Stroke::new(theme.border_width + Theme::STRONG_STROKE, theme.shadow);
        let offset_of = |layer: EntityId| {
            doc::layers(arena, doc.picture)
                .into_iter()
                .find(|info| info.id == layer)
                .map_or([0.0; 2], |info| info.style.offset.map(|value| value as f32))
        };
        if let Some(Gesture::Lines(gesture)) = &self.gesture
            && let LinesGesture::Loop { path, offset, .. } = gesture.as_ref()
            && path.len() > 1
        {
            let points: Vec<Pos2> = path
                .iter()
                .map(|at| screen([at[0] + offset[0], at[1] + offset[1]]))
                .collect();
            painter.add(Shape::line(points.clone(), dark));
            painter.add(Shape::line(points, light));
        }
        let Some(picked) = self.picked_on(current) else {
            return;
        };
        let offset = offset_of(current);
        let at = |p: [f32; 2]| screen([p[0] + offset[0], p[1] + offset[1]]);
        // The layer keeps the lines as a drag shows them.
        let lines = vector::geometry(arena, current);
        let quad = match &self.gesture {
            Some(Gesture::Lines(gesture)) if let LinesGesture::Box(drag) = gesture.as_ref() => {
                Some(drag.to)
            }
            _ => vector::bounds_of(&lines, &picked).map(vector::corners),
        };
        // A hairline along each picked line's middle, so its ink still
        // shows round it.
        let picked: std::collections::HashSet<usize> = picked.into_iter().collect();
        let seen = [
            seen[0] - offset[0],
            seen[1] - offset[1],
            seen[2] - offset[0],
            seen[3] - offset[1],
        ];
        vector::paths(&lines, seen, |index, points| {
            if picked.contains(&index) {
                painter.add(Shape::line(traced(points, &at), light));
            }
        });
        let Some(quad) = quad else {
            return;
        };
        let corners: Vec<Pos2> = quad.iter().map(|p| at(*p)).collect();
        painter.add(Shape::closed_line(corners.clone(), dark));
        painter.add(Shape::closed_line(corners, light));
        let side = theme.space(Space::P8);
        for handle in handles(&quad) {
            let square = Rect::from_center_size(at(handle), Vec2::splat(side));
            painter.rect_filled(
                square,
                theme.radius(sue_wm::ui::tokens::Radius::Xs),
                theme.text,
            );
            painter.rect_stroke(
                square,
                theme.radius(sue_wm::ui::tokens::Radius::Xs),
                Stroke::new(theme.border_width, theme.shadow),
                egui::StrokeKind::Outside,
            );
        }
    }
}

/// The part of the picture (picture pixels, `[x0, y0, x1, y1]`) that
/// `viewport` shows.
pub(crate) fn seen_in(view: &crate::view::View, viewport: Rect, size: [u32; 2]) -> [f32; 4] {
    [
        viewport.left_top(),
        viewport.right_top(),
        viewport.right_bottom(),
        viewport.left_bottom(),
    ]
    .map(|corner| view.to_picture(viewport, size, corner))
    .into_iter()
    .fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[x0, y0, x1, y1], at| [x0.min(at.x), y0.min(at.y), x1.max(at.x), y1.max(at.y)],
    )
}

/// A line's `points` on screen: every one that is a pixel or more from
/// the last, and the end. A line seen from far is drawn with as many
/// points as it can show.
pub(crate) fn traced(points: &[[f64; 3]], screen: &dyn Fn([f32; 2]) -> Pos2) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::new();
    for (index, [x, y, _]) in points.iter().enumerate() {
        let at = screen([*x as f32, *y as f32]);
        let last = index + 1 == points.len();
        if last || out.last().is_none_or(|before| before.distance(at) >= 1.0) {
            out.push(at);
        }
    }
    out
}

/// The least distance, in screen points, the Vector magnet reaches: as
/// far on screen at every zoom, as a pointer is.
const MAGNET_REACH: f32 = 10.0;

/// Layer, Update Lines to New Brush Engine: the legacy lines of the
/// current vector layer become lines of the brush engine, as one step;
/// a line the engine cannot yet draw as it looks (a flick, post
/// correction) stays as it is, and the notice says how many did.
pub(crate) fn update_lines(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(layer) = paint
        .layer()
        .filter(|layer| vector::is_vector(&cx.world.arena, *layer))
    else {
        return;
    };
    let label = tr!("update-lines-to-new-brush-engine");
    let waiting = vector::legacy_lines(&cx.world.arena, layer);
    match vector::update_lines_kept(&mut cx.world.arena, layer, &label) {
        Some((edit, did)) => {
            cx.record(ArenaEdit(edit));
            if let Some(doc) = paint.doc_mut() {
                doc.compositor
                    .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
            }
            if did.kept > 0 {
                cx.notify(tr!(
                    "updated-lines-kept-some",
                    updated = did.updated,
                    kept = did.kept
                ));
            } else {
                cx.notify(tr!("updated-lines", updated = did.updated));
            }
        }
        None if waiting.kept > 0 => {
            cx.notify(tr!("no-lines-updated-kept", kept = waiting.kept));
        }
        None => cx.notify(tr!("no-legacy-lines-to-update")),
    }
}

/// While the current layer is a vector layer.
pub(crate) fn on_vector_layer(
    paint: &SuePaint,
    facts: &sue_wm::Facts<'_>,
    _: Call<'_>,
) -> sue_wm::ItemState {
    if paint
        .layer()
        .is_some_and(|layer| vector::is_vector(facts.arena, layer))
    {
        sue_wm::ItemState::on()
    } else {
        sue_wm::ItemState::off()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_handles_keep_a_box_and_free_handles_bend_it() {
        let from = vector::corners([0.0, 0.0, 10.0, 10.0]);
        let mut to = from;
        // The bottom middle pulled down 5: a taller box.
        drag_corners(&mut to, &from, 6, [3.0, 5.0], false);
        assert_eq!(to, vector::corners([0.0, 0.0, 10.0, 15.0]));
        // The top left corner in Scale: the bottom right stays.
        drag_corners(&mut to, &from, 0, [-2.0, -4.0], false);
        assert_eq!(to, vector::corners([-2.0, -4.0, 10.0, 10.0]));
        // Free transform: the bottom right corner alone.
        drag_corners(&mut to, &from, 2, [4.0, 1.0], true);
        assert_eq!(to, [[0.0, 0.0], [10.0, 0.0], [14.0, 11.0], [0.0, 10.0]]);
        // Free transform: the right edge's two corners, sideways only.
        drag_corners(&mut to, &from, 5, [4.0, 9.0], true);
        assert_eq!(to, [[0.0, 0.0], [14.0, 0.0], [14.0, 10.0], [0.0, 10.0]]);
        assert_eq!(handles(&from)[5], [10.0, 5.0]);
    }

    #[test]
    fn shift_keeps_the_box_in_proportion_and_a_level_line_level() {
        // A 20 by 10 box, its bottom right corner pulled 10 right and 1
        // down: the larger pull wins, both sides grow by half.
        assert_eq!(
            in_proportion([0.0, 0.0, 20.0, 10.0], 2, [10.0, 1.0]),
            [10.0, 5.0]
        );
        // Pulled in on one side and out a little on the other: it
        // shrinks, as the pointer mostly says.
        assert_eq!(
            in_proportion([0.0, 0.0, 20.0, 10.0], 2, [-10.0, 1.0]),
            [-10.0, -5.0]
        );
        // One level line has no height: it only grows along its length,
        // never into a huge jump.
        let level = in_proportion([0.0, 5.0, 20.0, 5.0], 1, [4.0, -3.0]);
        assert!(
            (level[0] - 4.0).abs() < 1e-4 && level[1] == 0.0,
            "{level:?}"
        );
        assert_eq!(
            in_proportion([3.0, 3.0, 3.0, 3.0], 0, [5.0, 5.0]),
            [0.0, 0.0]
        );
    }
}
