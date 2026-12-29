//! Fit Text to Balloon: a text layer's words broken into lines that follow
//! the balloon they sit on, centered in it, at the largest size that fits
//! up to the size they have.
//!
//! The breaks are ordinary line breaks in the words, so everything that
//! reads a text layer (typing, the Story Editor, a `.clip` export) sees
//! what the page shows. [`Fitted`] remembers which breaks were put in and
//! the size asked for: the next fit takes the breaks out again first and
//! may grow the words back. Breaks a person typed always stay.

#[cfg(test)]
mod tests;

use sue_core::{Arena, EntityId};
use sue_model::picture::{LayerKind, LayerStyle};
use sue_type::raster::{Justify, caret_slots_runs, measure_runs};
use sue_wm::{AppletContext, Facts};

use super::{Lettering, TEXT, locked, retext};
use crate::composite::FrameView;
use crate::studio::SuePaint;
use crate::tools::Tool;
use crate::{doc, fill, manga};

/// What the last fit did to the words, kept with them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Fitted {
    /// The size asked for.
    pub asked: f32,
    /// The size it fitted at. While the words still have it, the next fit
    /// starts again from the size asked for.
    pub set: f32,
    /// The line breaks put in: where each is (in characters) and the
    /// spaces it took the place of.
    pub wraps: Vec<(usize, String)>,
}

impl Fitted {
    /// `asked,set;at:spaces;...`, the spaces as hexadecimal code points
    /// apart by `.`.
    pub(super) fn encode(&self) -> String {
        let mut out = format!("{},{}", self.asked, self.set);
        for (at, spaces) in &self.wraps {
            let spaces: Vec<String> = spaces
                .chars()
                .map(|ch| format!("{:x}", u32::from(ch)))
                .collect();
            out.push_str(&format!(";{at}:{}", spaces.join(".")));
        }
        out
    }

    pub(super) fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(';');
        let (asked, set) = parts.next()?.split_once(',')?;
        let wraps = parts
            .map(|part| {
                let (at, spaces) = part.split_once(':')?;
                let spaces = spaces
                    .split('.')
                    .filter(|code| !code.is_empty())
                    .map(|code| char::from_u32(u32::from_str_radix(code, 16).ok()?))
                    .collect::<Option<String>>()?;
                Some((at.parse().ok()?, spaces))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            asked: asked.parse().ok()?,
            set: set.parse().ok()?,
            wraps,
        })
    }
}

/// Why words were not fitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// They sit on no balloon and in no area that lines close off.
    NoBalloon,
    /// They do not fit at the smallest size allowed.
    TooSmall,
}

// ----- Where words may break ----------------------------------------------------

/// A place a line may end: before character `at`, the next line starting
/// with `next`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    at: usize,
    next: usize,
    /// A line break that was typed, or the end of the words.
    hard: bool,
}

/// Spaces a line may break at. A no-break space is not one.
fn space(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\n' | '\u{a0}' | '\u{202f}')
}

/// Letters that break anywhere between them, as Japanese and Chinese do.
fn east(ch: char) -> bool {
    matches!(ch,
        '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{323af}')
}

/// Whether the words may break between `a` and `b` where no space parts
/// them: after a hyphen or a dash, and between Japanese characters but for
/// the marks that may not begin or end a line. Never inside a word.
fn parts(a: char, b: char) -> bool {
    const NOT_FIRST: &str = "、。，．・：；？！ー゛゜ヽヾゝゞ々）］｝」』】〉》〕…‥〜～\
        ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ";
    const NOT_LAST: &str = "（［｛「『【〈《〔";
    let dash = |ch| matches!(ch, '-' | '\u{2010}' | '\u{2012}'..='\u{2015}');
    if dash(a) {
        return !dash(b) && b.is_alphanumeric();
    }
    let joined = |ch: char| {
        matches!(ch, '\u{200d}' | '\u{2060}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}'
            | '\u{300}'..='\u{36f}' | '\u{3099}' | '\u{309a}')
    };
    (east(a) || east(b))
        && !joined(a)
        && !joined(b)
        && !NOT_FIRST.contains(b)
        && !NOT_LAST.contains(a)
        && !".,!?;:)]}'\"\u{2019}\u{201d}".contains(b)
        && !"([{\u{2018}\u{201c}".contains(a)
}

