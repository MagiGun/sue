//! Area scaling: an area grown under the lines it stops at, or drawn back
//! from them.

use std::collections::VecDeque;

use super::{AreaSettings, ScalingMode, dilate, softens};

/// The most pixels of a speck the climb to the darkest pixel takes along.
const SPECK: usize = 4;

/// How far round a pixel [`scaled`] and the softening after it look, in
/// pixels.
pub(super) fn reach(settings: &AreaSettings) -> u32 {
    // To the darkest pixel, one more tells whether a pixel is a crest, and
    // a speck the climb leaves is seen whole.
    let speck = if settings.follows_ink() {
        SPECK as u32
    } else {
        0
    };
    2 + settings.spread.unsigned_abs() + softens(settings.antialias) + speck
}

/// The pixels on the sides of `i`, of `count` in rows of `w`.
pub(super) fn beside(i: usize, w: usize, count: usize) -> impl Iterator<Item = usize> {
    let x = i % w;
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then_some(i + 1),
        (i >= w).then(|| i - w),
        (i + w < count).then_some(i + w),
    ]
    .into_iter()
    .flatten()
}

/// The pixels at the corners of `i`, of `count` in rows of `w`, each with
/// the two between them.
fn corners(i: usize, w: usize, count: usize) -> impl Iterator<Item = ([usize; 2], usize)> {
    let (x, up, down) = (i % w, i >= w, i + w < count);
    let (left, right) = (x > 0, x + 1 < w);
    [
        (up && left).then(|| ([i - w, i - 1], i - w - 1)),
        (up && right).then(|| ([i - w, i + 1], i - w + 1)),
        (down && left).then(|| ([i + w, i - 1], i + w - 1)),
        (down && right).then(|| ([i + w, i + 1], i + w + 1)),
    ]
    .into_iter()
    .flatten()
}

/// Whether any of the eight pixels round `i` is in `mask`, rows of `w`.
pub(super) fn touches(mask: &[bool], i: usize, w: usize) -> bool {
    beside(i, w, mask.len()).any(|i| mask[i]) || corners(i, w, mask.len()).any(|(_, i)| mask[i])
}

/// `mask` grown by `radius` pixels, a disc at a time.
fn dilate_round(mask: &[bool], [width, height]: [u32; 2], radius: u32) -> Vec<bool> {
    // The same distances as Expand Selected Area.
    let alpha = |x: i64, y: i64| {
        let inside = x >= 0 && y >= 0 && x < i64::from(width) && y < i64::from(height);
        if inside && mask[y as usize * width as usize + x as usize] {
            1.0
        } else {
            0.0
        }
    };
    let edge = crate::effects::Edge::build(alpha, [0, 0, width, height], radius as f32);
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| edge.at(x, y) >= 0.5)
        .collect()
}

/// `region` tucked one pixel under the lines it stops at (not at all for
/// an exact one), then grown or shrunk as Area scaling says. `pixel`
/// gives what lies there.
pub(super) fn scaled(
    region: &[bool],
    size: [u32; 2],
    settings: &AreaSettings,
    pixel: impl Fn(usize) -> [u8; 4],
) -> Vec<bool> {
    let [width, height] = size;
    let tuck = u32::from(!settings.exact);
    let by = settings.spread.unsigned_abs();
    if settings.follows_ink() {
        return to_darkest(
            region,
            width as usize,
            by + tuck,
            settings.spares_crest,
            pixel,
        );
    }
    let grow = |mask: &[bool], radius: u32| {
        if settings.scaling == ScalingMode::Round && by > 0 {
            dilate_round(mask, size, radius)
        } else {
            dilate(mask, width, height, radius)
        }
    };
    if settings.spread >= 0 {
        return grow(region, by + tuck);
    }
    let outside: Vec<bool> = (dilate(region, width, height, tuck).iter())
        .map(|inside| !inside)
        .collect();
    grow(&outside, by).iter().map(|out| !out).collect()
}

/// `region` followed up the ink round it for at most `radius` pixels: on
/// transparency as the ink gets denser, on a painted ground as it gets
/// darker. It stops on the darkest pixel, or, where that has to be seen
/// (`spare`), on the one before it. A flat opening, as a gap closed by
/// Close gap is, leads it nowhere.
fn to_darkest(
    region: &[bool],
    width: usize,
    radius: u32,
    spare: bool,
    pixel: impl Fn(usize) -> [u8; 4],
) -> Vec<bool> {
    let strength = |i| {
        let [r, g, b, a] = pixel(i);
        let light = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
        (a, if a == 0 { 0 } else { 255_000 - light })
    };
    let count = region.len();
    let mut out = region.to_vec();
    let mut front = VecDeque::new();
    let climb = |i: usize, out: &mut [bool], front: &mut VecDeque<usize>| {
        let from = strength(i);
        let mut step = |next: usize, out: &mut [bool]| {
            let there = strength(next);
            let goes_on = || beside(next, width, count).any(|i| strength(i) > there);
            if !out[next] && there > from && (!spare || goes_on()) {
                out[next] = true;
                front.push_back(next);
            }
        };
        for next in beside(i, width, count) {
            step(next, out);
        }
        // To a corner only past a pixel no darker than it: between two that
        // are, it would come out on the other side of a line.
        for (across, next) in corners(i, width, count) {
            let there = strength(next);
            if across.into_iter().any(|i| strength(i) <= there) {
                step(next, out);
            }
        }
    };
    if radius > 0 {
        for i in (0..count).filter(|i| region[*i]) {
            climb(i, &mut out, &mut front);
        }
    }
    for _ in 1..radius {
        for _ in 0..front.len() {
            if let Some(i) = front.pop_front() {
                climb(i, &mut out, &mut front);
            }
        }
    }
    take_specks(&mut out, width, strength);
    out
}

/// Where the climb comes from two sides it can leave a speck between
/// them: takes those of at most [`SPECK`] pixels with the area all round
/// them, unless one is darker than all it touches, a dot of ink.
fn take_specks(mask: &mut [bool], width: usize, strength: impl Fn(usize) -> (u8, u32)) {
    let count = mask.len();
    let mut speck = Vec::new();
    for start in 0..count {
        // By its first pixel, which has the area above and before it.
        let edge = start < width || start.is_multiple_of(width);
        if mask[start] || edge || !mask[start - 1] || !mask[start - width] {
            continue;
        }
        speck.clear();
        speck.push(start);
        let mut next = 0;
        let mut round = (0, 0);
        while next < speck.len() && speck.len() <= SPECK {
            let i = speck[next];
            next += 1;
            let sides = beside(i, width, count);
            let before = speck.len();
            for side in sides {
                if mask[side] {
                    round = round.max(strength(side));
                } else if !speck.contains(&side) {
                    speck.push(side);
                }
            }
            let (x, last_row) = (i % width, i + width >= count);
            if x == 0 || x + 1 == width || i < width || last_row || before > SPECK {
                speck.resize(SPECK + 1, start);
            }
        }
        if speck.len() <= SPECK && speck.iter().all(|i| strength(*i) <= round) {
            for i in &speck {
                mask[*i] = true;
            }
        }
    }
}
