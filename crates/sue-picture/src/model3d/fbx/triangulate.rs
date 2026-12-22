//! FBX attributes can belong to a polygon *corner*, even at a shared
//! control point. Emit indices into this face, keeping its winding and
//! retaining collinear boundary corners with distinct UVs or normals.

type Point = [f64; 2];
const MAX_CORNERS: usize = 4096;
// Relative to the extent of this face after translating near the origin.
const EPS: f64 = 64. * f64::EPSILON;

fn invalid() -> String {
    tr!("model-fbx-polygon")
}

fn charge(budget: &mut usize, work: usize) -> Result<(), String> {
    *budget = budget
        .checked_sub(work)
        .ok_or_else(|| tr!("model-fbx-size"))?;
    Ok(())
}

/// Drop the dominant component of the area normal. This works on all
/// three principal planes and tolerates modest warping of modeled faces.
/// Ambiguous folds that cross in projection are refused below.
fn projection(points: &[[f64; 3]]) -> Result<(usize, f64, f64), String> {
    let origin = points[0];
    let mut extent = 0_f64;
    for p in points {
        for i in 0..3 {
            let d = p[i] - origin[i];
            if !d.is_finite() {
                return Err(invalid());
            }
            extent = extent.max(d.abs());
        }
    }
    if extent == 0. {
        return Err(invalid());
    }
    // Divide directly, so the inverse of a tiny extent cannot overflow.
    let local = |p: [f64; 3]| [0, 1, 2].map(|i| (p[i] - origin[i]) / extent);
    let mut area = [0_f64; 3];
    let mut a = local(points[1]);
    for &p in &points[2..] {
        let b = local(p);
        for (i, sum) in area.iter_mut().enumerate() {
            let (x, y) = ((i + 1) % 3, (i + 2) % 3);
            *sum += a[x] * b[y] - a[y] * b[x];
        }
        a = b;
    }
    let mut axis = 0;
    for i in 1..3 {
        if area[i].abs() > area[axis].abs() {
            axis = i;
        }
    }
    if area[axis].abs() <= EPS {
        return Err(invalid());
    }
    Ok((axis, extent, area[axis].signum()))
}

fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Inclusive: even a touch or overlap between non-neighboring edges
/// means this is not a simple polygon.
fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    for i in 0..2 {
        if a[i].max(b[i]) + EPS < c[i].min(d[i]) || c[i].max(d[i]) + EPS < a[i].min(b[i]) {
            return false;
        }
    }
    let spans = |x: f64, y: f64| x.min(y) <= EPS && x.max(y) >= -EPS;
    spans(turn(a, b, c), turn(a, b, d)) && spans(turn(c, d, a), turn(c, d, b))
}

/// Validate the complete boundary before taking even the convex fast
/// path. A star can have the same turn at every vertex and still cross.
fn convex(points: &[Point], winding: f64, budget: &mut usize) -> Result<bool, String> {
    let n = points.len();
    // Exactly this many unordered, non-adjacent pairs. n is capped
    // before either multiplication or allocation, also on 32-bit hosts.
    charge(budget, n * (n - 3) / 2)?;
    let mut strict = true;
    for i in 0..n {
        let [a, b, c] = [i, i + 1, i + 2].map(|k| points[k % n]);
        let corner = winding * turn(a, b, c);
        strict &= corner > EPS;
        let along = (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1]);
        if ((a[0] - b[0]).abs() <= EPS && (a[1] - b[1]).abs() <= EPS)
            || (corner.abs() <= EPS && along <= 0.)
        {
            return Err(invalid());
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if intersects(a, b, points[j], points[(j + 1) % n]) {
                return Err(invalid());
            }
        }
    }
    Ok(strict)
}

