//! An endless canvas in the canvas area.
//!
//! When the open picture is one (see [`sue_picture::endless`]), this
//! takes the place of the stage: a view that goes on to other cells as it
//! moves ([`Place`]), and tiles of what is in sight, painted on worker
//! threads ([`Tiles`]). The Hand, the wheel, the fingers and the dials
//! work on the view as on any picture.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{Id, Pos2, Rect, Sense, Ui};
use sue_core::clock::Instant;
use sue_core::{Arena, EntityId};
use sue_model::picture::LayerKind;
use sue_picture::endless::store::{self, takes_lines};
use sue_picture::endless::{CELL, Cell, Change, Line, Map, is_endless};
use sue_platform::TextureUpload;
use sue_wm::{AppletContext, Theme};

use super::Column;
use crate::doc::Edit;
use crate::studio::{Gesture, SuePaint};
use crate::view::View;
use place::Place;
use tiles::{Look, Shared, Tiles};

mod brushing;
pub(crate) mod export;
pub(crate) mod gate;
mod image;
pub(crate) mod movie;
pub(crate) mod pen;
pub(crate) mod pick;
pub(crate) mod place;
pub(crate) mod places;
mod restyle;
pub(crate) mod shapes;
pub(crate) mod thumbs;
mod tiles;

/// What a frame may take to read lines from the document. A drawing of
/// any size opens over a few frames, none of them long.
const READING: Duration = Duration::from_millis(2);

/// How long the view takes to another place, for each level there is to
/// go, and at the most.
const FLIGHT: f64 = 0.08;
const LONGEST: f64 = 1.6;

/// In what time a step of the zoom keys is over but for a third while a
/// line is drawn, in seconds: at once, the line would have a step too.
const GLIDE: f64 = 0.07;

/// What an open endless canvas keeps beside its view.
#[derive(Debug, Default)]
pub(crate) struct Plane {
    /// The cell the view is over.
    cell: Cell,
    /// The drawing was read and the view put on it.
    ready: bool,
    shared: Arc<Shared>,
    /// The state of the lines ([`sue_picture::endless::World::stamp`]).
    stamp: u64,
    /// The state the document's own mark of what is not saved yet knows.
    marked: u64,
    /// The scale of the screen it is on.
    pixels_per_point: f32,
    tiles: Tiles,
    /// On the way to another place.
    flight: Option<Flight>,
    /// How many levels it still zooms in while a line is drawn, and about
    /// which point of the screen.
    glide: Option<(f64, Pos2)>,
    /// All of the drawing is to be shown, once it is known as it is now.
    fit: bool,
    /// All of it, as the Navigator shows it.
    map: Option<Box<Overview>>,
    /// Its layers, as the Layer palette shows them.
    thumbs: thumbs::Thumbs,
    /// The last number given to a line of each layer, and the cells lines
    /// went to that [`Shared::world`] does not know of yet.
    given: HashMap<EntityId, i64>,
    recent: Vec<(EntityId, Cell, EntityId)>,
    /// The lines in the hand.
    picked: pick::Picked,
}

/// The view on its way to another place.
#[derive(Debug)]
struct Flight {
    /// The stops still to go, the one it left last first.
    stops: VecDeque<Place>,
    /// When it left that one.
    since: Option<Instant>,
}

/// The whole drawing, small.
#[derive(Debug, Default)]
struct Overview {
    place: Place,
    /// The state of the lines and the room it was laid out for.
    stamp: u64,
    room: egui::Vec2,
    paper: Option<sue_core::Color>,
    tiles: Tiles,
}

impl Plane {
    /// Brings what is known of the lines in step with `arena`, some of it
    /// at a time; `true` once it is.
    fn follow(&mut self, arena: &Arena, picture: EntityId) -> bool {
        let known = self.shared.world.try_read();
        if known.is_ok_and(|world| world.is_up_to_date(arena) && world.stamp() == self.stamp) {
            // Most frames: nothing to ask the workers for.
            if !self.recent.is_empty() {
                self.recent.clear();
            }
            self.tiles.forget();
            return true;
        }
        self.shared.wanted.store(true, Ordering::Relaxed);
        let Ok(mut world) = self.shared.world.try_write() else {
            // A worker is looking; it will not be long.
            return false;
        };
        self.shared.wanted.store(false, Ordering::Relaxed);
        let mut change = Change::default();
        if !world.is_up_to_date(arena) {
            let started = Instant::now();
            let late = || started.elapsed() > READING;
            change = world.follow_until(arena, picture, &late);
            if let Some(gone) = world.take_gone() {
                tiles::let_go(gone);
            }
        }
        let (stamp, whole) = (world.stamp(), world.is_up_to_date(arena));
        drop(world);
        self.learn(&change, stamp);
        if whole {
            self.recent.clear();
            self.tiles.forget();
        }
        whole
    }