/// Every place `words` may break, in order. A reading (ruby) stays whole.
fn cuts(words: &Lettering) -> Vec<Cut> {
    let chars: Vec<char> = words.content.chars().collect();
    let whole = |at: usize| {
        words
            .ruby
            .iter()
            .any(|ruby| ruby.range.start < at && at < ruby.range.end)
    };
    let mut out = Vec::new();
    // Whether the line so far holds a letter: leading spaces do not break.
    let mut begun = false;
    let mut at = 0;
    while at < chars.len() {
        let ch = chars[at];
        if ch == '\n' {
            out.push(Cut {
                at,
                next: at + 1,
                hard: true,
            });
            begun = false;
            at += 1;
            continue;
        }
        if space(ch) {
            let next = (at..chars.len())
                .find(|&next| !space(chars[next]))
                .unwrap_or(chars.len());
            let last = next == chars.len() || chars[next] == '\n';
            if begun && !last && !(at..=next).any(whole) {
                out.push(Cut {
                    at,
                    next,
                    hard: false,
                });
            }
            at = next;
            continue;
        }
        if begun && !space(chars[at - 1]) && parts(chars[at - 1], ch) && !whole(at) {
            out.push(Cut {
                at,
                next: at,
                hard: false,
            });
        }
        begun = true;
        at += 1;
    }
    out.push(Cut {
        at: chars.len(),
        next: chars.len() + 1,
        hard: true,
    });
    out
}

impl Lettering {
    /// Characters `at..at + removed` replaced by `with`, the readings and
    /// the inline styles kept on their words.
    fn splice(&mut self, at: usize, removed: usize, with: &str) {
        let byte = |text: &str, at: usize| {
            text.char_indices()
                .nth(at)
                .map_or(text.len(), |(byte, _)| byte)
        };
        let from = byte(&self.content, at);
        let to = byte(&self.content, at + removed);
        self.content.replace_range(from..to, with);
        self.move_marks(&[from], to - from, with.len());
        self.move_readings(at, at + removed, at + with.chars().count());
    }

    /// The words with the breaks of the last fit taken out again.
    fn unwrapped(&self) -> Self {
        let mut words = self.clone();
        let Some(fitted) = words.fit.take() else {
            return words;
        };
        for (at, spaces) in fitted.wraps.iter().rev() {
            if words.content.chars().nth(*at) == Some('\n') {
                words.splice(*at, 1, spaces);
            }
        }
        words
    }
}

// ----- The sizes of the words -----------------------------------------------------

/// What the words measure, in ems: along a line, and across it.
struct Measure {
    /// Where each character starts along one long line, and the end.
    at: Vec<f32>,
    /// From one line to the next.
    pitch: f32,
    /// Where the ink of a line begins and ends across it, from its near
    /// side (the top; the right of a column, where it is not positive).
    ink: [f32; 2],
    /// How far ink may lean out of either end of a line.
    lean: f32,
    /// The room after each letter that the last one of a line has not.
    tracking: f32,
}

impl Measure {
    /// `words` measured as they are drawn. `None` when nothing shows.
    fn of(words: &Lettering) -> Option<Self> {
        const EM: f32 = 100.0;
        let flat = Lettering {
            content: words.content.replace('\n', " "),
            size: EM,
            at: [0.0; 2],
            center: false,
            justify: Justify::Start,
            path: Vec::new(),
            ..words.clone()
        };
        let runs = flat.runs();
        let along = usize::from(flat.vertical);
        let across = 1 - along;
        let slots = caret_slots_runs(&flat.spec(), &runs);
        if slots.len() != flat.content.chars().count() + 1 {
            return None;
        }
        let ink = measure_runs(&flat.spec(), &runs).bounds?;
        // To the line after one that holds every size the words have.
        let mut pair = flat.clone();
        pair.content.push('\n');
        let two = caret_slots_runs(&pair.spec(), &runs);
        let pitch = (two.last()?.top[across] - two[0].top[across]).abs() / EM;
        let leaning = words.style.italic || runs.iter().any(|(_, run)| run.italic);
        Some(Self {
            at: slots.iter().map(|slot| slot.top[along] / EM).collect(),
            pitch,
            ink: [ink[across] / EM, ink[across + 2] / EM],
            lean: if leaning { 0.1 } else { 0.0 },
            tracking: if flat.vertical { 0.0 } else { flat.tracking },
        })
    }

