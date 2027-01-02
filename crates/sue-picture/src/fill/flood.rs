//! Which pixels a fill takes, found tile by tile.
//!
//! The area grows from the pixel clicked through tiles of 64 pixels a
//! side. A tile is looked at when the area first reaches it, a tile of one
//! color is taken whole, and inside a tile the area spreads a row of 64
//! pixels at a time. A fill of a small shape on a huge canvas costs what
//! the shape does, and one of the empty canvas around a drawing little
//! more than the drawing's own edge.

use super::look::Look;
use super::scale::{beside, reach as scale_reach, scaled};
use super::{AreaSettings, dilate, gap_radius, nearby_centers, softened};
use crate::brush::AntiAlias;
use crate::composite::each_index;
use crate::select::{Op, Part, SIDE, Selection, cut};

const WIDE: usize = SIDE as usize;

/// The side of the blocks tiles are looked at in, in tiles: enough of
/// them for every core at once.
const BLOCK: usize = 8;

/// The pixels of a tile the area may take, a bit each, row by row.
enum Open {
    None,
    All,
    Some(Box<[u64; WIDE]>),
}

/// The first `count` bits.
const fn first(count: u32) -> u64 {
    if count >= 64 {
        u64::MAX
    } else {
        (1 << count) - 1
    }
}

impl Open {
    /// The open pixels of a tile `inner` pixels wide and high, told by
    /// `open` for each, row by row.
    fn of(inner: [u32; 2], mut open: impl FnMut(usize) -> bool) -> Self {
        let mut rows = Box::new([0_u64; WIDE]);
        let (mut any, mut all) = (false, true);
        for (y, row) in rows.iter_mut().enumerate().take(inner[1] as usize) {
            let start = y * inner[0] as usize;
            for x in 0..inner[0] as usize {
                *row |= u64::from(open(start + x)) << x;
            }
            any |= *row != 0;
            all &= *row == first(inner[0]);
        }
        match (any, all) {
            (false, _) => Self::None,
            (_, true) => Self::All,
            _ => Self::Some(rows),
        }
    }
}

/// What a color has to be like for the area to take it.
struct Alike {
    pixel: [u8; 4],
    target: [u8; 4],
    limit: u8,
}

fn premultiplied(pixel: [u8; 4]) -> [u8; 4] {
    let alpha = u32::from(pixel[3]);
    let part = |value: u8| (u32::from(value) * alpha / 255) as u8;
    [part(pixel[0]), part(pixel[1]), part(pixel[2]), pixel[3]]
}