    /// The lines are at `stamp` now, `change` being what is new.
    fn learn(&mut self, change: &Change, stamp: u64) {
        self.stamp = stamp;
        if !change.is_empty() {
            self.tiles.follow(change, stamp);
            if let Some(map) = &mut self.map {
                map.tiles.follow(change, stamp);
            }
        }
    }

    /// Shows all of the drawing in `area`, and works on what is missing
    /// of it if there is `time`.
    fn overview(
        &mut self,
        ui: &Ui,
        area: Rect,
        time: bool,
        textures: &mut dyn TextureUpload,
    ) -> Option<&Overview> {
        let laid = |map: &Overview| map.stamp == self.stamp && map.room == area.size();
        if time
            && !self.map.as_deref().is_some_and(laid)
            && let Ok(world) = self.shared.world.try_read()
        {
            let place = world
                .extent()
                .and_then(|extent| Place::around(&extent, area))
                .unwrap_or_default();
            let map = self.map.get_or_insert_default();
            (map.stamp, map.room) = (self.stamp, area.size());
            map.paper = world.paper();
            map.place = place;
        }
        let map = self.map.as_mut()?;
        let painter = ui.painter().with_clip_rect(area);
        if let Some(paper) = map.paper {
            painter.rect_filled(area, egui::CornerRadius::ZERO, screen(paper));
        }
        let look = Look::new(&map.place, area, ui.ctx().pixels_per_point());
        let level = look.level();
        let again = time
            .then(|| map.tiles.work(&look, level, None, &self.shared, self.stamp))
            .flatten();
        let (shapes, more) = map.tiles.draw_tiles(&look, 1.0, textures);
        painter.extend(shapes);
        if more {
            ui.ctx().request_repaint();
        } else if let Some(again) = again {
            ui.ctx().request_repaint_after(again);
        }
        Some(map)
    }

    /// The number the next line of `layer` gets ([`Line::after`]).
    fn next(&self, layer: EntityId) -> i64 {
        let known = self
            .shared
            .world
            .read()
            .map_or(Line::ROOM, |world| world.next(layer));
        self.given
            .get(&layer)
            .map_or(known, |last| known.max(Line::after(*last)))
    }

    /// The entity with the lines of `layer` in `cell`, if there is one,
    /// or will be one by what is in `kept`.
    fn entity(
        &self,
        arena: &Arena,
        layer: EntityId,
        cell: &Cell,
        kept: &[(Cell, i64, EntityId)],
    ) -> Option<EntityId> {
        let now = kept.iter().find(|(at, ..)| at == cell).map(|(.., id)| *id);
        let there = |id: &EntityId| arena.get_by_id(*id).is_ok();
        now.or_else(|| {
            self.recent
                .iter()
                .find(|(of, at, _)| *of == layer && at == cell)
                .map(|(.., id)| *id)
                .filter(there)
        })
        .or_else(|| {
            let world = self.shared.world.read().ok()?;
            world.entity(layer, cell).filter(there)
        })
    }

    /// Lines went into `layer`: their cells, their numbers and the
    /// entities they are in. The arena was at `before`.
    fn kept(
        &mut self,
        arena: &Arena,
        before: u64,
        layer: EntityId,
        kept: Vec<(Cell, i64, EntityId)>,
    ) {
        let Some((cell, last, id)) = kept.last().cloned() else {
            return;
        };
        self.given.insert(layer, last);
        self.tiles.keep(&cell, last);
        if kept.len() == 1 && self.changed(arena, before, layer, &[id]) {
            return;
        }
        self.recent
            .extend(kept.into_iter().map(|(cell, _, id)| (layer, cell, id)));
    }