    /// How long the line of characters `from..to` is.
    fn long(&self, from: usize, to: usize) -> f32 {
        if to <= from {
            return 0.0;
        }
        // The last character of all has no room after it to take away.
        let end = if to + 1 == self.at.len() {
            0.0
        } else {
            self.tracking
        };
        (self.at[to] - self.at[from] - end).max(0.0) + self.lean * 2.0
    }
}

// ----- The inside of a balloon ------------------------------------------------------

/// The inside of a balloon as cells of `cell` pixels, and its middle.
struct Area {
    cell: f32,
    /// Its top left corner, picture pixels.
    at: [f32; 2],
    /// Cells across and down.
    size: [usize; 2],
    inside: Vec<bool>,
    /// Where words center, from its corner.
    middle: [f32; 2],
}

/// Cells along the longer side at most: finer than anyone sees.
const MOST_CELLS: f32 = 512.0;

impl Area {
    /// What `inside` says of the box `[x0, y0, x1, y1]`.
    fn new([x0, y0, x1, y1]: [f32; 4], inside: impl Fn([f32; 2]) -> bool) -> Option<Self> {
        let (wide, tall) = (x1 - x0, y1 - y0);
        if !(wide >= 1.0 && tall >= 1.0) {
            return None;
        }
        let cell = (wide.max(tall) / MOST_CELLS).ceil().max(1.0);
        let size = [wide, tall].map(|length| (length / cell).ceil() as usize);
        let mut cells = Vec::with_capacity(size[0] * size[1]);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let at = |start: f32, index: usize| start + (index as f32 + 0.5) * cell;
                cells.push(inside([at(x0, x), at(y0, y)]));
            }
        }
        let mut area = Self {
            cell,
            at: [x0, y0],
            size,
            inside: cells,
            middle: [0.0; 2],
        };
        area.middle = [area.center(0)?, area.center(1)?];
        Some(area)
    }

    /// Whether cell `i` along axis `axis` of line `line` is inside.
    fn holds(&self, axis: usize, line: usize, i: usize) -> bool {
        let [x, y] = if axis == 0 { [i, line] } else { [line, i] };
        self.inside[y * self.size[0] + x]
    }

    /// The middle along `axis`: half way through the area on most of the
    /// lines that cross it. A tail is narrow, so it does not pull it.
    fn center(&self, axis: usize) -> Option<f32> {
        let mut spans: Vec<(f32, usize)> = (0..self.size[1 - axis])
            .filter_map(|line| {
                let mut best = (0, 0);
                let mut start = None;
                for i in 0..=self.size[axis] {
                    let inside = i < self.size[axis] && self.holds(axis, line, i);
                    match (start, inside) {
                        (None, true) => start = Some(i),
                        (Some(from), false) => {
                            if i - from > best.1 - best.0 {
                                best = (from, i);
                            }
                            start = None;
                        }
                        _ => {}
                    }
                }
                let long = best.1 - best.0;
                (long > 0).then(|| ((best.0 + best.1) as f32 / 2.0 * self.cell, long))
            })
            .collect();
        let most = spans.iter().map(|span| span.1).max()?;
        spans.retain(|span| span.1 * 5 >= most * 2);
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = spans.iter().map(|span| span.1).sum::<usize>() / 2;
        let mut past = 0;
        spans
            .iter()
            .find(|span| {
                past += span.1;
                past > half
            })
            .map(|span| span.0)
    }

    /// For each line across `axis`, how far the area reaches both ways
    /// from its middle, `margin` pixels in from its edge all round.
    fn room(&self, axis: usize, margin: f32) -> Vec<f32> {
        let middle = self.middle[axis];
        let at = ((middle / self.cell) as usize).min(self.size[axis] - 1);
        let lines = self.size[1 - axis];
        let reach: Vec<f32> = (0..lines)
            .map(|line| {
                if !self.holds(axis, line, at) {
                    return 0.0;
                }
                let low = (0..at)
                    .rev()
                    .find(|&i| !self.holds(axis, line, i))
                    .map_or(0, |i| i + 1);
                let high = (at..self.size[axis])
                    .find(|&i| !self.holds(axis, line, i))
                    .unwrap_or(self.size[axis]);
                (middle - low as f32 * self.cell).min(high as f32 * self.cell - middle)
            })
            .collect();
        let steps = (margin / self.cell).ceil() as isize;
        (0..lines as isize)
            .map(|line| {
                (-steps..=steps)
                    .filter_map(|step| {
                        let off = step.unsigned_abs() as f32 * self.cell;
                        let back = margin.mul_add(margin, -(off * off));
                        (back >= 0.0).then(|| {
                            let there = usize::try_from(line + step)
                                .ok()
                                .and_then(|line| reach.get(line))
                                .copied()
                                .unwrap_or(0.0);
                            there - back.sqrt()
                        })
                    })
                    .fold(f32::MAX, f32::min)
                    .max(0.0)
            })
            .collect()
    }
}

