//! What lines close off, found tile by tile: inside a loop drawn round it
//! (Close and fill), or under a pen swept over it (Paint unpainted area).

use super::flood::{closed_in, combined, selected_by};
use super::look::Look;
use super::scale::{reach, scaled, touches};
use super::{AreaSettings, dilate, gap_radius, softened};
use crate::select::{Op, Part, SIDE, Selection, cut};

/// More than an area and its edge can reach past what closes it off.
const RIM: u32 = 4;

/// How much of a pixel the loop or the pen has to cover to count.
const HALF: u8 = 128;

fn wide(rect: [u32; 4]) -> [i64; 4] {
    rect.map(i64::from)
}

fn size_of([x0, y0, x1, y1]: [u32; 4]) -> [u32; 2] {
    [x1 - x0, y1 - y0]
}

/// Whether a pixel is ink for a fill that starts on transparency: as
/// there, the tolerance says how faint a line can be.
fn is_ink(settings: &AreaSettings) -> impl Fn([u8; 4]) -> bool + Sync {
    let limit = ((settings.tolerance.clamp(0.0, 1.0) * 255.0).round() as u8).min(254);
    move |pixel| pixel[3] > limit
}

/// The ink of `look` at most `far` pixels round `shape`.
fn ink_near(look: &Look<'_>, shape: &Selection, settings: &AreaSettings, far: u32) -> Selection {
    let ink = is_ink(settings);
    let [width, height] = shape.size();
    Selection::made_of(width, height, |rect| {
        if shape.even_over(wide(shape.round(rect, far))) == Some(0) {
            return Part::Even(0);
        }
        let value = |ink| if ink { 255 } else { 0 };
        if let Some(color) = look.even(rect) {
            return Part::Even(value(ink(color)));
        }
        let pixels = look.read(rect);
        let pixels = pixels.as_chunks::<4>().0;
        Part::Pixels(pixels.iter().map(|pixel| value(ink(*pixel))).collect())
    })
}

/// Close and fill with the tool's settings in the area `lasso` goes
/// round: with connected pixels only, each clear area ink closes off from
/// the loop; otherwise the open ones in it too. `None` once `stop` says
/// so.
#[must_use]
pub fn enclosed_area(
    look: &Look<'_>,
    lasso: &Selection,
    settings: &AreaSettings,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    closed_off(look, lasso, settings, false, stop)
}

/// Paint unpainted area: the clear spots a pen `stroke` covers whole, up
/// to the ink round them; not connected, the open ground under it too.
/// `None` once `stop` says so.
#[must_use]
pub fn unpainted_area(
    look: &Look<'_>,
    stroke: &Selection,
    settings: &AreaSettings,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    closed_off(look, stroke, settings, true, stop)
}

/// [`enclosed_area`] in `shape`. At the edge of a loop an area is open. A
/// `pen` that covers a spot need not cover the ink round it as well, so
/// ink there closes it off.
fn closed_off(
    look: &Look<'_>,
    shape: &Selection,
    settings: &AreaSettings,
    pen: bool,
    stop: &dyn Fn() -> bool,
) -> Option<Selection> {
    let [width, height] = shape.size();
    if shape.is_empty() {
        return Some(Selection::new(width, height));
    }
    let gap = gap_radius(settings.gap);
    let lines = ink_near(look, shape, settings, gap + reach(settings) + RIM);
    let clear =
        |lines: &Selection| combined(shape, lines, |shape, line| shape >= HALF && line == 0);
    let within = |lines: &Selection| {
        let way_out = combined(shape, lines, |shape, line| {
            shape < HALF && !(pen && line != 0)
        });
        closed_in(&clear(lines), &way_out, stop)
    };
    let mut region = if settings.connected_only {
        within(&lines)?
    } else {
        clear(&lines)
    };
    if settings.connected_only && gap > 0 {
        // The islands stay too: closing wide gaps swallows small details
        // such as a pupil.
        let thick = lines.near(gap, |part, [width, height]| {
            let lines: Vec<bool> = part.iter().map(|value| *value != 0).collect();
            selected_by(dilate(&lines, width, height, gap))
        });
        let sealed = within(&thick)?;
        let restored = sealed.near(gap, |part, [width, height]| {
            let sealed: Vec<bool> = part.iter().map(|value| *value != 0).collect();
            selected_by(dilate(&sealed, width, height, gap))
        });
        let open = clear(&lines);
        region.apply(
            &combined(&restored, &open, |near, open| near != 0 && open != 0),
            Op::Add,
        );
        if settings.fill_narrow {
            let missing = combined(&lines, &region, |line, had| line == 0 && had == 0);
            let narrow = combined(&thick, shape, |thick, shape| thick != 0 && shape >= HALF);
            let tips = closed_in(
                &combined(&missing, &narrow, |missing, narrow| {
                    missing != 0 && narrow != 0
                }),
                &combined(&missing, &narrow, |missing, narrow| {
                    missing != 0 && narrow == 0
                }),
                stop,
            )?;
            region.apply(&tips, Op::Add);
        }
    }
    let far = reach(settings);
    Some(Selection::made_of(width, height, |rect| {
        let around = region.round(rect, far);
        match region.even_over(wide(around)) {
            Some(0) => return Part::Even(0),
            Some(_) => {
                return match shape.even_over(wide(rect)) {
                    Some(value) => Part::Even(value),
                    None => Part::Pixels(shape.part(wide(rect))),
                };
            }
            None => {}
        }
        let size = size_of(around);
        let taken: Vec<bool> = (region.part(wide(around)).iter())
            .map(|value| *value != 0)
            .collect();
        let line: Vec<bool> = (lines.part(wide(around)).iter())
            .map(|value| *value != 0)
            .collect();
        let hard = if settings.spread == 0 {
            // A pixel under the ink, and only there.
            let w = size[0] as usize;
            (0..taken.len())
                .map(|i| taken[i] || line[i] && touches(&taken, i, w))
                .collect()
        } else if settings.follows_ink() {
            let pixels = look.read(around);
            let pixels = pixels.as_chunks::<4>().0;
            scaled(&taken, size, settings, |i| pixels[i])
        } else {
            scaled(&taken, size, settings, |_| [0; 4])
        };
        let mut out = softened(hard, size, settings);
        for ((i, value), shape) in out.iter_mut().enumerate().zip(shape.part(wide(around))) {
            // Open ground on both sides of a line fills beside it, and a
            // pen goes under ink but not through it into what is open
            // behind a hairline.
            let kept_out = if settings.connected_only {
                pen && !taken[i] && !line[i]
            } else {
                line[i]
            };
            *value = if kept_out {
                0
            } else {
                ((u16::from(*value) * u16::from(shape) + 127) / 255) as u8
            };
        }
        Part::Pixels(cut(&out, around, rect))
    }))
}