    /// Only what `cells` of `layer` hold is different since the arena was
    /// at `before`, so there is nothing else to look at, however large the
    /// drawing is. `false` when that has to wait for [`Self::follow`].
    fn changed(&mut self, arena: &Arena, before: u64, layer: EntityId, cells: &[EntityId]) -> bool {
        self.shared.wanted.store(true, Ordering::Relaxed);
        let known = self.shared.world.try_write().ok().and_then(|mut world| {
            let change = world.follow_some(arena, before, layer, cells)?;
            Some((change, world.stamp()))
        });
        self.shared.wanted.store(false, Ordering::Relaxed);
        let Some((change, stamp)) = known else {
            return false;
        };
        self.learn(&change, stamp);
        true
    }

    /// The numbers of the lines of `layer` a tip passes over on its way,
    /// in units of `cell`, by the entities that hold them. `None` while
    /// the lines are not known as they are now.
    fn touched(
        &self,
        arena: &Arena,
        layer: EntityId,
        cell: &Cell,
        way: [[f64; 2]; 2],
        radius: f64,
    ) -> Option<HashMap<EntityId, HashSet<i64>>> {
        let world = self.shared.world.read().ok()?;
        if !world.is_up_to_date(arena) {
            return None;
        }
        let mut out: HashMap<EntityId, HashSet<i64>> = HashMap::new();
        let mut hit = world.touched(layer, cell, way, radius);
        if hit.iter().any(|(_, line)| line.part > 0) {
            // All parts of a line go with one.
            let mut numbers = hit.iter().map(|(_, line)| line.order).collect();
            world.whole_strokes(layer, &mut numbers);
            hit = world.numbered(layer, &numbers);
        }
        for (home, line) in hit {
            if let Some(id) = world.entity(layer, &home) {
                out.entry(id).or_default().insert(line.order);
            }
        }
        Some(out)
    }

    /// What a round eraser of `radius` at `at` of `cell` leaves of the
    /// lines of `layer` it touches when it takes them up to their
    /// crossings ([`World::cut_at`]), where a pixel of the screen is
    /// `pixel` units: the edit that does it, if it does anything, the
    /// entities that are different after it, and whether it touched a
    /// filled shape. `None` while the lines are not known as they are now.
    fn cut(
        &self,
        arena: &Arena,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        [radius, pixel]: [f64; 2],
        edit: impl FnOnce() -> Edit,
    ) -> Option<(Option<Edit>, Vec<EntityId>, bool)> {
        let world = self.shared.world.read().ok()?;
        if !world.is_up_to_date(arena) {
            return None;
        }
        let cut = world.cut_at(layer, cell, at, radius, pixel);
        if cut.gone.is_empty() {
            return Some((None, Vec::new(), cut.filled));
        }
        let (edit, cells) = world.exchange(arena, edit(), layer, &cut.gone, &cut.left);
        Some((Some(edit), cells, cut.filled))
    }

    /// The color that shows at `at` of `cell`, the paper under it; `None`
    /// where nothing is painted yet.
    fn color(&self, cell: &Cell, at: [f64; 2]) -> Option<[u8; 3]> {
        let first = cell.at_level(self.tiles.level());
        let at = cell.map(&first)?.at(at);
        let by = at.map(|v| (v / CELL).floor());
        let tile = first.beside(by.map(|v| v as i64));
        let within = [0, 1].map(|axis| at[axis] - by[axis] * CELL);
        let [r, g, b, a] = self.tiles.color(&tile, within)?;
        let paper = self.shared.world.read().ok()?.paper().map(screen);
        let under = paper.map_or([u8::MAX; 3], |paper| [paper.r(), paper.g(), paper.b()]);
        let mix = |over: u8, under: u8| {
            let (over, under, a) = (u32::from(over), u32::from(under), u32::from(a));
            ((over * a + under * (255 - a) + 127) / 255) as u8
        };
        Some([mix(r, under[0]), mix(g, under[1]), mix(b, under[2])])
    }
}