/// The least of `room` between `from` and `to` pixels.
fn least(room: &[f32], cell: f32, from: f32, to: f32) -> f32 {
    let first = (from / cell).floor();
    let last = (to / cell).ceil();
    if first < 0.0 || last as usize > room.len() {
        return 0.0;
    }
    room[first as usize..last as usize]
        .iter()
        .copied()
        .fold(f32::MAX, f32::min)
}

// ----- The lines --------------------------------------------------------------------

/// Breaks the words into exactly as many lines as `room` holds (each
/// line's room, in ems), every line as near to `fill` of its room as can
/// be. Returns where each line ends in `cuts` and how uneven they are.
fn wrap(measure: &Measure, cuts: &[Cut], room: &[f32], fill: f32) -> Option<(Vec<usize>, f32)> {
    let count = cuts.len();
    // The cost of ending line after line at each cut, and which cut the
    // line before ended at.
    let mut before: Vec<Option<f32>> = vec![None; count];
    let mut paths: Vec<Vec<usize>> = Vec::with_capacity(room.len());
    for (line, &most) in room.iter().enumerate() {
        let mut now = vec![None; count];
        let mut path = vec![usize::MAX; count];
        let ends = line + 1 == room.len();
        let mut from = |start: usize, first: usize, cost: f32, previous: usize| {
            for (index, cut) in cuts.iter().enumerate().skip(first) {
                let long = measure.long(start, cut.at);
                if long > most {
                    break;
                }
                if (index + 1 == count) == ends {
                    let cost = cost + (long / most.max(1e-3) - fill).powi(2);
                    if now[index].is_none_or(|known| cost < known) {
                        now[index] = Some(cost);
                        path[index] = previous;
                    }
                }
                if cut.hard {
                    break;
                }
            }
        };
        if line == 0 {
            from(0, 0, 0.0, usize::MAX);
        } else {
            for (index, cost) in before.iter().enumerate() {
                if let Some(cost) = cost
                    && index + 1 < count
                {
                    from(cuts[index].next, index + 1, *cost, index);
                }
            }
        }
        before = now;
        paths.push(path);
    }
    let cost = before.last().copied().flatten()?;
    let mut lines = vec![count - 1];
    for path in paths.iter().skip(1).rev() {
        lines.push(path[*lines.last()?]);
    }
    lines.reverse();
    Some((lines, cost / room.len() as f32))
}

