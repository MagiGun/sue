//! What a fill takes as it is written down: pixel by pixel over the whole
//! picture, for the tests to hold the tiled ones against.

use std::collections::VecDeque;

use super::scale::{beside, scaled, touches};
use super::{AreaSettings, dilate, gap_radius, nearby_centers, softened};

/// The area a click at `seed` takes in `reference` (straight RGBA8 rows of
/// `size`), as one coverage byte a pixel.
pub(super) fn area(
    reference: &[u8],
    size: [u32; 2],
    seed: [u32; 2],
    settings: &AreaSettings,
) -> Vec<u8> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    if seed[0] >= width || seed[1] >= height || reference.len() < count * 4 {
        return vec![0; count];
    }
    let region = if settings.connected_only {
        let joined = joined(reference, size, seed, settings.tolerance);
        match gap_radius(settings.gap) {
            0 => joined,
            gap => close_from_seed(joined, size, seed, gap, settings.fill_narrow),
        }
    } else {
        like_pixels(reference, size, seed, settings.tolerance)
    };
    let pixels = reference.as_chunks::<4>().0;
    let mut out = softened(
        scaled(&region, size, settings, |i| pixels[i]),
        size,
        settings,
    );
    if settings.stops_at_lines() {
        let like = like_pixels(reference, size, seed, settings.tolerance);
        for (i, value) in out.iter_mut().enumerate() {
            if like[i] && !region[i] {
                *value = 0;
            }
        }
    }
    out
}

/// Every pixel of `reference` like the one at `seed`, joined to it or not.
fn like_pixels(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<bool> {
    let premultiplied = |index: usize| {
        let p = &reference[index * 4..index * 4 + 4];
        let alpha = u32::from(p[3]);
        [
            u32::from(p[0]) * alpha / 255,
            u32::from(p[1]) * alpha / 255,
            u32::from(p[2]) * alpha / 255,
            alpha,
        ]
    };
    let target = premultiplied((seed[1] * size[0] + seed[0]) as usize);
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    (0..size[0] as usize * size[1] as usize)
        .map(|index| {
            premultiplied(index)
                .iter()
                .zip(target)
                .all(|(a, b)| a.abs_diff(b) <= limit)
        })
        .collect()
}

/// The pixels joined to `seed` that are like it, not yet grown under the
/// edge.
fn joined(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<bool> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    let mut mask = vec![0_u8; count];
    let premultiplied = |index: usize| {
        let p = &reference[index * 4..index * 4 + 4];
        let alpha = u32::from(p[3]);
        [
            u32::from(p[0]) * alpha / 255,
            u32::from(p[1]) * alpha / 255,
            u32::from(p[2]) * alpha / 255,
            alpha,
        ]
    };
    let target = premultiplied((seed[1] * width + seed[0]) as usize);
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    let same = |index: usize| {
        premultiplied(index)
            .iter()
            .zip(target)
            .all(|(a, b)| a.abs_diff(b) <= limit)
    };
    let mut stack = vec![(seed[0], seed[1])];
    while let Some((x, y)) = stack.pop() {
        let row = (y * width) as usize;
        if mask[row + x as usize] != 0 || !same(row + x as usize) {
            continue;
        }
        let mut left = x;
        while left > 0 && mask[row + left as usize - 1] == 0 && same(row + left as usize - 1) {
            left -= 1;
        }
        let mut right = x;
        while right + 1 < width
            && mask[row + right as usize + 1] == 0
            && same(row + right as usize + 1)
        {
            right += 1;
        }
        for fill in left..=right {
            mask[row + fill as usize] = 255;
            for ny in [y.wrapping_sub(1), y + 1] {
                if ny < height {
                    let below = (ny * width + fill) as usize;
                    if mask[below] == 0 && same(below) {
                        stack.push((fill, ny));
                    }
                }
            }
        }
    }
    mask.into_iter().map(|value| value != 0).collect()
}

/// Take one connected center, then undo the same square thickening.
/// No flood through the original open break is allowed on an edge click.
/// With `narrow`, closed corners thinner than that stay, and a click in
/// one counts for the center it leads to.
fn close_from_seed(
    joined: Vec<bool>,
    size: [u32; 2],
    seed: [u32; 2],
    gap: u32,
    narrow: bool,
) -> Vec<bool> {
    let [width, height] = size;
    let (w, h) = (width as usize, height as usize);
    let walls: Vec<bool> = joined.into_iter().map(|inside| !inside).collect();
    let count = walls.len();
    let blocked = dilate(&walls, width, height, gap);
    let (mut centers, allow_exterior) = nearby_centers(&walls, &blocked, size, seed, gap);
    let click = seed[1] as usize * w + seed[0] as usize;
    if centers.is_empty() && narrow {
        centers.extend(centers_from_corner(click, w, &walls, &blocked));
    }
    let Some(&start) = centers.first() else {
        // The original connected component can be restored whole only
        // when it is enclosed and completely erased by thickening. A
        // small pocket open to the background must not flood the canvas.
        let enclosed = blocked.iter().all(|&v| v)
            && walls[..w].iter().all(|&v| v)
            && walls[w * (h - 1)..].iter().all(|&v| v)
            && walls.chunks_exact(w).all(|row| row[0] && row[w - 1]);
        return walls.into_iter().map(|wall| enclosed && !wall).collect();
    };
    let mut region = vec![false; count];
    let mut queue = VecDeque::from([start]);
    region[start] = true;
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        // At a break a small pocket may have vanished under the lines.
        // Do not take the lone background center across its opening.
        if !allow_exterior && (x == 0 || y == 0 || x + 1 == w || y + 1 == h) {
            return vec![false; count];
        }
        for next in beside(i, w, count) {
            if !blocked[next] && !region[next] {
                region[next] = true;
                queue.push_back(next);
            }
        }
    }
    // Ties within one region are harmless. Across different regions a
    // choice based on traversal order would change on reflecting the art.
    if centers.iter().any(|&i| !region[i]) {
        return vec![false; count];
    }
    let restored = dilate(&region, width, height, gap);
    let mut region: Vec<bool> = (0..count)
        .map(|i| restored[i] || !walls[i] && beside(i, w, count).any(|i| restored[i]))
        .collect();
    if narrow {
        keep_corners(&mut region, &walls, &blocked, size, |_| true);
        if !region[click] {
            region.fill(false);
        }
    }
    region
}

