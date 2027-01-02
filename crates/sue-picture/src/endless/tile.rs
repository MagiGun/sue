//! One cell of an endless canvas as pixels.
//!
//! What a tile looks like depends on the document and the cell alone.
//! First [`Shown::of`] finds what shows there ([`World`] is only needed
//! for that), then [`Shown::paint`] paints it, on any thread.

use std::cell::RefCell;
use std::f64::consts::PI;
use std::sync::Arc;

use sue_core::EntityId;
use sue_core::clock::Instant;
use sue_model::picture::LayerStyle;

use super::CELL;
use super::cell::{Cell, Map};
use super::cover::Cover;
pub use super::cover::{Marks, Rect, SIDE};
use super::field;
use super::index::{self, Item, World};
use super::line::Line;
use super::pace;
use super::paint::{self, CLEAR, Px, Stack, Wet, byte, shown, straight};
pub use super::paint::{Paint, Sheet};
use super::pane::Window;
use super::print;

/// A line smaller than this many pixels is not there to be seen.
const LEAST: f64 = 1.0 / 16.0;

/// By when a tile is wanted. What is not painted by then of the lines
/// whose brush takes long shows as an even line, which is as dark and as
/// wide.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hurry {
    /// None when it may take as long as it does.
    pub until: Option<Instant>,
    /// It came to that: the tile is to be painted again.
    pub rough: bool,
}

impl Hurry {
    fn is_over(&self) -> bool {
        self.until.is_some_and(|until| Instant::now() > until)
    }
}

/// What shows in one cell, ready to be painted.
#[derive(Debug)]
pub struct Shown {
    paper: Paint,
    sheets: Vec<index::Sheet>,
}

/// One cell painted: the layers in their places, so a line can be drawn
/// on one of them without painting anything else again.
#[derive(Clone, Debug)]
pub struct Tile {
    /// The paper and the layers under the first of `sheets`, as one.
    pub(super) under: Paint,
    /// The layer that is drawn on and the ones over it.
    pub(super) sheets: Vec<Sheet>,
    /// What is on it already of the line that is being drawn, when that is
    /// kept in parts.
    pub stroke: Option<Arc<Cover>>,
}

thread_local! {
    /// The buffers a tile is painted in, kept for the next one.
    static ROOM: RefCell<(Cover, Vec<Px>)> = RefCell::default();
}

impl Shown {
    /// What `cell` shows.
    #[must_use]
    pub fn of(world: &World, cell: &Cell) -> Self {
        let paper = world.paper.map_or(Paint::NONE, |color| {
            let color = color.to_space(sue_core::ColorSpace::Srgb);
            let [r, g, b] = color.rgb.map(|v| v.clamp(0.0, 1.0));
            let a = color.alpha.clamp(0.0, 1.0);
            Paint::Flat([r * a, g * a, b * a, a])
        });
        Self {
            paper,
            sheets: world.sheets(cell, None),
        }
    }

    /// What `cell` has of the lines of `layer`, shown or not, as if there
    /// was nothing else.
    #[must_use]
    pub fn of_layer(world: &World, cell: &Cell, layer: EntityId) -> Self {
        let mut sheets = world.sheets(cell, Some(layer));
        for sheet in &mut sheets {
            sheet.style = LayerStyle::default();
        }
        Self {
            paper: Paint::NONE,
            sheets,
        }
    }

    /// The same with nothing under the lines.
    #[must_use]
    pub fn without_paper(self) -> Self {
        Self {
            paper: Paint::NONE,
            ..self
        }
    }

    /// What there is of `layer` in it, in order, from the bottom.
    pub(super) fn items_of(self, layer: EntityId) -> Vec<Item> {
        (self.sheets.into_iter())
            .find(|sheet| sheet.id == layer)
            .map_or_else(Vec::new, |sheet| sheet.items)
    }

    /// How many lines and pixels there are to look at.
    #[must_use]
    pub fn items(&self) -> usize {
        self.sheets.iter().map(|sheet| sheet.items.len()).sum()
    }

