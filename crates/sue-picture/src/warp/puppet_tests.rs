//! Geometry and pixel regressions for a bent arm, nearby strokes and holes.

use super::{Interpolation, Pin, PuppetMesh, PuppetSettings, draw_bend, pin_on_mesh, puppet};

fn raster(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..w * h).flat_map(|i| f(i % w, i / w)).collect()
}

fn pixel(src: &[u8], x: usize, y: usize) -> &[u8] {
    &src[(y * 64 + x) * 4..][..4]
}

fn folded_arm() -> Vec<u8> {
    raster(64, 64, |x, y| {
        // Two close fingers of one U, and a separate hollow cuff.
        let left = 5 + y / 10;
        if (6..51).contains(&y) && (left..left + 8).contains(&x) {
            [182, 59, 25, 255]
        } else if (7..52).contains(&y) && (22..30).contains(&x)
            || (46..54).contains(&y) && (8..30).contains(&x)
        {
            [14, 86, 162, 255]
        } else if (34..62).contains(&x)
            && (14..46).contains(&y)
            && !((39..57).contains(&x) && (19..41).contains(&y))
        {
            [22, 194, 145, 128]
        } else {
            [0; 4]
        }
    })
}

#[test]
fn outline_has_sloping_sides_and_keeps_holes_and_narrow_gaps_open() {
    let source = folded_arm();
    let mesh = PuppetMesh::build(&source, 64, 64, 16, 0.);
    assert_eq!(mesh.parts(), 2);
    assert_eq!(mesh.part_at([48., 29.]), None);
    assert_eq!(mesh.part_at([32., 18.]), None);
    assert_eq!(mesh.part_at([19., 18.]), None);
    assert_eq!(mesh.part_at([10., 9.]), mesh.part_at([24., 10.]));
    assert_ne!(mesh.part_at([24., 10.]), mesh.part_at([35., 20.]));
    let triangles = mesh.triangles();
    assert!(
        triangles.iter().any(|face| {
            let mut edge = face.iter().filter(|p| p[0] < 10.);
            matches!((edge.next(),edge.next()),(Some(a),Some(b)) if a[0]!=b[0] && a[1]!=b[1])
        }),
        "the left contour follows the slant of the arm"
    );
    assert!(
        triangles
            .iter()
            .all(|&[a, b, c]| (b[0] - a[0]) * (c[1] - a[1]) > (c[0] - a[0]) * (b[1] - a[1]))
    );
}

#[test]
fn a_fixed_elbow_stops_the_bend_from_crossing_the_gap() {
    let source = folded_arm();
    let settings = PuppetSettings {
        spacing: 10,
        expansion: 0.,
        ..PuppetSettings::default()
    };
    let pins = [Pin::at([10., 10.]).dragged([5., 5.]), Pin::at([13., 48.])];
    let bent = puppet(&source, 64, 64, &pins, &settings);
    assert_eq!(pixel(&bent, 5, 5), pixel(&source, 10, 10));
    assert_eq!(pixel(&bent, 13, 48), pixel(&source, 13, 48));
    for y in 10..43 {
        assert_eq!(pixel(&bent, 26, y), pixel(&source, 26, y));
        for x in 33..64 {
            assert_eq!(pixel(&bent, x, y), pixel(&source, x, y));
        }
    }
    let faces = PuppetMesh::build(&source, 64, 64, 10, 0.).bent(&pins, &settings);
    for pin in pins {
        assert!(
            faces
                .iter()
                .any(|(a, b)| (0..3).any(|i| a[i] == pin.from && b[i] == pin.to))
        );
    }
    // The tip of the other branch is close in the image, but very far
    // from the moving control along the drawing.
    for (from, to) in faces {
        for (a, b) in from.into_iter().zip(to) {
            if (22.0..=30.0).contains(&a[0]) && a[1] < 20. {
                assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1., "{a:?} -> {b:?}");
            }
        }
    }
}

#[test]
fn pins_insert_into_the_bent_surface_and_move_the_correct_material() {
    let source = folded_arm();
    let settings = PuppetSettings {
        spacing: 16,
        expansion: 0.,
        ..PuppetSettings::default()
    };
    let mesh = PuppetMesh::build(&source, 64, 64, settings.spacing, 0.);
    let pin = Pin::at([35., 16.]).dragged([43., 12.]);
    let bent = mesh.bent(&[pin], &settings);
    let late = pin_on_mesh([67., 18.], &bent).unwrap();
    assert!((late.from[0] - 59.).abs() < 1e-4 && (late.from[1] - 22.).abs() < 1e-4);
    assert_eq!(late.to, [67., 18.]);
    assert!(
        pin_on_mesh([56., 25.], &bent).is_none(),
        "the hole traveled too"
    );
    assert!(pin_on_mesh([18., 3.], &bent).is_none());
}

#[test]
fn dense_speckle_bounds_mesh_size_without_losing_ink() {
    let (w, h) = (512, 320);
    let source = raster(w, h, |x, y| {
        if (x | y) & 1 == 0 {
            [0, 0, 0, 125]
        } else {
            [0; 4]
        }
    });
    let mesh = PuppetMesh::build(&source, w, h, 8, 0.);
    let faces = mesh.bent(&[], &PuppetSettings::default());
    assert!(faces.len() < 10000);
    let mut out = vec![0; source.len()];
    draw_bend(
        (&mut out, [w, h]),
        (&source, [w, h]),
        &faces,
        Interpolation::Nearest,
        true,
    );
    assert_eq!(out, source);
}