impl Alike {
    fn new(pixel: [u8; 4], tolerance: f32) -> Self {
        Self {
            pixel,
            target: premultiplied(pixel),
            limit: (tolerance.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }

    /// No premultiplied channel differs by more than the tolerance.
    fn holds(&self, pixel: [u8; 4]) -> bool {
        pixel == self.pixel
            || premultiplied(pixel)
                .iter()
                .zip(self.target)
                .all(|(a, b)| a.abs_diff(b) <= self.limit)
    }

    fn open(&self, look: &Look<'_>, rect: [u32; 4]) -> Open {
        if let Some(color) = look.even(rect) {
            return if self.holds(color) {
                Open::All
            } else {
                Open::None
            };
        }
        let pixels = look.read(rect);
        let pixels = pixels.as_chunks::<4>().0;
        Open::of([rect[2] - rect[0], rect[3] - rect[1]], |index| {
            self.holds(pixels[index])
        })
    }
}

/// The selected pixels of `rect`, one tile of `selection`.
fn selected(selection: &Selection, rect: [u32; 4]) -> Open {
    let rect = rect.map(i64::from);
    match selection.even_over(rect) {
        Some(0) => Open::None,
        Some(_) => Open::All,
        None => {
            let part = selection.part(rect);
            let inner = [rect[2] - rect[0], rect[3] - rect[1]].map(|v| v as u32);
            Open::of(inner, |index| part[index] != 0)
        }
    }
}

/// `seed` spread both ways along a row through the pixels of `free` side
/// by side with it.
fn along(seed: u64, free: u64) -> u64 {
    let (mut right, mut left) = (seed & free, seed & free);
    let (mut up, mut down) = (free, free);
    let mut step = 1;
    while step < 64 {
        right |= up & (right << step);
        up &= up << step;
        left |= down & (left >> step);
        down &= down >> step;
        step *= 2;
    }
    right | left
}

/// Spreads `area` through the pixels of `free` joined to it.
fn spread(area: &mut [u64; WIDE], free: &[u64; WIDE]) {
    for (row, free) in area.iter_mut().zip(free) {
        *row = along(*row, *free);
    }
    loop {
        let mut changed = false;
        let mut reach = |y: usize, from: usize| {
            let grown = area[y] | (area[from] & free[y]);
            if grown != area[y] {
                area[y] = along(grown, free[y]);
                changed = true;
            }
        };
        for y in 1..WIDE {
            reach(y, y - 1);
        }
        for y in (0..WIDE - 1).rev() {
            reach(y, y + 1);
        }
        if !changed {
            return;
        }
    }
}

/// Where the area comes into a tile: a side and the pixels along it, the
/// pixel clicked, or any of them.
enum Enter {
    Top(u64),
    Bottom(u64),
    Left(u64),
    Right(u64),
    At(u32, u32),
    In(Open),
}

impl Enter {
    fn seeds(self) -> [u64; WIDE] {
        let mut rows = [0; WIDE];
        match self {
            Self::Top(bits) => rows[0] = bits,
            Self::Bottom(bits) => rows[WIDE - 1] = bits,
            Self::Left(bits) => {
                for (y, row) in rows.iter_mut().enumerate() {
                    *row = bits >> y & 1;
                }
            }
            Self::Right(bits) => {
                for (y, row) in rows.iter_mut().enumerate() {
                    *row = (bits >> y & 1) << 63;
                }
            }
            Self::At(x, y) => rows[y as usize] = 1 << x,
            Self::In(Open::None) => {}
            Self::In(Open::All) => rows = [u64::MAX; WIDE],
            Self::In(Open::Some(bits)) => rows = *bits,
        }
        rows
    }
}

/// The pixels a side of a picture is cut into tiles by.
struct Tiles {
    size: [u32; 2],
    columns: usize,
    rows: usize,
}

impl Tiles {
    fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            columns: size[0].div_ceil(SIDE) as usize,
            rows: size[1].div_ceil(SIDE) as usize,
        }
    }

    fn rect(&self, tile: usize) -> [u32; 4] {
        let (x, y) = (
            (tile % self.columns) as u32 * SIDE,
            (tile / self.columns) as u32 * SIDE,
        );
        [
            x,
            y,
            (x + SIDE).min(self.size[0]),
            (y + SIDE).min(self.size[1]),
        ]
    }

    /// Every tile of the block `tile` is in.
    fn block(&self, tile: usize) -> impl Iterator<Item = usize> {
        let (x, y) = (
            tile % self.columns / BLOCK * BLOCK,
            tile / self.columns / BLOCK * BLOCK,
        );
        let columns = self.columns;
        let across = x..(x + BLOCK).min(columns);
        (y..(y + BLOCK).min(self.rows))
            .flat_map(move |row| across.clone().map(move |column| row * columns + column))
    }
}

/// How an area is to be found: stopped once `stop` says so, and given up
/// where it reaches the picture's edge when it has to be `closed`.
#[derive(Clone, Copy)]
struct Way<'a> {
    closed: bool,
    stop: &'a dyn Fn() -> bool,
}

/// The pixels joined to `seed`, side by side, through those `open` tells
/// tile by tile. `None` when it was given up.
fn reach(
    size: [u32; 2],
    seed: [u32; 2],
    way: Way<'_>,
    open: impl Fn([u32; 4]) -> Open + Sync,
) -> Option<Selection> {
    let start = (seed[1] / SIDE) as usize * Tiles::new(size).columns + (seed[0] / SIDE) as usize;
    let seed = Enter::At(seed[0] % SIDE, seed[1] % SIDE);
    reach_from(size, vec![(start, seed)], way, open)
}