    /// Paints it, keeping `layer` and what is over it apart, and what
    /// the line `stroke` of that layer covers. `None` when `stop` says
    /// nobody waits for it any more.
    #[must_use]
    pub fn paint(
        self,
        layer: Option<EntityId>,
        stroke: Option<i64>,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Option<Tile> {
        self.paint_by(&mut Hurry::default(), layer, stroke, stop)
    }

    /// [`Self::paint`] when there may be a `hurry`.
    #[must_use]
    pub fn paint_by(
        self,
        hurry: &mut Hurry,
        layer: Option<EntityId>,
        stroke: Option<i64>,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Option<Tile> {
        pace::at_once(self.in_bits(hurry, layer, stroke, stop))
    }

    /// [`Self::paint_by`] as work that can be done in [`pace::Bits`].
    pub async fn in_bits(
        self,
        hurry: &mut Hurry,
        layer: Option<EntityId>,
        stroke: Option<i64>,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Option<Tile> {
        let mut sheets = Vec::with_capacity(self.sheets.len());
        let mut covers = None;
        for sheet in &self.sheets {
            let mut told = stroke
                .filter(|_| Some(sheet.id) == layer)
                .map(|stroke| (stroke, &mut covers));
            let mut room = ROOM.take();
            let paint = layer_of(&sheet.items, &mut room, &mut told, hurry, stop).await;
            ROOM.set(room);
            sheets.push(Sheet {
                id: sheet.id,
                style: sheet.style,
                paint: paint?,
            });
            pace::rest().await;
        }
        // The layer drawn on, or the one it is held to.
        let mut first = sheets
            .iter()
            .position(|sheet| Some(sheet.id) == layer)
            .unwrap_or(sheets.len());
        while first > 0 && sheets.get(first).is_some_and(|sheet| sheet.style.clip) {
            first -= 1;
        }
        let over = sheets.split_off(first);
        Some(Tile {
            under: merged(self.paper, &sheets),
            sheets: over,
            stroke: covers,
        })
    }
}

/// `under` with the layers `sheets` over it.
fn merged(under: Paint, sheets: &[Sheet]) -> Paint {
    if sheets.iter().all(|sheet| sheet.paint.is_none()) {
        return under;
    }
    let mut pixels = Vec::with_capacity(SIDE * SIDE);
    paint::stack(&under, sheets, WHOLE, |row| {
        pixels.extend(row.iter().map(|px| px.map(byte)));
    });
    // One color all over stays one.
    match pixels.first() {
        Some(first) if pixels.iter().all(|px| px == first) => {
            Paint::Flat(first.map(|v| f32::from(v) / 255.0))
        }
        _ => Paint::Pixels(pixels.into()),
    }
}

/// All of a tile.
pub const WHOLE: Rect = Rect {
    x0: 0,
    y0: 0,
    x1: SIDE,
    y1: SIDE,
};

/// What an item does before it is looked at pixel by pixel.
enum Reach {
    /// It covers all of the tile, this strong.
    All(f32),
    /// Some of it.
    Some,
    /// It is made of these pixels.
    Seen(Window),
}

fn reach(item: &Item) -> Reach {
    let full = match item {
        Item::Line(line, map) => field::covers(line, map),
        Item::Deep(deep) => deep.full().filter(|_| deep.tint.is_none()),
        Item::Near(near) => return Reach::Seen(near.window()),
        Item::Pane(..) | Item::Flat(_) => None,
    };
    // What does not meet the colors under it as ink does is laid pixel by
    // pixel.
    full.filter(|_| item.line().is_none_or(|line| paint::blend(line).is_none()))
        .map_or(Reach::Some, Reach::All)
}

/// Whether nothing under `item` is there to be seen: it is full, opaque
/// ink or pixels that are.
fn hides(item: &Item, reach: &Reach) -> bool {
    match (reach, item) {
        (Reach::All(strength), _) => {
            (item.line()).is_some_and(|line| strength * line.opacity >= 1.0)
        }
        (Reach::Seen(window), _) => window.hides,
        (Reach::Some, Item::Flat(flat)) => flat.stain.hides(),
        (Reach::Some, _) => false,
    }
}

/// What a layer is so far.
pub(super) struct Ground<'a> {
    pub pixels: &'a mut Vec<Px>,
    /// One color, as long as there are no pixels.
    pub flat: Px,
    pub painted: bool,
}

impl Ground<'_> {
    /// Its pixels, from now on.
    fn painted(&mut self) -> &mut [Px] {
        if !self.painted {
            self.painted = true;
            self.pixels.clear();
            self.pixels.resize(super::cover::ROW * SIDE, self.flat);
        }
        self.pixels
    }

    /// Lays the pixels `item` is made of.
    fn lay(&mut self, item: &Item, reach: &Reach) {
        match (item, reach) {
            (Item::Pane(pane, map), _) => pane.lay(map, self.painted()),
            (Item::Near(near), Reach::Seen(window)) => {
                if !window.is_empty {
                    window.lay(&near.map, self.painted());
                }
            }
            (Item::Flat(flat), _) if self.painted => {
                for px in self.pixels.iter_mut() {
                    flat.stain.lay(px);
                }
            }
            (Item::Flat(flat), _) => flat.stain.lay(&mut self.flat),
            _ => {}
        }
    }
}

/// Paints one layer. What the line `told` asks for covers goes there.
async fn layer_of(
    items: &[Item],
    (cover, pixels): &mut (Cover, Vec<Px>),
    told: &mut Option<(i64, &mut Option<Arc<Cover>>)>,
    hurry: &mut Hurry,
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<Paint> {
    // Pixels only from the first line on that ends in the tile.
    let mut ground = Ground {
        pixels,
        flat: CLEAR,
        painted: false,
    };
    lay(items, cover, &mut ground, told, hurry, stop).await?;
    Some(if ground.painted {
        paint::kept(ground.pixels)
    } else {
        Paint::Flat(ground.flat)
    })
}

/// Lays `items` on what there is, in their order.
pub(super) async fn lay(
    items: &[Item],
    cover: &mut Cover,
    ground: &mut Ground<'_>,
    told: &mut Option<(i64, &mut Option<Arc<Cover>>)>,
    hurry: &mut Hurry,
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<()> {
    // A tile that was left in the middle of a stroke left that there.
    cover.clear();
    // What lies under full, opaque ink is not there to be seen.
    let mut reaches: Vec<Reach> = Vec::with_capacity(items.len());
    for item in items.iter().rev() {
        let reach = reach(item);
        let last = hides(item, &reach);
        reaches.push(reach);
        if last {
            break;
        }
    }
    let first = items.len() - reaches.len();
    // What the stroke at hand covers: all of the tile that strong, and
    // whether there is more of it in `cover`.
    let (mut all, mut some) = (0.0_f32, false);
    for (at, (item, reach)) in items[first..].iter().zip(reaches.iter().rev()).enumerate() {
        let at = first + at;
        let Some(line) = item.line() else {
            if stop() {
                return None;
            }
            pace::rest().await;
            ground.lay(item, reach);
            continue;
        };
        if at.is_multiple_of(16) || line.brushed.is_some() {
            if stop() {
                return None;
            }
            pace::rest().await;
        }
        match (reach, item) {
            (Reach::All(strength), _) => all = all.max(*strength),
            (_, Item::Line(line, map)) => {
                prepared(line, map, hurry).await;
                some |= draw(line, map, cover, hurry);
            }
            (_, Item::Deep(deep)) => {
                deep.draw(cover);
                if let Some(tint) = deep.tint {
                    cover.tinted(tint);
                }
                some = true;
            }
            _ => {}
        }
        if (items.get(at + 1).and_then(Item::line)).is_some_and(|next| next.goes_on(line)) {
            // The rest of the same stroke: laid at once, or it would show
            // where its parts meet.
            continue;
        }
        let (strength, some) = (std::mem::take(&mut all), std::mem::take(&mut some));
        if let Some((stroke, covers)) = told
            && line.stroke() == Some(*stroke)
        {
            let mut all = Cover::default();
            all.at_least(strength);
            all.with(cover, false);
            **covers = Some(Arc::new(all));
        }
        if !some {
            if strength <= 0.0 {
                continue;
            }
            let (ink, erases) = (paint::ink(line), line.kind.erases());
            if ground.painted {
                for px in ground.pixels.iter_mut() {
                    *px = paint::stain(*px, strength, ink, erases);
                }
            } else {
                ground.flat = paint::stain(ground.flat, strength, ink, erases);
            }
            continue;
        }
        cover.at_least(strength);
        paint::lay(ground.painted(), cover, line);
        cover.clear();
    }
    Some(())
}

/// Has what the brush of `line` lays there by the time it is drawn, if
/// that is not too late for who is in a hurry.
pub(super) async fn prepared(line: &Line, map: &Map, hurry: &Hurry) {
    let known = (line.brushed.as_ref()).is_some_and(|brushed| brushed.brush.known().is_some());
    if known && !hurry.is_over() && is_seen(line, map) && !print::is_faint(line, map) {
        pace::within(hurry.until, print::print(line, map)).await;
    }
}

/// Draws the coverage of `line`; `true` when there is any.
pub(super) fn draw(line: &Line, map: &Map, cover: &mut Cover, hurry: &mut Hurry) -> bool {
    if let Some(brushed) = &line.brushed
        && brushed.brush.known().is_some()
    {
        if !is_seen(line, map) {
            return false;
        }
        if !print::is_faint(line, map) {
            let adds = brushed.brush.adds_up();
            if let Some(print) = print::ready(line, map) {
                return cover.print(&print, line.color, adds);
            }
            if !hurry.is_over() {
                let print = pace::at_once(print::print(line, map));
                return cover.print(&print, line.color, adds);
            }
            hurry.rough = true;
            if let Some(print) = print::blurred(line, map) {
                return cover.print(&print, line.color, adds);
            }
        }
        let (even, color) = print::even(line);
        let some = draw(&even, map, cover, hurry);
        if some && color != line.color {
            cover.tinted(color);
        }
        return some;
    }
    if map.scale < 1.0 {
        if !is_seen(line, map) {
            return false;
        }
        if size_of(line) * map.scale < 1.0 {
            let (middle, area) = ink_of(line);
            return cover.dot(map.at(middle), area * map.scale * map.scale);
        }
    }
    if line.kind.is_filled() {
        cover.fill(line, map)
    } else {
        cover.path(line, map)
    }
}

/// How far `line` goes, in units.
fn size_of(line: &Line) -> f64 {
    let [left, top, right, bottom] = line.bounds();
    (right - left).max(bottom - top)
}

/// Whether it is large enough to be seen.
fn is_seen(line: &Line, map: &Map) -> bool {
    map.scale >= 1.0 || size_of(line) * map.scale >= LEAST
}

/// The middle of a line's ink and how much there is of it, in square
/// units.
fn ink_of(line: &Line) -> ([f64; 2], f64) {
    let knots = &line.knots;
    if line.kind.is_filled() {
        let mut twice = 0.0;
        for pair in knots.windows(2) {
            twice += pair[0].at[0] * pair[1].at[1] - pair[1].at[0] * pair[0].at[1];
        }
        let [left, top, right, bottom] = line.bounds();
        return (
            [(left + right) * 0.5, (top + bottom) * 0.5],
            twice.abs() * 0.5,
        );
    }
    let (mut at, mut area) = ([0.0; 2], 0.0);
    let mut add = |x: f64, y: f64, ink: f64| {
        at[0] += x * ink;
        at[1] += y * ink;
        area += ink;
    };
    for (a, b) in knots.iter().step_by(2).zip(knots.iter().skip(2).step_by(2)) {
        let long = (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]);
        let ink = long * (a.radius + b.radius) * f64::from(a.strength + b.strength) * 0.5;
        add((a.at[0] + b.at[0]) * 0.5, (a.at[1] + b.at[1]) * 0.5, ink);
    }
    for end in [&knots[0], &knots[knots.len() - 1]] {
        let ink = end.radius * end.radius * PI * 0.5 * f64::from(end.strength);
        add(end.at[0], end.at[1], ink);
    }
    if area <= 0.0 {
        return (knots[0].at, 0.0);
    }
    (at.map(|v| v / area), area)
}

impl Tile {
    /// The one color it is all over, if it is.
    #[must_use]
    pub fn flat(&self) -> Option<[u8; 4]> {
        if !matches!(self.under, Paint::Flat(_))
            || !self
                .sheets
                .iter()
                .all(|sheet| matches!(sheet.paint, Paint::Flat(_)))
        {
            return None;
        }
        let mut out = CLEAR;
        let one = Rect {
            x0: 0,
            y0: 0,
            x1: 1,
            y1: 1,
        };
        paint::stack(&self.under, &self.sheets, one, |row| out = row[0]);
        Some(straight(out).map(byte))
    }

    /// Its pixels in `rect` (straight RGBA), row after row.
    #[must_use]
    pub fn pixels(&self, rect: Rect) -> Vec<u8> {
        let count = rect.x1.saturating_sub(rect.x0) * rect.y1.saturating_sub(rect.y0);
        let mut out = Vec::with_capacity(count * 4);
        paint::stack(&self.under, &self.sheets, rect, |row| {
            out.extend(row.iter().flat_map(|px| shown(*px)));
        });
        out
    }

    /// Puts the pixels at `marks` into `pixels` (straight RGBA, all of the
    /// tile), with the lines `wet` on it that are being drawn.
    pub(super) fn show(&self, wet: &[Wet<'_>], marks: &Marks, pixels: &mut [u8]) {
        let mut stack = Stack::default();
        for (row, from, to) in marks.spans() {
            let px = stack.span(&self.under, &self.sheets, wet, row, [from, to]);
            let at = (row * SIDE + from) * 4;
            let out = &mut pixels[at..at + (to - from) * 4];
            for (out, px) in out.as_chunks_mut::<4>().0.iter_mut().zip(px) {
                *out = shown(*px);
            }
        }
    }

    /// How much memory it holds.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let sheets: usize = self.sheets.iter().map(|sheet| sheet.paint.bytes()).sum();
        let stroke = self.stroke.as_ref().map_or(0, |cover| cover.px.len() * 4);
        self.under.bytes() + sheets + stroke
    }

    /// Whether `layer` can be drawn on without painting it again.
    #[must_use]
    pub fn has(&self, layer: EntityId) -> bool {
        self.sheets.iter().any(|sheet| sheet.id == layer)
    }
}

/// Paints `cell` of `world` here and now.
#[must_use]
pub fn paint(world: &World, cell: &Cell, layer: Option<EntityId>) -> Tile {
    Shown::of(world, cell)
        .paint(layer, None, &|| false)
        .unwrap_or(Tile {
            under: Paint::NONE,
            sheets: Vec::new(),
            stroke: None,
        })
}

/// How many units of `cell` are to the left of and above the pixel
/// `[0, 0]`'s corner: a tile's rim.
pub const RIM: f64 = (SIDE as f64 - CELL) * 0.5;
