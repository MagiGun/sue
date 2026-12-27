//! Edit, Colorize with a hint image: the areas the line art closes are
//! filled from the colors of a hint layer's strokes, here on the device
//! with no model and nothing sent anywhere.
//!
//! By default each pixel takes the color of the hint stroke it can reach most
//! cheaply, where crossing a line costs much more than a step through an
//! open area: a stroke inside an area fills that area, and an area with
//! no stroke of its own takes the nearest one through the gaps of its
//! lines. The result is softened by the blur strength, and lies under
//! the line art. For separate flats, [`isolated_flats`] leaves the
//! exterior, the ink and unmarked regions transparent.
//!
//! Colorize everything without hints (Clip Studio Paint's "Colorize
//! all", which needs a trained model) is not built (Q5 of the v0.0.8
//! plan).

/// What a step into a pixel costs: 1 in the open, and this much more on
/// a line of full ink.
const LINE_COST: f32 = 400.0;

/// The most one step costs: a step onto a line of full ink.
const MAX_STEP: u32 = 1 + LINE_COST as u32;

/// How much of a line a pixel of `line` (straight RGBA) is, 0 to 1: dark
/// and opaque is a line, light or clear is not.
fn ink(line: [u8; 4]) -> f32 {
    let alpha = f32::from(line[3]) / 255.0;
    let light =
        (0.299 * f32::from(line[0]) + 0.587 * f32::from(line[1]) + 0.114 * f32::from(line[2]))
            / 255.0;
    (alpha * (1.0 - light) * 1.6).clamp(0.0, 1.0)
}

/// Both fills keep pixel indices in four bytes, including on the web.
fn pixel_count(lines: &[u8], hints: &[u8], width: u32, height: u32) -> Option<usize> {
    let count = width.checked_mul(height)? as usize;
    let bytes = count.checked_mul(4)?;
    (count > 0 && bytes <= lines.len() && bytes <= hints.len()).then_some(count)
}

fn neighbours(i: usize, w: usize, count: usize) -> [Option<usize>; 4] {
    let x = i % w;
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then(|| i + 1),
        (i >= w).then(|| i - w),
        (i + w < count).then(|| i + w),
    ]
}

/// Fills only marked, closed regions of transparent line art. Inputs
/// and output are straight RGBA. Any ink alpha closes a boundary,
/// including pale or colored lines. Four-connected clear pixels that
/// reach the canvas edge are exterior, even if a hint strays there.
///
/// One flat per region. The most opaque hint supplies both color and
/// alpha, so a soft stroke's faint fringe does not dilute its center.
/// Ties go to the first pixel in reading order. Returns `None` if the
/// inputs are invalid or no enclosed region contains a visible hint.
#[must_use]
pub fn isolated_flats(lines: &[u8], hints: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let count = pixel_count(lines, hints, width, height)?;
    let w = width as usize;
    let lines = lines.as_chunks::<4>().0;
    let hints = hints.as_chunks::<4>().0;
    let mut out = vec![0_u8; count * 4];
    let pixels = out.as_chunks_mut::<4>().0;
    let mut seen = vec![false; count];
    let mut region = Vec::new();
    let mut filled = false;
    // Start at strokes only. A region doubles as its own flood queue
    // while we find its strongest mark and check for an open boundary.
    for seed in 0..count {
        if hints[seed][3] == 0 || seen[seed] || lines[seed][3] != 0 {
            continue;
        }
        region.clear();
        region.push(seed as u32);
        seen[seed] = true;
        let mut best = seed;
        let mut closed = true;
        let mut at = 0;
        while at < region.len() {
            let i = region[at] as usize;
            at += 1;
            if hints[i][3] > hints[best][3] || (hints[i][3] == hints[best][3] && i < best) {
                best = i;
            }
            for next in neighbours(i, w, count) {
                let Some(next) = next else {
                    closed = false;
                    continue;
                };
                if !seen[next] && lines[next][3] == 0 {
                    seen[next] = true;
                    region.push(next as u32);
                }
            }
        }
        if closed {
            filled = true;
            for &i in &region {
                pixels[i as usize] = hints[best];
            }
        }
    }
    if !filled {
        return None;
    }
    // Underpaint the soft fringe on the inside of an ink line. Never
    // cross a ridge or copy another fringe, even around a tight corner.
    // A faint one-pixel line is still a boundary in its own right.
    for i in w..count.saturating_sub(w) {
        let a = lines[i][3];
        if a == 0 || a == 255 || i % w == 0 || i % w + 1 == w {
            continue;
        }
        let mut best = a;
        for step in [1, w, w - 1, w + 1] {
            for (from, to) in [(i - step, i + step), (i + step, i - step)] {
                if lines[from][3] == 0 && pixels[from][3] > 0 && lines[to][3] > best {
                    pixels[i] = pixels[from];
                    best = lines[to][3];
                }
            }
        }
    }
    Some(out)
}

