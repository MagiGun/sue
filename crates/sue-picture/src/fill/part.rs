//! The fills that take an area at once (Close and fill, Paint unpainted
//! area, Advanced Fill, Shrink selection), worked out on the part of the
//! picture they can touch alone.

use super::look::Look;
use super::{AdvancedArea, AreaSettings, advanced_mask, enclosed_with, gap_radius};
use crate::select::{Part, Selection, cut, shrink_to_drawn};

/// The most pixels an edge is softened over, and one of the ink an area
/// tucks under.
const RIM: u32 = 4;

/// `rect` as [`Selection::part`] takes it.
fn wide(rect: [u32; 4]) -> [i64; 4] {
    rect.map(i64::from)
}

fn size_of([x0, y0, x1, y1]: [u32; 4]) -> [u32; 2] {
    [x1 - x0, y1 - y0]
}

/// `shape` where the pixels of `look` are of the kind `keep` says.
#[must_use]
pub fn kept(
    shape: &Selection,
    look: &Look<'_>,
    keep: impl Fn([u8; 4]) -> bool + Sync,
) -> Selection {
    let [width, height] = shape.size();
    Selection::made_of(width, height, |rect| {
        let even = shape.even_over(wide(rect));
        if even == Some(0) {
            return Part::Even(0);
        }
        if let Some(color) = look.even(rect) {
            if !keep(color) {
                return Part::Even(0);
            }
            if let Some(value) = even {
                return Part::Even(value);
            }
        }
        let mut mask = shape.part(wide(rect));
        for (value, pixel) in mask.iter_mut().zip(look.read(rect).as_chunks::<4>().0) {
            if *value > 0 && !keep(*pixel) {
                *value = 0;
            }
        }
        Part::Pixels(mask)
    })
}

/// [`enclosed_with`] of the area `lasso` goes round.
#[must_use]
pub fn enclosed_area(look: &Look<'_>, lasso: &Selection, settings: &AreaSettings) -> Selection {
    let [width, height] = lasso.size();
    let Some(bounds) = lasso.bounds() else {
        return Selection::new(width, height);
    };
    let reach = gap_radius(settings.gap) + settings.spread.unsigned_abs() + RIM;
    let rect = lasso.round(bounds, reach);
    let mask = enclosed_with(
        &look.read(rect),
        size_of(rect),
        &lasso.part(wide(rect)),
        settings,
    );
    Selection::from_part(width, height, rect, &mask)
}

/// [`advanced_mask`] of the area `region` covers.
#[must_use]
pub fn advanced_area(look: &Look<'_>, region: &Selection, area: &AdvancedArea) -> Selection {
    let [width, height] = region.size();
    let reach = area.scaling.unsigned_abs() + 1;
    let made = |rect: [u32; 4]| {
        advanced_mask(
            &look.read(rect),
            size_of(rect),
            &region.part(wide(rect)),
            area,
        )
    };
    if area.closed {
        // Which areas lines close off is told only by all of the region.
        let Some(bounds) = region.bounds() else {
            return Selection::new(width, height);
        };
        let rect = region.round(bounds, reach + area.gap + RIM);
        return Selection::from_part(width, height, rect, &made(rect));
    }
    Selection::made_of(width, height, |rect| {
        if region.even_over(wide(rect)) == Some(0) {
            return Part::Even(0);
        }
        let round = region.round(rect, reach);
        if let (Some(color), Some(255)) = (look.even(round), region.even_over(wide(round))) {
            // One color all round is all of one kind.
            let taken = area.target.matches(color, area.tolerance);
            return Part::Even(if taken { 255 } else { 0 });
        }
        Part::Pixels(cut(&made(round), round, rect))
    })
}

/// [`shrink_to_drawn`] of the area `lasso` goes round.
#[must_use]
pub fn drawn_in(look: &Look<'_>, lasso: &Selection) -> Selection {
    let [width, height] = lasso.size();
    let Some(rect) = lasso.bounds() else {
        return Selection::new(width, height);
    };
    let mask = shrink_to_drawn(&lasso.part(wide(rect)), &look.read(rect), size_of(rect));
    Selection::from_part(width, height, rect, &mask)
}

#[cfg(test)]
mod tests {
    use super::super::{Target, unpainted};
    use super::*;
    use crate::brush::AntiAlias;
    use crate::select::Op;

    /// Ink in walls and rings with holes in them, as `seed` says.
    fn drawing([width, height]: [u32; 2], seed: u32) -> Vec<u8> {
        let mut out = vec![0; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let (a, b) = (x + seed * 7, y + seed * 13);
                let ink = (a % 37 < 2 && b % 53 > 3) || (b % 41 < 2 && a % 61 > 2);
                let faint = (a / 19 + b / 23) % 5 == 0;
                let pixel = match (ink, faint) {
                    (true, _) => [10, 20, 30, 255],
                    (_, true) => [250, 240, 230, 90],
                    _ => [0; 4],
                };
                let at = ((y * width + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(&pixel);
            }
        }
        out
    }

    fn shapes(size: [u32; 2]) -> Vec<Selection> {
        let mut round = Selection::new(size[0], size[1]);
        round.ellipse([30.3, 17.0, 171.0, 140.5], Op::Replace);
        let mut corner = Selection::new(size[0], size[1]);
        let points = [[-9.0, -4.0], [120.0, 8.0], [90.0, 200.0], [3.0, 90.0]];
        corner.polygon(&points, Op::Replace);
        vec![round, corner, Selection::all(size[0], size[1])]
    }

    #[test]
    fn an_area_is_the_same_worked_out_on_its_own_part_alone() {
        let size = [211, 173];
        for seed in 0..3 {
            let pixels = drawing(size, seed);
            let look = Look::pixels(pixels.clone(), size).unwrap();
            for shape in shapes(size) {
                let mask = shape.mask();
                for (gap, spread, connected_only) in
                    [(0, 0, true), (3, 2, true), (6, -2, true), (2, 0, false)]
                {
                    for antialias in [AntiAlias::None, AntiAlias::Strong] {
                        let settings = AreaSettings {
                            gap,
                            spread,
                            connected_only,
                            antialias,
                            ..AreaSettings::default()
                        };
                        let whole = enclosed_with(&pixels, size, &mask, &settings);
                        let part = enclosed_area(&look, &shape, &settings).mask();
                        assert!(whole == part, "{seed} {settings:?}");
                    }
                }
                for (closed, scaling, gap, border) in [
                    (false, 0, 0, false),
                    (false, 3, 0, false),
                    (false, -2, 0, false),
                    (true, 0, 2, false),
                    (true, 2, 1, true),
                ] {
                    let area = AdvancedArea {
                        target: Target::Transparent,
                        scaling,
                        closed,
                        gap,
                        border,
                        round: seed == 1,
                        anti_alias: seed != 2,
                        ..AdvancedArea::default()
                    };
                    let whole = advanced_mask(&pixels, size, &mask, &area);
                    let part = advanced_area(&look, &shape, &area).mask();
                    assert!(whole == part, "{seed} {area:?}");
                }
                assert!(
                    shrink_to_drawn(&mask, &pixels, size) == drawn_in(&look, &shape).mask(),
                    "{seed}"
                );
                let other = drawing(size, seed + 5);
                let above = Look::pixels(other.clone(), size).unwrap();
                let open = |pixel: [u8; 4]| pixel[3] < 128;
                let part = kept(&kept(&shape, &look, open), &above, open);
                assert!(unpainted(&pixels, &other, size, &mask) == part.mask());
            }
        }
    }
}