/// [`reach`] from wherever `todo` comes into a tile.
fn reach_from(
    size: [u32; 2],
    mut todo: Vec<(usize, Enter)>,
    way: Way<'_>,
    open: impl Fn([u32; 4]) -> Open + Sync,
) -> Option<Selection> {
    let tiles = Tiles::new(size);
    let count = tiles.columns * tiles.rows;
    let mut known: Vec<Option<Open>> = (0..count).map(|_| None).collect();
    let mut taken: Vec<Open> = (0..count).map(|_| Open::None).collect();
    loop {
        let mut later = Vec::new();
        while let Some((tile, enter)) = todo.pop() {
            let Some(open) = &known[tile] else {
                later.push((tile, enter));
                continue;
            };
            let [x0, y0, x1, y1] = tiles.rect(tile);
            let inner = [x1 - x0, y1 - y0];
            let new = match (open, &mut taken[tile]) {
                (Open::None, _) | (_, Open::All) => continue,
                (Open::All, taken) => {
                    *taken = Open::All;
                    let mut rows = [0; WIDE];
                    rows[..inner[1] as usize].fill(first(inner[0]));
                    rows
                }
                (Open::Some(open), taken) => {
                    let had = match taken {
                        Open::Some(had) => **had,
                        _ => [0; WIDE],
                    };
                    let mut free = **open;
                    for (free, had) in free.iter_mut().zip(had) {
                        *free &= !had;
                    }
                    let mut new = enter.seeds();
                    for (seeds, free) in new.iter_mut().zip(free) {
                        *seeds &= free;
                    }
                    if new == [0; WIDE] {
                        continue;
                    }
                    spread(&mut new, &free);
                    let mut all = Box::new(new);
                    for (row, had) in all.iter_mut().zip(had) {
                        *row |= had;
                    }
                    *taken = Open::Some(all);
                    new
                }
            };
            let side = |x: u32| {
                let bit = |(y, row): (usize, &u64)| (row >> x & 1) << y;
                new.iter().enumerate().map(bit).fold(0, |a, b| a | b)
            };
            let bottom = new[inner[1] as usize - 1];
            let (left, right) = (side(0), side(inner[0] - 1));
            let (column, row) = (tile % tiles.columns, tile / tiles.columns);
            for (bits, last, next, enter) in [
                (new[0], row == 0, tile.wrapping_sub(tiles.columns), {
                    Enter::Bottom(new[0])
                }),
                (bottom, row + 1 == tiles.rows, tile + tiles.columns, {
                    Enter::Top(bottom)
                }),
                (left, column == 0, tile.wrapping_sub(1), Enter::Right(left)),
                (right, column + 1 == tiles.columns, tile + 1, {
                    Enter::Left(right)
                }),
            ] {
                if bits == 0 {
                    continue;
                }
                if !last {
                    todo.push((next, enter));
                } else if way.closed {
                    return None;
                }
            }
        }
        if later.is_empty() {
            break;
        }
        if (way.stop)() {
            return None;
        }
        let mut asked = vec![false; count];
        let mut unknown: Vec<usize> = Vec::new();
        for (tile, _) in &later {
            if known[*tile].is_none() && !asked[*tile] {
                for tile in tiles.block(*tile).filter(|tile| known[*tile].is_none()) {
                    asked[tile] = true;
                    unknown.push(tile);
                }
            }
        }
        let found = each_index(unknown.len(), |index| open(tiles.rect(unknown[index])));
        for (tile, open) in unknown.into_iter().zip(found) {
            known[tile] = Some(open);
        }
        todo = later;
    }
    drop(known);
    Some(as_selection(size, &taken))
}

/// The selection of the `taken` pixels of every tile.
fn as_selection(size: [u32; 2], taken: &[Open]) -> Selection {
    let columns = size[0].div_ceil(SIDE) as usize;
    Selection::made_of(size[0], size[1], |rect| {
        let tile = (rect[1] / SIDE) as usize * columns + (rect[0] / SIDE) as usize;
        match &taken[tile] {
            Open::None => Part::Even(0),
            Open::All => Part::Even(255),
            Open::Some(rows) => {
                let across = rect[2] - rect[0];
                let rows = rows.iter().take((rect[3] - rect[1]) as usize);
                let value = |row: u64, x: u32| if row >> x & 1 == 1 { 255 } else { 0 };
                Part::Pixels(
                    rows.flat_map(|row| (0..across).map(move |x| value(*row, x)))
                        .collect(),
                )
            }
        }
    })
}

fn flags(part: &[u8]) -> Vec<bool> {
    part.iter().map(|value| *value != 0).collect()
}

/// The coverage of a part whose pixels are in or out as `flags` say.
pub(super) fn selected_by(flags: Vec<bool>) -> Vec<u8> {
    let value = |inside| if inside { 255 } else { 0 };
    flags.into_iter().map(value).collect()
}