/// Colors `lines` (the line art, straight RGBA, `width` by `height`)
/// from the strokes of `hints` (the same size): an opaque picture of
/// flat colors, softened by `blur` pixels. `None` when the hint layer
/// has no stroke.
#[must_use]
pub fn colorize(lines: &[u8], hints: &[u8], width: u32, height: u32, blur: f32) -> Option<Vec<u8>> {
    let w = width as usize;
    let count = pixel_count(lines, hints, width, height)?;
    let step: Vec<u32> = lines
        .as_chunks::<4>()
        .0
        .iter()
        .take(count)
        .map(|pixel| ((1.0 + ink(*pixel) * LINE_COST).round() as u32).clamp(1, MAX_STEP))
        .collect();
    let mut cost = vec![u32::MAX; count];
    let mut color = vec![[0_u8; 3]; count];
    // Every step costs 1 to MAX_STEP, so the cheapest pixel left is
    // always within MAX_STEP of the last one: a ring of buckets, one per
    // cost (Dial's way), finds it without sorting, in four bytes a
    // waiting pixel, which keeps a large canvas quick and small.
    let ring = MAX_STEP as usize + 1;
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); ring];
    let mut waiting = 0_usize;
    for (index, pixel) in hints.as_chunks::<4>().0.iter().take(count).enumerate() {
        if pixel[3] >= 128 {
            cost[index] = 0;
            color[index] = [pixel[0], pixel[1], pixel[2]];
            buckets[0].push(index as u32);
            waiting += 1;
        }
    }
    if waiting == 0 {
        return None;
    }
    let mut spent = 0_u32;
    while waiting > 0 {
        let Some(index) = buckets[spent as usize % ring].pop() else {
            spent += 1;
            continue;
        };
        waiting -= 1;
        let index = index as usize;
        if cost[index] != spent {
            // Reached more cheaply since it was put here.
            continue;
        }
        for next in neighbours(index, w, count).into_iter().flatten() {
            let reach = spent + step[next];
            if reach < cost[next] {
                cost[next] = reach;
                color[next] = color[index];
                buckets[reach as usize % ring].push(next as u32);
                waiting += 1;
            }
        }
    }
    let mut out: Vec<u8> = color
        .iter()
        .flat_map(|[r, g, b]| [*r, *g, *b, 255])
        .collect();
    if blur > 0.05 {
        crate::filters::blur_pixels(&mut out, width, height, blur);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three windows with shared walls, a missed hint on the frame,
    /// one outside, and a fully transparent mark in the middle window.
    fn windows() -> (Vec<u8>, Vec<u8>) {
        let mut lines = vec![0; 15 * 7 * 4];
        let mut hints = lines.clone();
        let ink = lines.as_chunks_mut::<4>().0;
        for y in 1..=5 {
            for x in 1..=13 {
                if y == 1 || y == 5 || matches!(x, 1 | 5 | 9 | 13) {
                    ink[y * 15 + x] = [255, 255, 255, 1];
                }
            }
        }
        let marks = hints.as_chunks_mut::<4>().0;
        marks[0] = [40, 40, 40, 255];
        marks[15 + 3] = [0, 0, 0, 255];
        marks[2 * 15 + 2] = [100, 50, 25, 2];
        marks[2 * 15 + 4] = [222, 40, 30, 80];
        marks[3 * 15 + 2] = [100, 60, 30, 80];
        marks[3 * 15 + 7] = [255, 10, 50, 0];
        marks[3 * 15 + 11] = [25, 35, 230, 255];
        (lines, hints)
    }

    #[test]
    fn isolated_flats_preserve_alpha_and_leave_ink_exterior_and_unmarked_areas_clear() {
        let (lines, hints) = windows();
        let flats = isolated_flats(&lines, &hints, 15, 7).unwrap();
        for (i, pixel) in flats.as_chunks::<4>().0.iter().enumerate() {
            let expected = match (i % 15, i / 15) {
                (2..=4, 2..=4) => [222, 40, 30, 80],
                (10..=12, 2..=4) => [25, 35, 230, 255],
                _ => [0; 4],
            };
            assert_eq!(*pixel, expected, "pixel {i}");
        }
    }

    #[test]
    fn isolated_flats_cover_inner_antialiasing_without_leaking_to_the_other_side() {
        let mut lines = vec![0; 9 * 9 * 4];
        let mut hints = lines.clone();
        for y in 0..9_usize {
            for x in 0..9_usize {
                let d = x.abs_diff(4).max(y.abs_diff(4));
                lines[4 * (9 * y + x) + 3] = match d {
                    3 => 255,
                    2 | 4 => 64,
                    _ => 0,
                };
            }
        }
        let mark = [213, 73, 11, 175];
        hints.as_chunks_mut::<4>().0[4 * 9 + 4] = mark;
        let result = isolated_flats(&lines, &hints, 9, 9).unwrap();
        for (i, &pixel) in result.as_chunks::<4>().0.iter().enumerate() {
            let d = (i / 9).abs_diff(4).max((i % 9).abs_diff(4));
            assert_eq!(pixel, if d <= 2 { mark } else { [0; 4] }, "pixel {i}");
        }
    }

    #[test]
    fn isolated_flats_skip_only_the_open_region_and_refuse_empty_results() {
        let (mut lines, mut hints) = windows();
        // A corner gap leaves a diagonal boundary. A direct gap opens
        // the other window to the edge.
        lines.as_chunks_mut::<4>().0[15 + 1] = [0; 4];
        lines.as_chunks_mut::<4>().0[15 + 11] = [0; 4];
        let flats = isolated_flats(&lines, &hints, 15, 7).unwrap();
        let pixels = flats.as_chunks::<4>().0;
        assert_eq!(pixels[3 * 15 + 3], [222, 40, 30, 80]);
        assert_eq!(pixels[3 * 15 + 11], [0; 4]);
        lines.as_chunks_mut::<4>().0[15 + 2] = [0; 4];
        assert_eq!(isolated_flats(&lines, &hints, 15, 7), None);
        hints.fill(0);
        assert_eq!(isolated_flats(&lines, &hints, 15, 7), None);
        assert_eq!(isolated_flats(&lines, &hints[..7], 15, 7), None);
        assert_eq!(isolated_flats(&lines, &hints, u32::MAX, 2), None);
    }

    /// A 30 by 20 picture: a black line down the middle, a hint stroke
    /// of red on the left and of blue on the right.
    fn two_areas() -> (Vec<u8>, Vec<u8>, u32, u32) {
        let (w, h) = (30_u32, 20_u32);
        let mut lines = vec![0_u8; (w * h * 4) as usize];
        let mut hints = vec![0_u8; (w * h * 4) as usize];
        for y in 0..h {
            let at = ((y * w + 15) * 4) as usize;
            lines[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
        for y in 8..12 {
            for (x, rgb) in [(4, [255, 0, 0]), (25, [0, 0, 255])] {
                let at = ((y * w + x) * 4) as usize;
                hints[at..at + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        (lines, hints, w, h)
    }

    #[test]
    fn each_area_takes_the_color_of_its_own_hint() {
        let (lines, hints, w, h) = two_areas();
        let out = colorize(&lines, &hints, w, h, 0.0).unwrap();
        let at = |x: u32, y: u32| {
            let index = ((y * w + x) * 4) as usize;
            [out[index], out[index + 1], out[index + 2], out[index + 3]]
        };
        // Far corners, past the hints, keep to their side of the line.
        assert_eq!(at(0, 0), [255, 0, 0, 255]);
        assert_eq!(at(14, 19), [255, 0, 0, 255]);
        assert_eq!(at(16, 0), [0, 0, 255, 255]);
        assert_eq!(at(29, 19), [0, 0, 255, 255]);
    }

    #[test]
    fn an_area_without_a_hint_takes_the_nearest_through_a_gap() {
        let (mut lines, mut hints, w, h) = two_areas();
        // No blue hint; a gap in the line at the top.
        for pixel in hints.as_chunks_mut::<4>().0 {
            if pixel[2] == 255 {
                *pixel = [0, 0, 0, 0];
            }
        }
        let gap = (15 * 4) as usize;
        lines[gap..gap + 4].fill(0);
        let out = colorize(&lines, &hints, w, h, 0.0).unwrap();
        let right = ((10 * w + 28) * 4) as usize;
        assert_eq!(&out[right..right + 3], &[255, 0, 0]);
        // No hint at all: nothing to color from.
        let empty = vec![0_u8; hints.len()];
        assert_eq!(colorize(&lines, &empty, w, h, 0.0), None);
        // A picture of the wrong size.
        assert_eq!(colorize(&lines[..8], &hints, w, h, 0.0), None);
    }

    #[test]
    fn blur_softens_where_the_areas_meet() {
        let (lines, hints, w, h) = two_areas();
        let sharp = colorize(&lines, &hints, w, h, 0.0).unwrap();
        let soft = colorize(&lines, &hints, w, h, 3.0).unwrap();
        let at = ((10 * w + 14) * 4) as usize;
        assert_eq!(sharp[at + 2], 0);
        assert!(soft[at + 2] > 0, "blue reaches across the line");
    }
}