impl SuePaint {
    /// Makes an endless canvas and puts it in front.
    pub(crate) fn make_endless(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        [r, g, b]: [u8; 3],
    ) {
        match store::create(name, sue_core::Color::srgb8(r, g, b)) {
            Ok((edit, picture)) => {
                if Self::apply(cx, edit) {
                    self.activate_new_drawing(&cx.world.arena, picture);
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// An endless canvas with nothing asked: a white one.
    pub(crate) fn new_endless(&mut self, cx: &mut AppletContext<'_>) {
        self.start_work(cx, |paint, cx| {
            paint.make_endless(cx, &tr!("endless-canvas"), [255; 3]);
        });
    }

    /// Whether the picture in front is an endless canvas.
    pub(crate) fn endless(&self, arena: &Arena) -> bool {
        self.picture()
            .is_some_and(|picture| is_endless(arena, picture))
    }

    /// Where the view of the canvas in front is.
    pub(crate) fn endless_place(&self) -> Option<Place> {
        let doc = self.doc()?;
        Some(Place {
            cell: doc.endless.as_ref()?.cell.clone(),
            view: doc.view,
        })
    }

    pub(crate) fn set_endless_place(&mut self, place: Place) {
        if let Some(doc) = self.doc_mut()
            && let Some(plane) = doc.endless.as_mut()
        {
            plane.cell = place.cell;
            doc.view = place.view;
        }
    }

    /// The view that shows all of the drawing, or where a new canvas
    /// starts when there is none.
    fn endless_all(&self, viewport: Rect) -> Place {
        self.doc()
            .and_then(|doc| doc.endless.as_ref())
            .and_then(|plane| {
                let world = plane.shared.world.read().ok()?;
                Place::around(&world.extent()?, viewport)
            })
            .unwrap_or_default()
    }

    /// The zoom dial went from `from` to `to` degrees.
    pub(crate) fn endless_dial(&mut self, from: f64, to: f64) {
        let viewport = self.viewport;
        if from != to
            && let Some(doc) = self.doc_mut()
        {
            let times = place::dial_times(from, to);
            doc.view
                .zoom_at(viewport, place::SIZE, viewport.center(), times);
        }
    }

    /// Fit on an endless canvas: all of the drawing. `false` on any other
    /// picture, which fits its own way.
    pub(crate) fn endless_fit(&mut self) -> bool {
        let plane = self.doc_mut().and_then(|doc| doc.endless.as_mut());
        plane.map(|plane| plane.fit = true).is_some()
    }

    /// Sets out to where all of the drawing shows, if that was asked for.
    fn endless_go_and_fit(&mut self, viewport: Rect) {
        let asked = self
            .doc_mut()
            .and_then(|doc| doc.endless.as_mut())
            .is_some_and(|plane| std::mem::take(&mut plane.fit));
        if let Some(now) = self.endless_place().filter(|_| asked) {
            let mut all = self.endless_all(viewport);
            let like = View {
                rotation: 0.0,
                ..now.view
            };
            all.look_as(&like, viewport);
            self.endless_fly(all);
        }
    }

    /// The whole drawing in the Navigator, and where the view is on it. A
    /// press goes there.
    pub(crate) fn endless_overview(
        &mut self,
        ui: &Ui,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let viewport = self.viewport;
        let drawing = self.gesture.is_some();
        let Some(here) = self.endless_place() else {
            return;
        };
        let Some(plane) = self
            .docs
            .get_mut(self.active)
            .and_then(|doc| doc.endless.as_mut())
            .filter(|plane| plane.ready)
        else {
            return;
        };
        let painter = ui.painter().with_clip_rect(area);
        // Not while a line is drawn: that would take the threads from it.
        let Some(map) = plane.overview(ui, area, !drawing, cx.textures) else {
            return;
        };
        // Where the view is: its frame, or when that is too small to see
        // two lines that cross there.
        let corners = [
            viewport.left_top(),
            viewport.right_top(),
            viewport.right_bottom(),
            viewport.left_bottom(),
        ]
        .map(|corner| map.place.seen(area, &here, viewport, corner));
        let line = theme.selected_stroke();
        let strokes = [
            egui::Stroke::new(
                line.width + theme.space(sue_wm::ui::Space::P2),
                theme.shadow,
            ),
            egui::Stroke::new(line.width, theme.focus()),
        ];
        let frame = Rect::from_points(&corners);
        let small = frame.width().max(frame.height()) < theme.space(sue_wm::ui::Space::P8);
        for stroke in strokes {
            if small {
                painter.hline(area.x_range(), frame.center().y, stroke);
                painter.vline(frame.center().x, area.y_range(), stroke);
            } else {
                painter.add(egui::Shape::closed_line(corners.to_vec(), stroke));
            }
        }
        let response = ui.interact(
            area,
            Id::unique("sue-paint-navigator"),
            Sense::click_and_drag(),
        );
        let name = tr!("navigator-picture");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
        let help = tr!("navigator-picture-help");
        let response =
            sue_wm::ui::tooltip(response, &sue_wm::ui::Tip::new(&name).help(&help), theme);
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if let Some(pointer) = response.interact_pointer_pos()
            && (response.dragged() || response.clicked())
        {
            let to = map.place.going_to(area, pointer, &here, viewport);
            plane.flight = None;
            self.set_endless_place(to);
        }
    }

    /// What `layer` of the canvas in front holds, for the Layer palette:
    /// what a texture is made from. `None` when
    /// there is no line on it; `Err` when the canvas is not endless.
    pub(crate) fn endless_thumb(
        &mut self,
        ui: &Ui,
        arena: &Arena,
        layer: EntityId,
    ) -> Result<Option<thumbs::Pixels<'_>>, ()> {
        let there = arena
            .get_by_id(layer)
            .is_ok_and(|entity| LayerKind::of(entity) == LayerKind::Raster);
        if !there || !self.endless(arena) {
            return Err(());
        }
        let drawing = self.gesture.is_some();
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return Ok(None);
        };
        if drawing {
            plane.thumbs.stop();
        }
        // The canvas goes first.
        let time = !drawing && !plane.tiles.is_busy();
        let (pixels, again) = plane.thumbs.of(layer, &plane.shared, time);
        if let Some(again) = again.filter(|_| !drawing) {
            ui.ctx().request_repaint_after(again);
        }
        Ok(pixels)
    }

    /// The canvas `index`, which is not the one in front, in `area`: all
    /// of its drawing. `false` when it is no endless canvas.
    pub(super) fn endless_beside(
        &mut self,
        ui: &Ui,
        index: usize,
        area: Rect,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let drawing = self.gesture.is_some();
        let Some(doc) = self.docs.get_mut(index) else {
            return false;
        };
        if !is_endless(&cx.world.arena, doc.picture) {
            return false;
        }
        let picture = doc.picture;
        let plane = doc.endless.get_or_insert_default();
        if !drawing && !plane.follow(&cx.world.arena, picture) {
            ui.ctx().request_repaint();
        }
        plane.overview(ui, area, !drawing, cx.textures);
        true
    }

    /// Shows an endless canvas `zoom` times as close as it started.
    /// `false` on any other picture.
    pub(crate) fn endless_zoom(&mut self, zoom: f32) -> bool {
        let Some(place) = self.endless_place() else {
            return false;
        };
        self.endless_fly(place.at_depth(f64::from(zoom).log2(), self.viewport));
        true
    }

    /// Zooms by `times` a little in every frame, about the pen, while a
    /// line is drawn on an endless canvas. `false` when none is.
    pub(crate) fn endless_glide_by(&mut self, times: f32) -> bool {
        let Some(Gesture::Endless(stroke)) = &self.gesture else {
            return false;
        };
        let pen = stroke.pen();
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return false;
        };
        let left = plane.glide.map_or(0.0, |(left, _)| left);
        plane.glide = Some((left + f64::from(times).log2(), pen));
        true
    }

    /// The next step of that, `later` seconds after the last.
    fn endless_glide(&mut self, ui: &Ui, viewport: Rect, later: f64) {
        let pen = match &self.gesture {
            Some(Gesture::Endless(stroke)) => Some(stroke.pen()),
            _ => None,
        };
        let Some(doc) = self.doc_mut() else {
            return;
        };
        let Some((left, at)) = doc.endless.as_mut().and_then(|plane| plane.glide.take()) else {
            return;
        };
        let at = pen.unwrap_or(at);
        let mut by = left * (1.0 - (-later / GLIDE).exp());
        if (left - by).abs() > 1e-3 {
            if let Some(plane) = &mut doc.endless {
                plane.glide = Some((left - by, at));
            }
            ui.ctx().request_repaint();
        } else {
            by = left;
        }
        doc.view
            .zoom_at(viewport, place::SIZE, at, by.exp2() as f32);
    }

    /// Gives up what a pen or a hand changes on an endless canvas right
    /// now: some of that is in the document and in no history yet. `false`
    /// when there is nothing.
    pub(crate) fn endless_give_up(&mut self, cx: &mut AppletContext<'_>) -> bool {
        let under_way = matches!(
            self.gesture,
            Some(Gesture::Endless(_) | Gesture::EndlessErase(_) | Gesture::EndlessHold(_))
        );
        if under_way {
            self.abandon_touch(cx);
        }
        under_way
    }

    /// Goes to `to`, seen all the way.
    pub(crate) fn endless_fly(&mut self, to: Place) {
        let viewport = self.viewport;
        let Some(from) = self.endless_place() else {
            return;
        };
        if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
            plane.flight = Some(Flight {
                stops: from.way(&to, viewport).into(),
                since: None,
            });
        }
    }