/// `words` broken and placed in `area` at `size` pixels, `margin` pixels
/// from its edge: where each line ends, and where the words center.
fn place(
    words: &Lettering,
    measure: &Measure,
    cuts: &[Cut],
    area: &Area,
    size: f32,
    margin: f32,
) -> Option<(Vec<usize>, [f32; 2])> {
    let along = usize::from(words.vertical);
    let across = 1 - along;
    let room = area.room(along, margin);
    let deep = area.size[across] as f32 * area.cell;
    let pitch = measure.pitch * size;
    let ink = (measure.ink[1] - measure.ink[0]) * size;
    let block = |lines: usize| (lines - 1) as f32 * pitch + ink;
    let hard = cuts.iter().filter(|cut| cut.hard).count();
    let long = measure.long(0, measure.at.len() - 1);
    let mut options: Vec<(f32, f32, Vec<f32>)> = (hard..=cuts.len())
        .take_while(|&lines| block(lines) <= deep)
        .map(|lines| {
            let start = area.middle[across] - block(lines) / 2.0;
            let mut rooms: Vec<f32> = (0..lines)
                .map(|line| {
                    // Columns go from the right.
                    let line = if words.vertical {
                        lines - 1 - line
                    } else {
                        line
                    };
                    let from = start + line as f32 * pitch;
                    least(&room, area.cell, from, from + ink) * 2.0 / size
                })
                .collect();
            if words.vertical && words.justify != Justify::Middle {
                // Columns that start or end together share one height.
                let same = rooms.iter().copied().fold(f32::MAX, f32::min);
                rooms.fill(same);
            }
            // Words look right in a balloon when they fill it as much
            // across as down.
            let fill = (long / rooms.iter().sum::<f32>().max(1e-3)).min(1.0);
            let shape = fill - block(lines) / deep;
            (shape * shape, fill, rooms)
        })
        .collect();
    // Words with room to spare on the lines they were typed in stay so.
    let typed = options.first().and_then(|(_, fill, rooms)| {
        let easy: Vec<f32> = rooms.iter().map(|room| room * 0.7).collect();
        wrap(measure, cuts, &easy, *fill)
    });
    options.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (lines, _) = typed.or_else(|| {
        options
            .iter()
            .filter_map(|(shape, fill, rooms)| {
                let (lines, uneven) = wrap(measure, cuts, rooms, *fill)?;
                Some((lines, uneven + shape * 0.3))
            })
            .take(6)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    })?;
    // The words center by their line boxes, the ink inside them.
    let mut at = [area.at[0] + area.middle[0], area.at[1] + area.middle[1]];
    let ink = (measure.ink[0] + measure.ink[1]) * size / 2.0;
    at[across] += if words.vertical {
        -pitch / 2.0 - ink
    } else {
        pitch / 2.0 - ink
    };
    Some((lines, at))
}

/// `words` fitted into `area`: a margin of `margin` ems, no smaller than
/// `smallest` pixels.
fn fitted(words: &Lettering, area: &Area, margin: f32, smallest: f32) -> Option<Lettering> {
    let asked = words
        .fit
        .as_ref()
        .filter(|fit| (fit.set - words.size).abs() < 0.01)
        .map_or(words.size, |fit| fit.asked);
    let mut out = words.unwrapped();
    if !out.vertical {
        out.justify = Justify::Middle;
    }
    let measure = Measure::of(&out)?;
    let cuts = cuts(&out);
    let smallest = smallest.min(asked);
    let mut size = asked;
    let (lines, at) = loop {
        if let Some(found) = place(&out, &measure, &cuts, area, size, margin * size) {
            break found;
        }
        if size <= smallest {
            return None;
        }
        size = ((size * 0.98 * 2.0).floor() / 2.0).max(smallest);
    };
    let mut wraps = Vec::new();
    let mut moved = 0;
    for line in lines {
        let cut = cuts[line];
        if cut.hard {
            continue;
        }
        let spaces: String = out
            .content
            .chars()
            .skip(cut.at + wraps.len() - moved)
            .take(cut.next - cut.at)
            .collect();
        let place = cut.at + wraps.len() - moved;
        out.splice(place, cut.next - cut.at, "\n");
        moved += cut.next - cut.at;
        wraps.push((place, spaces));
    }
    out.size = size;
    out.at = at;
    out.center = true;
    out.fit = Some(Fitted {
        asked,
        set: size,
        wraps,
    });
    Some(out)
}

// ----- Finding the balloon ----------------------------------------------------------

