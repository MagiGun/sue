//! What `Filter::apply` costs on the CPU for the filters that look round
//! each pixel, over one painted layer, with a hash of what each gives (so
//! a faster version can be checked to give the very same bytes).
//!
//! It is a benchmark, ignored by default; run it in a release build:
//!
//! ```text
//! cargo test --release -p sue-picture --test filter_costs -- --ignored --nocapture
//! ```
//!
//! `SUE_FILTER_SIZE` sets the layer (`4000x3000` by default),
//! `SUE_FILTER_RUNS` how many runs each filter gets (the best counts, 3
//! by default) and `SUE_FILTER_ONLY` keeps the filters whose name holds
//! the text.

use sue_core::clock::Instant;

use sue_picture::filters::Filter;

/// A layer with something for every filter: smooth color, speckles,
/// clear and half clear parts with hard edges.
fn layer([w, h]: [u32; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut hash = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
            hash ^= hash >> 13;
            hash = hash.wrapping_mul(0x5BD1_E995);
            hash ^= hash >> 15;
            let (u, v) = (x * 255 / w.max(1), y * 255 / h.max(1));
            let mut rgba = [u as u8, v as u8, (hash & 0xFF) as u8, 255];
            let (cx, cy) = (x as i64 - i64::from(w / 2), y as i64 - i64::from(h / 3));
            if cx * cx + cy * cy < i64::from(h / 5).pow(2) {
                rgba[3] = 0;
            } else if x % 97 < 20 {
                rgba[3] = (hash >> 8) as u8;
            }
            out.extend_from_slice(&rgba);
        }
    }
    out
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
#[ignore = "a benchmark: run it in a release build with --ignored"]
fn filter_costs() {
    let size: [u32; 2] = std::env::var("SUE_FILTER_SIZE")
        .ok()
        .and_then(|text| {
            let (w, h) = text.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([4000, 3000]);
    let runs: usize = std::env::var("SUE_FILTER_RUNS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(3);
    let only = std::env::var("SUE_FILTER_ONLY").unwrap_or_default();
    let filters = [
        (
            "motion blur 30",
            Filter::MotionBlur {
                angle: 30.0,
                distance: 30.0,
            },
        ),
        (
            "motion blur 200",
            Filter::MotionBlur {
                angle: 10.0,
                distance: 200.0,
            },
        ),
        (
            "radial blur 20",
            Filter::RadialBlur {
                angle: 20.0,
                center: [0.4, 0.6],
            },
        ),
        (
            "zoom blur",
            Filter::ZoomBlur {
                amount: 0.4,
                center: [0.5, 0.5],
            },
        ),
        ("lens blur 10", Filter::LensBlur { radius: 10 }),
        ("lens blur 64", Filter::LensBlur { radius: 64 }),
        ("mosaic 16", Filter::Mosaic { size: 16 }),
        ("noise", Filter::Noise { amount: 0.3 }),
        (
            "wave",
            Filter::Wave {
                amplitude: 12.0,
                wavelength: 80.0,
            },
        ),
        (
            "ripple",
            Filter::Ripple {
                amplitude: 10.0,
                wavelength: 60.0,
            },
        ),
        ("twirl", Filter::Twirl { angle: 200.0 }),
        (
            "zigzag",
            Filter::ZigZag {
                amplitude: 30.0,
                folds: 6.0,
            },
        ),
        ("pinch", Filter::Pinch { amount: 0.5 }),
        ("fisheye", Filter::Fisheye { amount: 0.6 }),
        ("polar", Filter::Polar { inverse: false }),
        (
            "curved surface",
            Filter::CurvedSurface {
                amount: 0.5,
                axis: 0,
            },
        ),
        ("gaussian blur 12", Filter::GaussianBlur { radius: 12.0 }),
        ("sharpen", Filter::Sharpen { amount: 1.5 }),
        (
            "unsharp mask",
            Filter::Unsharp {
                radius: 4.0,
                amount: 1.0,
                threshold: 0.02,
            },
        ),
        ("crystallize", Filter::Crystallize { size: 20 }),
        ("jpeg noise", Filter::JpegNoise { strength: 0.5 }),
        (
            "smart smoothing",
            Filter::SmartSmooth {
                strength: 0.5,
                remove_noise: false,
            },
        ),
        ("aberration", Filter::Aberration { shift: 10.0 }),
    ];
    let original = layer(size);
    println!("{} x {}, best of {runs}", size[0], size[1]);
    for (name, filter) in filters {
        if !name.contains(only.as_str()) {
            continue;
        }
        let mut best = f64::MAX;
        let mut hash = 0;
        for _ in 0..runs.max(1) {
            let mut pixels = original.clone();
            let start = Instant::now();
            filter.apply(&mut pixels, size[0], size[1], None, [0, 0]);
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            hash = fnv(&pixels);
        }
        println!("{name:>18}: {best:>9.1} ms  {hash:016x}");
    }
}