    /// Goes on to the cell the view is over by now, and takes along what
    /// is under way in the cell it was on.
    fn endless_settle(&mut self, viewport: Rect) {
        let Some(mut place) = self.endless_place() else {
            return;
        };
        let before = place.view.zoom;
        let map = place.settle(viewport);
        let times = place.view.zoom / before;
        if place.view != self.doc().map(|doc| doc.view).unwrap_or_default() || map.is_some() {
            self.set_endless_place(place);
        }
        if let Some(map) = map {
            self.endless_take_along(&map, times);
        }
    }

    /// Everything kept in picture pixels, moved by `map` to the cell the
    /// view is over now; the zoom became `times` what it was.
    fn endless_take_along(&mut self, map: &Map, times: f32) {
        let point = |at: [f32; 2]| map.at(at.map(f64::from)).map(|v| v as f32);
        let pos = |at: Pos2| Pos2::from(point([at.x, at.y]));
        match &mut self.gesture {
            Some(Gesture::Shape { from, to, .. }) => {
                *from = pos(*from);
                *to = pos(*to);
            }
            Some(Gesture::Lasso { points, .. } | Gesture::LassoFill { points, .. }) => {
                for at in points {
                    *at = point(*at);
                }
            }
            Some(Gesture::Scrub { base, .. }) => *base *= times,
            Some(Gesture::Lines(lines)) => {
                if let super::lines::LinesGesture::Loop { path, .. } = lines.as_mut() {
                    for at in path {
                        *at = point(*at);
                    }
                }
            }
            _ => {}
        }
        for at in &mut self.polyline {
            *at = point(*at);
        }
        self.figure_draft.take_along(&point);
    }