#[test]
fn every_ink_pixel_is_covered_once_even_at_forks_and_partial_edges() {
    // A 1-alpha speck cannot be discarded. 110-alpha edges show both
    // missing pixels and a second blend on shared triangle boundaries.
    let (w, h) = (47, 35);
    let source = raster(w, h, |x, y| {
        if [
            (0, 0),
            (15, 9),
            (17, 13),
            (32, 5),
            (46, 31),
            (41, 34),
            (5, 34),
        ]
        .contains(&(x, y))
        {
            [26, 91, 212, 1]
        } else if x > 7 && x < 30 && y >= 17 && (y < 25 || (x / 5).is_multiple_of(2)) {
            [255, 86, 18, 110]
        } else {
            [0; 4]
        }
    });
    for spacing in [2, 3, 8, 17, 50] {
        for reach in [0., 1., 4., 13., 50.] {
            let mesh = PuppetMesh::build(&source, w, h, spacing, reach);
            let faces = mesh.bent(&[Pin::at([10.5, 18.5])], &PuppetSettings::default());
            let mut out = vec![0; source.len()];
            draw_bend(
                (&mut out, [w, h]),
                (&source, [w, h]),
                &faces,
                Interpolation::Smooth,
                true,
            );
            assert_eq!(out, source, "spacing {spacing} expansion {reach}");
        }
    }
}

/// Generate review images from the engine's actual face list. The arm
/// and detached ring are procedural fixtures, independent of user files.
#[test]
#[ignore = "writes four PNGs to SUE_PUPPET_PROOF"]
fn puppet_mesh_proof() {
    let folder = std::path::PathBuf::from(
        std::env::var_os("SUE_PUPPET_PROOF").expect("choose an output folder"),
    );
    std::fs::create_dir_all(&folder).unwrap();
    let (w, h) = (640, 420);
    let source = raster(w, h, |x, y| {
        let (x, y) = (x as f32 / 2., y as f32 / 2.);
        let disk = |u: f32, v: f32, r: f32| (x - u).hypot(y - v) <= r;
        let segment = |[u, v]: [f32; 2], [a, b]: [f32; 2], r: f32| {
            let dx = a - u;
            let dy = b - v;
            let t = (((x - u) * dx + (y - v) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            disk(u + t * dx, v + t * dy, r)
        };
        if disk(250., 169., 17.) && !disk(250., 169., 9.) {
            [198, 116, 57, 255]
        } else if disk(62., 127., 14.) {
            [0; 4]
        } else if disk(62., 127., 40.) {
            [68, 131, 140, 255]
        } else if disk(156., 145., 11.) {
            [248, 198, 99, 255]
        } else if segment([62., 127.], [156., 145.], 24.) {
            [102, 170, 170, 255]
        } else if segment([156., 145.], [232., 119.], 19.) {
            [64, 136, 151, 255]
        } else if disk(251., 112., 19.)
            || segment([250., 112.], [272., 100.], 12.)
            || segment([248., 105.], [240., 88.], 8.)
        {
            [232, 152, 87, 255]
        } else {
            [0; 4]
        }
    });
    let settings = PuppetSettings {
        spacing: 30,
        expansion: 4.,
        ..PuppetSettings::default()
    };
    let mesh = PuppetMesh::build(&source, w, h, settings.spacing, settings.expansion);
    let mut pins = [
        Pin::at([190., 265.]),
        Pin::at([312., 290.]),
        Pin::at([504., 222.]),
    ];
    let binding = mesh.bind(&pins);
    for name in ["before", "after"] {
        if name == "after" {
            pins[2].to = [456., 105.];
        }
        let faces = binding.bent(&pins, &settings);
        let mut pixels = puppet(&source, w, h, &pins, &settings);
        let save = |label: &str, pixels: &[u8]| {
            let png = sue_io::encode_png_rgba(w, h, pixels).unwrap();
            std::fs::write(folder.join(format!("{label}.png")), png).unwrap();
        };
        save(name, &pixels);
        let mut dot = |[x, y]: [f32; 2], r: i32, color: [u8; 4]| {
            for j in -r..=r {
                for i in -r..=r {
                    let (u, v) = ((x.round() as i32 + i) as u32, (y.round() as i32 + j) as u32);
                    if i * i + j * j <= r * r && u < w && v < h {
                        let at = ((v * w + u) * 4) as usize;
                        pixels[at..at + 4].copy_from_slice(&color);
                    }
                }
            }
        };
        for (_, t) in faces {
            for i in 0..3 {
                let [x, y] = t[i];
                let [a, b] = t[(i + 1) % 3];
                let n = (a - x).hypot(b - y).ceil() as u32;
                for k in 0..n {
                    let f = k as f32 / n as f32;
                    dot([x + f * (a - x), y + f * (b - y)], 0, [25, 62, 71, 255]);
                }
            }
        }
        for p in pins {
            dot(p.to, 10, [20, 48, 58, 255]);
            dot(p.to, 7, [255, 255, 255, 255]);
            dot(p.to, 4, [27, 49, 57, 255]);
        }
        save(&format!("mesh-{name}"), &pixels);
    }
}