/// What a round pen `diameter` pixels wide covers of a picture of `size`
/// along `points`, a tap included.
#[must_use]
pub fn swept(size: [u32; 2], points: &[[f32; 2]], diameter: f32) -> Selection {
    let [width, height] = size;
    let radius = (diameter * 0.5).max(0.5);
    let points: Vec<[f32; 2]> = (points.iter())
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .map(|point| {
            if radius < 1.0 {
                // The smallest pen takes the pixel it is on, even at the
                // very corner of one.
                point.map(|value| value.floor() + 0.5)
            } else {
                *point
            }
        })
        .collect();
    if points.is_empty() || !radius.is_finite() {
        return Selection::new(width, height);
    }
    // Each stretch of the path by the rows of tiles the pen covers on it,
    // with its first and last column: a long path in a large picture is
    // looked at only where it goes.
    type Stretch = ([f32; 2], [f32; 2], f32, f32);
    let mut rows: Vec<Vec<Stretch>> = vec![Vec::new(); height.div_ceil(SIDE) as usize];
    let row_at = |y: f32| (y.max(0.0) as u32 / SIDE) as usize;
    for (index, b) in points.iter().enumerate() {
        let a = points[index.saturating_sub(1)];
        let low = |i: usize| a[i].min(b[i]) - radius - 1.0;
        let high = |i: usize| a[i].max(b[i]) + radius + 1.0;
        if high(1) >= 0.0 && row_at(low(1)) < rows.len() {
            let last = row_at(high(1)).min(rows.len() - 1);
            for row in &mut rows[row_at(low(1))..=last] {
                row.push((a, *b, low(0), high(0)));
            }
        }
    }
    Selection::made_of(width, height, |rect| {
        let (x0, x1) = (rect[0] as f32, rect[2] as f32);
        let across = (rect[2] - rect[0]) as usize;
        let mut out = vec![0; across * (rect[3] - rect[1]) as usize];
        let mut met = false;
        for (a, b, left, right) in &rows[(rect[1] / SIDE) as usize] {
            if *left > x1 || *right < x0 {
                continue;
            }
            met = true;
            let mut all = true;
            for (y, row) in (rect[1]..).zip(out.chunks_exact_mut(across)) {
                let span = sue_brush::raster::segment_span(*a, *b, radius, y as f32 + 0.5);
                // The pixels whose middle it covers.
                let (first, last) = span.map_or((0, 0), |(low, high)| {
                    let first = (low - 0.5).ceil().clamp(x0, x1) as u32 - rect[0];
                    let last = (high + 0.5).floor().clamp(x0, x1) as u32 - rect[0];
                    (first as usize, last as usize)
                });
                if first < last {
                    row[first..last].fill(255);
                }
                all &= first == 0 && last == across;
            }
            if all {
                return Part::Even(255);
            }
        }
        if met {
            Part::Pixels(out)
        } else {
            Part::Even(0)
        }
    })
}

#[cfg(test)]
mod tests;