/// The pixels `of` takes by what two selections of a picture say of them.
pub(super) fn combined(
    a: &Selection,
    b: &Selection,
    of: impl Fn(u8, u8) -> bool + Sync,
) -> Selection {
    let [width, height] = a.size();
    let value = |a, b| if of(a, b) { 255 } else { 0 };
    Selection::made_of(width, height, |rect| {
        let rect = rect.map(i64::from);
        match (a.even_over(rect), b.even_over(rect)) {
            (Some(a), Some(b)) => Part::Even(value(a, b)),
            (Some(a), None) => Part::Pixels(b.part(rect).iter().map(|b| value(a, *b)).collect()),
            (None, Some(b)) => Part::Pixels(a.part(rect).iter().map(|a| value(*a, b)).collect()),
            (None, None) => Part::Pixels(
                (a.part(rect).iter().zip(b.part(rect)))
                    .map(|(a, b)| value(*a, b))
                    .collect(),
            ),
        }
    })
}

/// The pixels of `space` no way leads out of: neither to the picture's
/// edge nor beside a pixel of `out`. `None` once `stop` says so.
pub(super) fn closed_in(
    space: &Selection,
    out: &Selection,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    let size = space.size();
    let tiles = Tiles::new(size);
    let ways = each_index(tiles.columns * tiles.rows, |tile| {
        let rect = tiles.rect(tile);
        let free = space.even_over(rect.map(i64::from));
        if free == Some(0) {
            return Open::None;
        }
        let at_edge = rect[0] == 0 || rect[1] == 0 || rect[2] == size[0] || rect[3] == size[1];
        let wide = space.round(rect, 1);
        if !at_edge && out.even_over(wide.map(i64::from)) == Some(0) {
            return Open::None;
        }
        let (free, out) = (
            space.part(rect.map(i64::from)),
            out.part(wide.map(i64::from)),
        );
        let (across, row) = ((rect[2] - rect[0]) as usize, (wide[2] - wide[0]) as usize);
        Open::of([rect[2] - rect[0], rect[3] - rect[1]], |index| {
            let (x, y) = (index % across, index / across);
            let at = [rect[0] + x as u32, rect[1] + y as u32];
            let middle = (at[1] - wide[1]) as usize * row + (at[0] - wide[0]) as usize;
            free[index] != 0
                && (at[0] == 0
                    || at[1] == 0
                    || at[0] + 1 == size[0]
                    || at[1] + 1 == size[1]
                    || beside(middle, row, out.len()).any(|i| out[i] != 0))
        })
    });
    let todo: Vec<(usize, Enter)> = (ways.into_iter().enumerate())
        .filter(|(_, way)| !matches!(way, Open::None))
        .map(|(tile, way)| (tile, Enter::In(way)))
        .collect();
    let way = Way {
        closed: false,
        stop,
    };
    let open = reach_from(size, todo, way, |rect| selected(space, rect))?;
    Some(combined(space, &open, |space, open| {
        space != 0 && open == 0
    }))
}

/// The open pixels the narrow place around `seed` leads to in the fewest
/// steps. `None` once `stop` says so.
fn out_of_narrows(
    joined: &Selection,
    open: &Selection,
    seed: [u32; 2],
    stop: &dyn Fn() -> bool,
) -> Option<Vec<[u32; 2]>> {
    let mut seen = std::collections::HashSet::from([seed]);
    let mut front = vec![seed];
    let mut met = Vec::new();
    while met.is_empty() && !front.is_empty() {
        if stop() {
            return None;
        }
        let mut next = Vec::new();
        for [x, y] in front {
            for side in [
                [x.wrapping_sub(1), y],
                [x + 1, y],
                [x, y.wrapping_sub(1)],
                [x, y + 1],
            ] {
                if open.value(side[0], side[1]) != 0 {
                    met.push(side);
                } else if joined.value(side[0], side[1]) != 0 && seen.insert(side) {
                    next.push(side);
                }
            }
        }
        front = next;
    }
    Some(met)
}