pub(super) fn polygon(points: &[[f64; 3]], budget: &mut usize) -> Result<Vec<[usize; 3]>, String> {
    let n = points.len();
    if n < 3 {
        return Err(invalid());
    }
    if n > MAX_CORNERS {
        return Err(tr!("model-fbx-size"));
    }
    charge(budget, n)?;
    let (axis, extent, winding) = projection(points)?;
    if n == 3 {
        return Ok(vec![[0, 1, 2]]);
    }
    // Triangles and convex quads need only the result allocation.
    let project =
        |p: &[f64; 3]| [(axis + 1) % 3, (axis + 2) % 3].map(|k| (p[k] - points[0][k]) / extent);
    let quad;
    let larger;
    let plane: &[Point] = if let [a, b, c, d] = points {
        quad = [a, b, c, d].map(project);
        &quad
    } else {
        larger = points.iter().map(project).collect::<Vec<_>>();
        &larger
    };
    if convex(plane, winding, budget)? {
        return Ok((1..n - 1).map(|i| [0, i, i + 1]).collect());
    }

    // Keep original indices in a circular list. Every trial and every
    // containment probe uses the caller's shared work budget. Removing
    // an ear is constant time and cannot trigger another allocation.
    let mut next: Vec<_> = (1..n).chain([0]).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    let (mut start, mut left, mut skipped) = (0, n, 0);
    while left > 3 {
        charge(budget, 1)?;
        let middle = next[start];
        let end = next[middle];
        let (a, b, c) = (plane[start], plane[middle], plane[end]);
        let mut ear = winding * turn(a, b, c) > EPS;
        let mut i = next[end];
        while ear && i != start {
            charge(budget, 1)?;
            let p = plane[i];
            // A corner on the proposed diagonal must be retained on the
            // boundary, not buried in an edge of the emitted triangle.
            ear = winding * turn(a, b, p) < -EPS
                || winding * turn(b, c, p) < -EPS
                || winding * turn(c, a, p) < -EPS;
            i = next[i];
        }
        if ear {
            triangles.push([start, middle, end]);
            next[start] = end;
            left -= 1;
            skipped = 0;
        } else {
            start = middle;
            skipped += 1;
            if skipped == left {
                return Err(invalid());
            }
        }
    }
    let last = [start, next[start], next[next[start]]];
    let [a, b, c] = last.map(|i| plane[i]);
    if winding * turn(a, b, c) <= EPS {
        return Err(invalid());
    }
    triangles.push(last);
    Ok(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(points: &[Point]) -> Vec<[f64; 3]> {
        points.iter().map(|&[x, y]| [x, y, 0.]).collect()
    }

    /// Compare in the original face coordinates so a projection that
    /// reverses a face or loses a corner is observable.
    fn check(points: &[Point], placed: &[[f64; 3]]) {
        let n = points.len();
        let mut budget = 100_000;
        let triangles = polygon(placed, &mut budget).unwrap();
        assert_eq!(triangles.len(), n - 2);
        let area: f64 = (0..n)
            .map(|i| turn([0.; 2], points[i], points[(i + 1) % n]))
            .sum();
        let mut covered = 0.;
        let mut edges = vec![vec![0_i32; n]; n];
        for corners in triangles {
            let [a, b, c] = corners.map(|i| points[i]);
            let signed = turn(a, b, c);
            assert!(
                signed * area > 0.,
                "winding or zero-area triangle {corners:?}"
            );
            covered += signed;
            for j in 0..3 {
                let (a, b) = (corners[j], corners[(j + 1) % 3]);
                edges[a][b] += 1;
                edges[b][a] -= 1;
            }
        }
        assert!((covered - area).abs() < 1e-9);
        for (i, row) in edges.iter_mut().enumerate() {
            row[(i + 1) % n] -= 1;
            row[(i + n - 1) % n] += 1;
        }
        assert!(
            edges.iter().flatten().all(|&e| e == 0),
            "all boundary corners retained"
        );
    }

    #[test]
    fn concave_and_collinear_corners_survive_every_start_winding_and_axis() {
        for mut points in [
            vec![[0., 0.], [4., 0.], [1., 1.], [0., 4.]],
            vec![[0., 0.], [2., 0.], [4., 0.], [4., 3.], [0., 3.]],
            vec![
                [0., 0.],
                [6., 0.],
                [6., 5.],
                [4., 5.],
                [4., 2.],
                [2., 2.],
                [2., 5.],
                [0., 5.],
            ],
        ] {
            for _ in 0..2 {
                for _ in 0..points.len() {
                    for axis in 0..3 {
                        let placed: Vec<_> = points
                            .iter()
                            .map(|&[x, y]| {
                                let mut p = [x, y, x * 0.25 + y * 0.125];
                                p.rotate_left(axis);
                                p.map(|v| v + 1e11)
                            })
                            .collect();
                        check(&points, &placed);
                    }
                    points.rotate_left(1);
                }
                points.reverse();
            }
        }
    }

    #[test]
    fn tiny_large_and_mildly_warped_convex_faces_keep_local_indices() {
        let square = [[0., 0.], [3., 0.], [3., 2.], [0., 2.]];
        for scale in [1e-250, 1., 1e250] {
            let mut placed = flat(&square);
            placed[2][2] = 0.15;
            for p in &mut placed {
                *p = p.map(|v| v * scale);
            }
            check(&square, &placed);
            check(&square[..3], &placed[..3]);
        }
    }

    #[test]
    fn rejects_crossings_touches_spikes_repeated_corners_and_nonfinite_data() {
        for points in [
            vec![],
            vec![[0., 0.], [1., 1.]],
            vec![[0., 0.], [1., 1.], [2., 2.]],
            vec![[0., 0.], [3., 0.], [3., 0.], [0., 2.]],
            vec![[0., 0.], [3., 0.], [1., 0.], [1., 2.], [0., 2.]],
            vec![[0., 0.], [4., 0.], [4., 3.], [2., 0.], [0., 3.]],
            vec![[0., 0.], [5., 4.], [0., 4.], [3., 0.]],
            // A star, with equal local turn signs.
            vec![[0., 3.], [2., -3.], [-3., 1.], [3., 1.], [-2., -3.]],
        ] {
            let mut budget = 1000;
            assert_eq!(polygon(&flat(&points), &mut budget), Err(invalid()));
        }
        for z in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut budget = 1000;
            assert_eq!(
                polygon(&[[0.; 3], [1., 0., 0.], [0., 1., z]], &mut budget),
                Err(invalid())
            );
        }
    }

    #[test]
    fn faces_share_the_boundary_and_ear_search_budget() {
        let quad = flat(&[[0., 0.], [4., 0.], [4., 4.], [0., 4.]]);
        let mut budget = 9;
        assert_eq!(polygon(&quad[..3], &mut budget).unwrap(), [[0, 1, 2]]);
        assert_eq!(polygon(&quad, &mut budget).unwrap(), [[0, 1, 2], [0, 2, 3]]);
        assert_eq!(budget, 0);
        let too_large = || Err::<Vec<[usize; 3]>, _>(tr!("model-fbx-size"));
        assert_eq!(polygon(&quad, &mut budget), too_large());
        let mut budget = 7;
        let dart = flat(&[[0., 0.], [4., 0.], [1., 1.], [0., 4.]]);
        assert_eq!(
            polygon(&dart, &mut budget),
            too_large(),
            "ear probe exceeds budget"
        );
        let mut budget = usize::MAX;
        assert_eq!(
            polygon(&vec![[0.; 3]; MAX_CORNERS + 1], &mut budget),
            too_large()
        );
    }
}