/// How different from the paint under the words a line must be to close
/// an area off, 0 to 1.
const LINE: f32 = 0.25;

/// The balloon at one of `places` (picture pixels, the likeliest first):
/// a balloon made in Sue, else the smallest area that the ink of one
/// layer, or of the whole picture, closes off. Areas too small for one
/// letter of `letter` pixels are specks, not balloons.
fn balloon(
    arena: &Arena,
    picture: EntityId,
    [width, height]: [u32; 2],
    frame: Option<&FrameView>,
    places: &[[f32; 2]],
    letter: f32,
) -> Option<Area> {
    let on = |id: EntityId| {
        arena.get_by_id(id).is_ok_and(|entity| {
            let style = LayerStyle::of(entity);
            style.visible && style.opacity > 0.0
        }) && frame.is_none_or(|frame| !frame.hidden.contains(&id))
    };
    let shown: Vec<doc::LayerInfo> = doc::layers(arena, picture)
        .into_iter()
        .rev()
        .filter(|info| on(info.id) && doc::folders_around(arena, info.id).into_iter().all(&on))
        .collect();
    let page = |[x, y]: [f32; 2]| x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32;
    for &[x, y] in places {
        for info in &shown {
            let [dx, dy] = info.style.offset.map(|offset| offset as f32);
            let shape = arena
                .get_by_id(info.id)
                .ok()
                .filter(|entity| entity.class() == manga::BALLOON)
                .and_then(|entity| entity.property(manga::SHAPES)?.as_str())
                .map(manga::decode_shapes)
                .unwrap_or_default()
                .into_iter()
                .rev()
                .find(|shape| shape.balloon().is_some() && shape.contains([x - dx, y - dy]));
            if let Some([x0, y0, x1, y1]) = shape.as_ref().and_then(manga::Shape::balloon)
                && let Some(shape) = shape
            {
                return Area::new([x0 + dx, y0 + dy, x1 + dx, y1 + dy], |[x, y]| {
                    page([x, y]) && shape.contains([x - dx, y - dy])
                });
            }
        }
    }
    let size = [width, height];
    let closed = |pixels: &[u8], [x, y]: [f32; 2]| {
        let mask = fill::flood_closed(pixels, size, [x as u32, y as u32], LINE)?;
        let mut found = [u32::MAX, u32::MAX, 0, 0];
        for (index, _) in mask.iter().enumerate().filter(|(_, inside)| **inside > 0) {
            let (x, y) = (index as u32 % width, index as u32 / width);
            found = [
                found[0].min(x),
                found[1].min(y),
                found[2].max(x + 1),
                found[3].max(y + 1),
            ];
        }
        let found = found.map(|value| value as f32);
        (found[2] - found[0] >= letter && found[3] - found[1] >= letter).then(|| {
            Area::new(found, |[x, y]| {
                page([x, y]) && mask[y as usize * width as usize + x as usize] > 0
            })
        })?
    };
    let mut best: Option<(f32, Area)> = None;
    for &place in places.iter().filter(|place| page(**place)) {
        let found = shown
            .iter()
            .filter(|info| info.kind != LayerKind::Paper)
            .filter(|info| {
                arena
                    .get_by_id(info.id)
                    .is_ok_and(|entity| entity.class() != TEXT)
            })
            .find_map(|info| {
                let raster = doc::raster(arena, info.id)?;
                if info.style.offset == [0, 0]
                    && [raster.width(), raster.height()] == size
                    && raster.format() == sue_core::PixelFormat::Rgba8
                {
                    return closed(raster.bytes()?, place);
                }
                let pixels = fill::reference(
                    arena,
                    picture,
                    size,
                    Some(info.id),
                    &[],
                    fill::Refer::Editing,
                    fill::Exclude::default(),
                )?;
                closed(&pixels, place)
            })
            .or_else(|| {
                let whole = fill::reference_in(
                    arena,
                    picture,
                    size,
                    None,
                    &[],
                    fill::Refer::All,
                    fill::Exclude {
                        drafts: true,
                        text: true,
                        ..fill::Exclude::default()
                    },
                    frame,
                )?;
                closed(&whole, place)
            });
        if let Some(area) = found {
            let covered =
                area.inside.iter().filter(|inside| **inside).count() as f32 * area.cell.powi(2);
            if best.as_ref().is_none_or(|(known, _)| covered < *known) {
                best = Some((covered, area));
            }
        }
    }
    best.map(|(_, area)| area)
}