/// The nearest centers a click in a corner leads to.
fn centers_from_corner(click: usize, w: usize, walls: &[bool], blocked: &[bool]) -> Vec<usize> {
    let mut steps = vec![usize::MAX; walls.len()];
    let mut queue = VecDeque::from([click]);
    steps[click] = 0;
    let mut met = Vec::new();
    let mut near = usize::MAX;
    while let Some(i) = queue.pop_front() {
        if steps[i] > near {
            break;
        }
        for next in beside(i, w, walls.len()) {
            if !blocked[next] {
                near = steps[i];
                met.push(next);
            } else if !walls[next] && steps[next] == usize::MAX {
                steps[next] = steps[i] + 1;
                queue.push_back(next);
            }
        }
    }
    met
}

/// Gives `region` the clear pixels it lost that lead nowhere else.
fn keep_corners(
    region: &mut [bool],
    walls: &[bool],
    blocked: &[bool],
    size: [u32; 2],
    inside: impl Fn(usize) -> bool,
) {
    let missing = |i: usize| !walls[i] && !region[i];
    let corners = contained(
        size,
        |i| missing(i) && blocked[i] && inside(i),
        |i| missing(i) && (!blocked[i] || !inside(i)),
    );
    for (keep, corner) in region.iter_mut().zip(corners) {
        *keep |= corner;
    }
}

/// The pixels of `space` no way leads out of.
fn contained(
    [width, height]: [u32; 2],
    space: impl Fn(usize) -> bool,
    out: impl Fn(usize) -> bool,
) -> Vec<bool> {
    let (w, h) = (width as usize, height as usize);
    let mut keep: Vec<bool> = (0..w * h).map(&space).collect();
    let mut queue: VecDeque<usize> = (0..w * h)
        .filter(|&i| {
            let (x, y) = (i % w, i / w);
            let at_edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            space(i) && (at_edge || beside(i, w, w * h).any(&out))
        })
        .collect();
    queue.iter().for_each(|i| keep[*i] = false);
    while let Some(i) = queue.pop_front() {
        for next in beside(i, w, w * h) {
            if keep[next] {
                keep[next] = false;
                queue.push_back(next);
            }
        }
    }
    keep
}

/// Close and fill in the loop `shape`, or Paint unpainted area under it,
/// swept by a `pen`.
pub(super) fn closed_off(
    reference: &[u8],
    size: [u32; 2],
    shape: &[u8],
    settings: &AreaSettings,
    pen: bool,
) -> Vec<u8> {
    let [width, height] = size;
    let (w, count) = (width as usize, width as usize * height as usize);
    let limit = ((settings.tolerance.clamp(0.0, 1.0) * 255.0).round() as u8).min(254);
    let pixels = reference.as_chunks::<4>().0;
    let lines: Vec<bool> = pixels.iter().map(|pixel| pixel[3] > limit).collect();
    let inside = |i: usize| shape[i] >= 128;
    let within = |lines: &[bool]| {
        contained(
            size,
            |i| !lines[i] && inside(i),
            |i| !inside(i) && !(pen && lines[i]),
        )
    };
    let mut region: Vec<bool> = if settings.connected_only {
        within(&lines)
    } else {
        (0..count).map(|i| !lines[i] && inside(i)).collect()
    };
    let gap = gap_radius(settings.gap);
    if settings.connected_only && gap > 0 {
        let thick = dilate(&lines, width, height, gap);
        let restored = dilate(&within(&thick), width, height, gap);
        for (i, keep) in region.iter_mut().enumerate() {
            *keep |= restored[i] && !lines[i] && inside(i);
        }
        if settings.fill_narrow {
            keep_corners(&mut region, &lines, &thick, size, inside);
        }
    }
    let hard = if settings.spread == 0 {
        (0..count)
            .map(|i| region[i] || lines[i] && touches(&region, i, w))
            .collect()
    } else {
        scaled(&region, size, settings, |i| pixels[i])
    };
    let mut out = softened(hard, size, settings);
    for (i, value) in out.iter_mut().enumerate() {
        let kept_out = if settings.connected_only {
            pen && !region[i] && !lines[i]
        } else {
            lines[i]
        };
        *value = if kept_out {
            0
        } else {
            ((u16::from(*value) * u16::from(shape[i]) + 127) / 255) as u8
        };
    }
    out
}
