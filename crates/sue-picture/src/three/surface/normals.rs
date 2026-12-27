//! Compare against the per-vertex adjacency lists, including original
//! summation order on a large fan and creases at shared edges.
use super::*;

fn reference(positions: &[[f32; 3]], indices: &[u32], crease: f32) -> Surface {
    let fold = crease.to_radians().cos();
    let faces: Vec<[f32; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            cross(sub(b, a), sub(c, a))
        })
        .collect();
    // The faces round each point.
    let mut around: Vec<Vec<u32>> = vec![Vec::new(); positions.len()];
    for (face, t) in indices.as_chunks::<3>().0.iter().enumerate() {
        for &i in t {
            around[i as usize].push(face as u32);
        }
    }
    let mut out = Surface::default();
    for (face, t) in indices.as_chunks::<3>().0.iter().enumerate() {
        let mine = normalized(faces[face]);
        for &i in t {
            let mut normal = [0.0_f32; 3];
            for &other in &around[i as usize] {
                let theirs = faces[other as usize];
                if dot(mine, normalized(theirs)) >= fold {
                    for axis in 0..3 {
                        normal[axis] += theirs[axis];
                    }
                }
            }
            out.indices.push(out.positions.len() as u32);
            out.positions.push(positions[i as usize]);
            out.normals.push(normalized(normal));
        }
    }
    out
}

fn grid(size: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let stride = size + 1;
    let points = (0..stride * stride)
        .map(|i| {
            let (x, y) = (i % stride, i / stride);
            [x as f32, y as f32, ((x * 5 + y * 11) % 17) as f32 / 8.]
        })
        .collect();
    let mut tris = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let p = y * stride + x;
            tris.extend([p, p + 1, p + stride, p + stride, p + 1, p + stride + 1]);
        }
    }
    (points, tris)
}

#[test]
fn folded_normals_keep_order_and_exact_area_weights() {
    let (mut points, mut tris) = grid(13);
    points.push([0.; 3]);
    for i in 0..124 {
        tris.extend([99, i, i + 1]);
    }
    tris.extend([2, 2, 3, 4]);
    for crease in [0., 30., 50., 120., 180.] {
        let old = reference(&points, &tris, crease);
        let new = Surface::creased(&points, &tris, crease);
        assert!(old == new, "different at {crease}");
    }
    assert_eq!(Surface::creased(&[], &[], 50.), Surface::default());
}

#[test]
#[ignore = "local comparison with the original per-vertex lists"]
fn world_surface_timing() {
    use sue_core::clock::Instant;
    let (points, tris) = grid(155);
    let base = Surface::crease_normals(&points, &tris, 50.);
    let measure = |operation: &dyn Fn() -> Surface| {
        let start = Instant::now();
        for _ in 0..7 {
            let out = std::hint::black_box(operation());
            assert!(out.normals == base);
        }
        start.elapsed().as_secs_f64() * 1000. / 7.
    };
    let reference = measure(&|| reference(&points, &tris, 50.));
    let packed = measure(&|| Surface::creased(&points, &tris, 50.));
    let reused = measure(&|| Surface::with_corners(&points, &tris, base.clone()));
    println!(
        "{} triangles, mesh preparation ms per frame, list {reference:.2}, packed {packed:.2}, rest {reused:.2}",
        tris.len() / 3
    );
}