/// `joined`, the pixels like the one clicked at `seed` and joined to it,
/// without what only gaps at most as wide as twice `gap` join. With
/// `narrow`, the closed corners that are no wider than such a gap stay.
fn without_gaps(
    joined: &Selection,
    seed: [u32; 2],
    gap: u32,
    narrow: bool,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    let size = joined.size();
    let none = || Some(Selection::new(size[0], size[1]));
    // Lines (what is not joined) count as `gap` pixels thicker.
    let open = joined.near(gap, |part, [width, height]| {
        let walls: Vec<bool> = part.iter().map(|value| *value == 0).collect();
        let blocked = dilate(&walls, width, height, gap);
        selected_by(blocked.into_iter().map(|blocked| !blocked).collect())
    });
    // The nearest pixel to the click that is still open.
    let [x, y] = seed;
    let near = joined.round([x, y, x + 1, y + 1], 2 * gap + 2);
    let part = joined.part(near.map(i64::from));
    let walls: Vec<bool> = part.iter().map(|value| *value == 0).collect();
    let across = near[2] - near[0];
    let sides = [across, near[3] - near[1]];
    let blocked: Vec<bool> = (open.part(near.map(i64::from)).iter())
        .map(|value| *value == 0)
        .collect();
    let click = [x - near[0], y - near[1]];
    let (centers, outside) = nearby_centers(&walls, &blocked, sides, click, gap);
    let mut places: Vec<[u32; 2]> = (centers.iter())
        .map(|index| {
            let index = *index as u32;
            [near[0] + index % across, near[1] + index / across]
        })
        .collect();
    if places.is_empty() && narrow && !open.is_empty() {
        places.extend(out_of_narrows(joined, &open, seed, stop)?);
    }
    let Some(&start) = places.first() else {
        // The area can be taken whole only when it is enclosed and
        // completely gone by thicker lines. A small pocket open to the
        // background must not flood the canvas.
        let enclosed = open.is_empty()
            && joined
                .bounds()
                .is_some_and(|[x0, y0, x1, y1]| x0 > 0 && y0 > 0 && x1 < size[0] && y1 < size[1]);
        return if enclosed {
            Some(joined.clone())
        } else {
            none()
        };
    };
    // At a break a small pocket may have vanished under the lines: the
    // background across its opening is not taken.
    let way = Way {
        closed: !outside,
        stop,
    };
    let Some(region) = reach(size, start, way, |rect| selected(&open, rect)) else {
        return if stop() { None } else { none() };
    };
    // Across different regions a choice based on the order of finding
    // them would change on reflecting the art.
    if places.iter().any(|[x, y]| region.value(*x, *y) == 0) {
        return none();
    }
    let mut whole = Selection::made_of(size[0], size[1], |rect| {
        let wide = joined.round(rect, gap + 1);
        let around = wide.map(i64::from);
        if let Some(value) = region.even_over(around) {
            return Part::Even(value);
        }
        let [width, height] = [wide[2] - wide[0], wide[3] - wide[1]];
        let restored = dilate(&flags(&region.part(around)), width, height, gap);
        let joined = joined.part(around);
        let (w, h) = (width as usize, height as usize);
        let whole: Vec<u8> = (0..restored.len())
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let inside = restored[i]
                    || joined[i] != 0
                        && (x > 0 && restored[i - 1]
                            || x + 1 < w && restored[i + 1]
                            || y > 0 && restored[i - w]
                            || y + 1 < h && restored[i + w]);
                if inside { 255 } else { 0 }
            })
            .collect();
        Part::Pixels(cut(&whole, wide, rect))
    });
    if narrow {
        // A way on to another area or to the picture's edge is a gap; what
        // only leads back here is a corner.
        let missing = combined(joined, &whole, |joined, had| joined != 0 && had == 0);
        let corners = closed_in(
            &combined(&missing, &open, |missing, open| missing != 0 && open == 0),
            &combined(&missing, &open, |missing, open| missing != 0 && open != 0),
            stop,
        )?;
        whole.apply(&corners, Op::Add);
        if whole.value(seed[0], seed[1]) == 0 {
            return none();
        }
    }
    Some(whole)
}

