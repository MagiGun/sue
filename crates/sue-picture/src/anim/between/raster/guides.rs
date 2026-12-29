//! Validate the editable recipe before allocating a single mask or mesh.
use super::{MAX_GUIDES, MAX_REGIONS, MAX_VERTICES, Plan, Point, motion};
use crate::anim::between::MAX_OFFSET;

fn turn(a: Point, b: Point, c: Point) -> f64 {
    let [ax, ay] = a.map(f64::from);
    let [bx, by] = b.map(f64::from);
    let [cx, cy] = c.map(f64::from);
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn between(a: Point, b: Point, p: Point) -> bool {
    (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
}

fn crossing(a: Point, b: Point, c: Point, d: Point) -> bool {
    let (abc, abd) = (turn(a, b, c), turn(a, b, d));
    let (cda, cdb) = (turn(c, d, a), turn(c, d, b));
    (abc == 0. && between(a, b, c))
        || (abd == 0. && between(a, b, d))
        || (cda == 0. && between(c, d, a))
        || (cdb == 0. && between(c, d, b))
        || (abc * abd < 0. && cda * cdb < 0.)
}

fn simple(polygon: &[Point]) -> bool {
    let n = polygon.len();
    let mut area = 0.;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % n];
        let c = polygon[(i + 2) % n];
        if a == b || (turn(a, b, c) == 0. && !between(a, c, b)) {
            return false;
        }
        area += turn([0.; 2], a, b);
        for j in i + 2..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            if crossing(a, b, polygon[j], polygon[(j + 1) % n]) {
                return false;
            }
        }
    }
    area.abs() >= 1.
}

// Include edges. An artist can perfectly well put the tip of a feature
// and a mask vertex at the same picture position.
fn inside(polygon: &[Point], p: Point) -> bool {
    if polygon.is_empty() {
        return true;
    }
    let mut hit = false;
    let mut a = polygon[polygon.len() - 1];
    for &b in polygon {
        let side = turn(a, b, p);
        if side == 0. && between(a, b, p) {
            return true;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) && (side > 0.) == (b[1] > a[1]) {
            hit = !hit;
        }
        a = b;
    }
    hit
}

pub(super) fn check(plan: &Plan) -> Result<(), String> {
    if !(1..=MAX_REGIONS).contains(&plan.regions.len()) {
        return Err(tr!("between-raster-regions"));
    }
    let valid = |p: &Point| (0..2).all(|i| (0.0..=plan.size[i] as f32).contains(&p[i]));
    let mut paired = false;
    for (index, region) in plan.regions.iter().enumerate() {
        if !(0.0..=1.0).contains(&region.switch_at) {
            return Err(tr!("between-switch-invalid"));
        }
        if region.guides.len() > MAX_GUIDES {
            return Err(tr!("between-raster-guides"));
        }
        if index != 0 || !region.first_mask.is_empty() || !region.last_mask.is_empty() {
            for polygon in [&region.first_mask, &region.last_mask] {
                if !(3..=MAX_VERTICES).contains(&polygon.len())
                    || !polygon.iter().all(valid)
                    || !simple(polygon)
                {
                    return Err(tr!("between-raster-polygon"));
                }
            }
        }
        for (at, guide) in region.guides.iter().enumerate() {
            if !valid(&guide.from)
                || !valid(&guide.to)
                || !guide
                    .offset
                    .iter()
                    .all(|v| (-MAX_OFFSET..=MAX_OFFSET).contains(v))
            {
                return Err(tr!("between-raster-point"));
            }
            if !inside(&region.first_mask, guide.from) || !inside(&region.last_mask, guide.to) {
                return Err(tr!("between-raster-outside"));
            }
            let near = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01;
            if region.guides[..at]
                .iter()
                .any(|g| near(g.from, guide.from) || near(g.to, guide.to))
            {
                return Err(tr!("between-raster-duplicate"));
            }
            paired = true;
        }
        motion::check(&region.guides)?;
    }
    if !paired {
        return Err(tr!("between-raster-guides"));
    }
    Ok(())
}