/// The words of text layer `layer` fitted to the balloon they sit on.
fn fit_layer(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    layer: EntityId,
    frame: Option<&FrameView>,
    [margin, smallest]: [f32; 2],
) -> Result<Lettering, Unfit> {
    let entity = arena.get_by_id(layer).map_err(|_| Unfit::NoBalloon)?;
    let words = Lettering::of(entity).ok_or(Unfit::NoBalloon)?;
    // The words are drawn on their layer, which may itself have moved.
    let [dx, dy] = LayerStyle::of(entity).offset.map(|offset| offset as f32);
    let on_page = |[x, y]: [f32; 2]| [x + dx, y + dy];
    let mut places = Vec::new();
    if let Some([x0, y0, x1, y1]) = measure_runs(&words.spec(), &words.runs()).bounds {
        places.push(on_page([(x0 + x1) / 2.0, (y0 + y1) / 2.0]));
    }
    places.push(on_page(words.at));
    let mut area =
        balloon(arena, picture, size, frame, &places, smallest).ok_or(Unfit::NoBalloon)?;
    area.at = [area.at[0] - dx, area.at[1] - dy];
    fitted(&words, &area, margin, smallest).ok_or(Unfit::TooSmall)
}

impl SuePaint {
    /// The text layers Fit Text to Balloon would fit: the current one and
    /// those picked with it, but for locked ones and words on a curve.
    fn fittable(&self, arena: &Arena) -> Vec<EntityId> {
        self.picked_layers(arena)
            .into_iter()
            .filter(|layer| {
                !locked(arena, *layer)
                    && arena
                        .get_by_id(*layer)
                        .ok()
                        .and_then(Lettering::of)
                        .is_some_and(|words| {
                            words.path.is_empty() && !words.content.trim().is_empty()
                        })
            })
            .collect()
    }

    /// Whether Fit Text to Balloon can work now.
    pub(crate) fn can_fit_text(&self, facts: &Facts<'_>) -> bool {
        match &self.typing {
            Some(typing) => {
                typing.lettering.path.is_empty() && !typing.lettering.content.trim().is_empty()
            }
            None => !self.fittable(facts.arena).is_empty(),
        }
    }

    /// Fit Text to Balloon: the words being typed or the picked text
    /// layers, each broken, centered and sized for the balloon it sits
    /// on, as one undo step.
    pub(crate) fn fit_text(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_typing(cx);
        let arena = &cx.world.arena;
        let Some((picture, size)) = self
            .picture()
            .and_then(|id| Some((id, sue_model::picture::size(arena.get_by_id(id).ok()?)?)))
        else {
            return;
        };
        let frame = self.frame_view(arena);
        let settings = self.toolbox.of(Tool::Text).text_fit;
        let label = tr!("fit-text-to-balloon");
        let mut edit = doc::Edit::new(label);
        let mut changed = false;
        let mut problem = None;
        for layer in self.fittable(arena) {
            match fit_layer(arena, picture, size, layer, frame.as_ref(), settings) {
                Ok(words) => {
                    let same = arena.get_by_id(layer).ok().and_then(Lettering::of).as_ref()
                        == Some(&words);
                    if !same && let Some(step) = retext(arena, layer, &words, size[0], size[1]) {
                        edit = edit.then(step);
                        changed = true;
                    }
                }
                Err(why) => problem = Some(why),
            }
        }
        if changed {
            Self::apply(cx, edit);
        }
        match problem {
            Some(Unfit::NoBalloon) => cx.fail(tr!("fit-text-no-balloon")),
            Some(Unfit::TooSmall) => cx.fail(tr!(
                "fit-text-too-small",
                size = format!("{}", settings[1].round())
            )),
            None => {}
        }
    }
}