/// The area a click at `seed` takes in what `look` shows: the pixels like
/// the one clicked, joined to it or not as `settings` say, without what
/// only a gap in the lines joins, tucked one pixel under the lines it
/// stops at, scaled and softened. `None` once `stop` says so.
#[must_use]
pub fn area(
    look: &Look<'_>,
    seed: [u32; 2],
    settings: &AreaSettings,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    let size = look.size();
    if seed[0] >= size[0] || seed[1] >= size[1] {
        return Some(Selection::new(size[0], size[1]));
    }
    let alike = Alike::new(look.at(seed), settings.tolerance);
    let gap = gap_radius(settings.gap);
    let mut region = if settings.connected_only {
        let way = Way {
            closed: false,
            stop,
        };
        let joined = reach(size, seed, way, |rect| alike.open(look, rect))?;
        if gap == 0 {
            joined
        } else {
            without_gaps(&joined, seed, gap, settings.fill_narrow, stop)?
        }
    } else {
        let tiles = Tiles::new(size);
        let count = tiles.columns * tiles.rows;
        let open = each_index(count, |tile| alike.open(look, tiles.rect(tile)));
        as_selection(size, &open)
    };
    if stop() {
        return None;
    }
    if settings.exact && settings.spread == 0 && settings.antialias == AntiAlias::None {
        return Some(region);
    }
    let far = scale_reach(settings);
    region = Selection::made_of(size[0], size[1], |rect| {
        let wide = region.round(rect, far);
        let around = wide.map(i64::from);
        if let Some(value) = region.even_over(around) {
            return Part::Even(value);
        }
        let inner = [wide[2] - wide[0], wide[3] - wide[1]];
        let part = flags(&region.part(around));
        let pixels = if settings.follows_ink() || settings.stops_at_lines() {
            look.read(wide)
        } else {
            Vec::new()
        };
        let pixels = pixels.as_chunks::<4>().0;
        let hard = scaled(&part, inner, settings, |i| pixels[i]);
        let mut out = softened(hard, inner, settings);
        if settings.stops_at_lines() {
            for ((value, inside), pixel) in out.iter_mut().zip(part).zip(pixels) {
                if !inside && alike.holds(*pixel) {
                    *value = 0;
                }
            }
        }
        Part::Pixels(cut(&out, wide, rect))
    });
    Some(region)
}

/// The area lines close off around `seed`, such as the inside of a drawn
/// balloon: `None` when it reaches the edge of the picture, told as soon
/// as it does. It is not grown under its lines.
#[must_use]
pub fn closed_area(look: &Look<'_>, seed: [u32; 2], tolerance: f32) -> Option<Selection> {
    let size = look.size();
    if seed[0] >= size[0] || seed[1] >= size[1] {
        return None;
    }
    let alike = Alike::new(look.at(seed), tolerance);
    let way = Way {
        closed: true,
        stop: &|| false,
    };
    reach(size, seed, way, |rect| alike.open(look, rect))
}

/// The area around `seed` that lines, pixels at least `threshold` opaque
/// (0 to 1), close off for a brush held to it: a pixel into the lines on
/// its four sides, so the paint meets them without a gap, and then grown
/// by `scaling` pixels or, below 0, drawn back by as many. Empty from a
/// seed on a line.
#[must_use]
pub fn enclosed_by(look: &Look<'_>, seed: [u32; 2], threshold: f32, scaling: i32) -> Selection {
    let size = look.size();
    let open = |pixel: [u8; 4]| f32::from(pixel[3]) / 255.0 < threshold;
    let way = Way {
        closed: false,
        stop: &|| false,
    };
    let inside = (seed[0] < size[0] && seed[1] < size[1]).then_some(seed);
    let area = inside.and_then(|seed| {
        reach(size, seed, way, |rect| match look.even(rect) {
            Some(color) if open(color) => Open::All,
            Some(_) => Open::None,
            None => {
                let pixels = look.read(rect);
                let pixels = pixels.as_chunks::<4>().0;
                Open::of([rect[2] - rect[0], rect[3] - rect[1]], |index| {
                    open(pixels[index])
                })
            }
        })
    });
    let Some(area) = area else {
        return Selection::new(size[0], size[1]);
    };
    let met = area.near(1, |mask, [width, height]| {
        let (w, h) = (width as usize, height as usize);
        let mut out = mask.clone();
        for (at, value) in out.iter_mut().enumerate() {
            let (x, y) = (at % w, at / w);
            if (x > 0 && mask[at - 1] > 0)
                || (x + 1 < w && mask[at + 1] > 0)
                || (y > 0 && mask[at - w] > 0)
                || (y + 1 < h && mask[at + w] > 0)
            {
                *value = 255;
            }
        }
        out
    });
    if scaling == 0 {
        return met;
    }
    met.near(scaling.unsigned_abs(), |mask, [width, height]| {
        let grown = scaling > 0;
        let of_kind: Vec<bool> = mask.iter().map(|value| (*value > 0) == grown).collect();
        let spread = dilate(&of_kind, width, height, scaling.unsigned_abs());
        let byte = |spread: bool| if spread == grown { 255 } else { 0 };
        spread.into_iter().map(byte).collect()
    })
}

#[cfg(test)]
mod tests;