    /// The canvas area of an endless canvas.
    pub(super) fn endless_canvas(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        column: Column,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(doc) = self.doc_mut() {
            doc.endless.get_or_insert_default();
            doc.fit_viewport = Some(viewport.size());
        }
        let ready = |paint: &Self| {
            paint
                .doc()
                .and_then(|doc| doc.endless.as_ref())
                .is_some_and(|plane| plane.ready)
        };
        let salt = match column {
            Column::Main => Id::unique("sue-paint-canvas"),
            Column::Window => Id::unique((
                "sue-paint-canvas-window",
                self.doc().and_then(|doc| doc.window),
            )),
        };
        let response = ui.interact(viewport, salt, Sense::click_and_drag());
        let later = f64::from(ui.input(|input| input.stable_dt)).min(0.1);
        if ready(self) {
            self.endless_flight(ui);
            self.endless_glide(ui, viewport, later);
            self.endless_settle(viewport);
            self.canvas_input(ui, viewport, &response, place::SIZE, cx);
            self.endless_settle(viewport);
        }
        self.endless_pen_frame(viewport, later, &mut cx.world.arena);
        let whole = self
            .doc_mut()
            .and_then(|doc| doc.endless.as_mut())
            .is_some_and(|plane| plane.follow(&cx.world.arena, picture));
        if !whole {
            ui.ctx().request_repaint();
        }
        if whole
            && let Some(doc) = self.doc_mut()
            && let Some(plane) = doc.endless.as_mut()
            && plane.marked != plane.stamp
        {
            plane.marked = plane.stamp;
            doc.compositor.changed_elsewhere();
        }
        if whole && !ready(self) {
            let all = self.endless_all(viewport);
            self.set_endless_place(all);
            if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
                plane.ready = true;
            }
        }
        if whole {
            self.endless_go_and_fit(viewport);
        }
        let down = ui.input(|input| input.pointer.any_down());
        let more = self.endless_restyle_frame(whole, down, cx);
        if self.endless_pick_frame(&cx.world.arena, whole) || more {
            ui.ctx().request_repaint();
        }
        self.endless_draw(ui, viewport, cx, theme);
        self.overlays(ui, viewport, place::SIZE, &response, cx, theme);
        self.turn_readout(ui, viewport, theme);
        self.draft_keys(ui, place::SIZE, cx);
    }

    /// The next step of a flight. A press, the wheel or a finger ends it
    /// where it is.
    fn endless_flight(&mut self, ui: &Ui) {
        let viewport = self.viewport;
        let stopped = self.gesture.is_some()
            || !self.touches.is_empty()
            || ui.input(|input| {
                input.pointer.any_pressed()
                    || input.smooth_scroll_delta != egui::Vec2::ZERO
                    || input.zoom_delta() != 1.0
            });
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return;
        };
        let Some(flight) = plane.flight.as_mut().filter(|_| !stopped) else {
            plane.flight = None;
            return;
        };
        let since = flight.since.get_or_insert_with(Instant::now);
        let [from, to] = [0, 1].map(|at| &flight.stops[at]);
        let far = (from.depth() - to.depth()).abs();
        let long = (0.25 + far * FLIGHT).min(LONGEST);
        let t = since.elapsed().as_secs_f64() / long;
        // Slow at both ends.
        let eased = t.clamp(0.0, 1.0);
        let eased = eased * eased * (3.0 - 2.0 * eased);
        let place = from.towards(to, eased, viewport);
        if t >= 1.0 {
            flight.stops.pop_front();
            flight.since = None;
            if flight.stops.len() < 2 {
                plane.flight = None;
            }
        }
        self.set_endless_place(place);
        ui.ctx().request_repaint();
    }

    /// Puts what is in sight on the screen.
    fn endless_draw(&mut self, ui: &Ui, viewport: Rect, cx: &mut AppletContext<'_>, theme: &Theme) {
        let cover = self.cover;
        let Some(place) = self.endless_place() else {
            return;
        };
        let layer = self
            .doc()
            .and_then(|doc| doc.layer)
            .filter(|layer| takes_lines(&cx.world.arena, *layer));
        let doc = self.docs.get_mut(self.active);
        let Some(plane) = doc.and_then(|doc| doc.endless.as_mut()) else {
            return;
        };
        let drawing = match &self.gesture {
            Some(Gesture::Endless(stroke)) => Some(stroke),
            _ => None,
        };
        let painter = ui.painter().with_clip_rect(viewport);
        if let Some(paper) = plane
            .shared
            .world
            .try_read()
            .ok()
            .and_then(|world| world.paper())
        {
            painter.rect_filled(
                viewport,
                egui::CornerRadius::ZERO,
                screen(paper).gamma_multiply(cover),
            );
        }
        if !plane.ready {
            return;
        }
        plane.pixels_per_point = ui.ctx().pixels_per_point();
        let look = Look::new(&place, viewport, plane.pixels_per_point);
        let level = look.level();
        let left = plane.tiles.wet();
        let again = plane
            .tiles
            .work(&look, level, layer, &plane.shared, plane.stamp);
        let (shapes, more) = plane.tiles.draw_tiles(&look, cover, cx.textures);
        painter.extend(shapes);
        let alone = drawing.is_some_and(|stroke| stroke.goes_on_alone());
        if left || more || alone || plane.flight.is_some() {
            ui.ctx().request_repaint();
        } else if let Some(again) = again {
            ui.ctx().request_repaint_after(again);
        }
        if self.endless_show_pick(&painter, viewport, cover, cx.textures, theme) {
            ui.ctx().request_repaint();
        }
    }
}

/// How the outline of a brush shows: as it is, or on an endless canvas
/// round and as large on the screen as the brush says.
pub(super) fn tip_seen(view: View, endless: bool, mask: bool) -> (View, bool) {
    if endless {
        (View { zoom: 1.0, ..view }, true)
    } else {
        (view, mask)
    }
}

/// The paper's color on the screen.
fn screen(color: sue_core::Color) -> egui::Color32 {
    let color = color.to_space(sue_core::ColorSpace::Srgb);
    let [r, g, b] = crate::color::bytes(color.rgb);
    let alpha = color.alpha.clamp(0.0, 1.0);
    egui::Color32::from_rgb(r, g, b).gamma_multiply(alpha)
}
