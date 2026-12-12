//! The sample artwork of the README's pictures, made in code through Sue
//! Paint's own document edits and brush engine, every step in the
//! history: a landscape at dusk on named layers, a comic page, a short
//! animation and the sketch over a posed figure. All of it is original.

use sue_core::txn::{Batch, Rename};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::BlendMode;
use sue_model::picture;
use sue_paint::brush::{Dynamics, Tip};
use sue_paint::doc::{self, Gradient, NewPicture};
use sue_paint::gradient_map::{GradientMap, Stop, StopColor};
use sue_wm::{AppletContext, ArenaEdit};

// ----- Small tools ---------------------------------------------------------------

/// A number from 0 to 1 for lattice point `i` of noise `seed`.
fn hash(i: i32, seed: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 16_777_216.0
}

/// Smooth value noise from -1 to 1.
fn noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let t = f * f * (3.0 - 2.0 * f);
    let (a, b) = (hash(i as i32, seed), hash(i as i32 + 1, seed));
    (a + (b - a) * t) * 2.0 - 1.0
}

/// Noise of `octaves` octaves, each half as strong and twice as fine.
fn fbm(x: f32, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut total) = (0.0, 1.0, 1.0, 0.0);
    for octave in 0..octaves {
        sum += noise(x * freq, seed.wrapping_add(octave * 101)) * amp;
        total += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / total
}

/// A random number from 0 to 1, the `n`th of `seed`.
fn rand(n: u32, seed: u32) -> f32 {
    hash(n as i32, seed.wrapping_mul(31).wrapping_add(7))
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    ]
}

fn byte3(color: [f32; 3]) -> [u8; 3] {
    color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The colors of stops at their places, as a gradient's map.
fn stops(list: &[(f32, u32)]) -> GradientMap {
    let stops: Vec<Stop> = list
        .iter()
        .map(|&(at, hex)| Stop {
            at,
            rgb: byte3(rgb(hex)),
            alpha: 255,
            color: StopColor::Own,
        })
        .collect();
    GradientMap::of(&stops).unwrap_or_default()
}

/// A `width` by `height` raster of what `color` gives each pixel's middle
/// (straight RGBA, 0 to 1), worked out on every core.
fn pixels(width: u32, height: u32, color: impl Fn(f32, f32) -> [f32; 4] + Sync) -> RasterTile2D {
    let row = width as usize * 4;
    let mut out = vec![0_u8; row * height as usize];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let per = (height as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (band, chunk) in out.chunks_mut(per * row).enumerate() {
            let color = &color;
            scope.spawn(move || {
                for (index, line) in chunk.chunks_mut(row).enumerate() {
                    let y = (band * per + index) as f32 + 0.5;
                    for (x, pixel) in line.chunks_mut(4).enumerate() {
                        pixel.copy_from_slice(&doc::bytes(color(x as f32 + 0.5, y)));
                    }
                }
            });
        }
    });
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, out).expect("raster size")
}

/// The picture's layers, bottom first.
fn stack(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    doc::layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .collect()
}

/// A new picture `name`, `width` by `height`: its id, its paper and its
/// first layer.
pub(super) fn new_picture(
    cx: &mut AppletContext<'_>,
    name: &str,
    width: u32,
    height: u32,
) -> Option<(EntityId, EntityId, EntityId)> {
    let (edit, picture) = doc::create(&NewPicture {
        name: name.to_owned(),
        width,
        height,
        ..NewPicture::default()
    })
    .ok()?;
    cx.apply(ArenaEdit(edit)).ok()?;
    let layers = stack(&cx.world.arena, picture);
    Some((picture, *layers.first()?, *layers.last()?))
}

/// A new raster layer `name` right above `below`, holding `raster`.
fn add_pixels(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    below: EntityId,
    name: &str,
    raster: RasterTile2D,
) -> Option<EntityId> {
    let (spawn, id) = doc::add_layer_pixels(
        &cx.world.arena,
        picture,
        Some(below),
        name.to_owned(),
        raster,
    )
    .ok()?;
    cx.apply(ArenaEdit(spawn)).ok()?;
    Some(id)
}

/// A new clear raster layer `name` right above `below`.
pub(super) fn add_clear(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    below: EntityId,
    name: &str,
) -> Option<EntityId> {
    let (spawn, id) =
        doc::add_raster_layer(&cx.world.arena, picture, Some(below), name.to_owned(), None).ok()?;
    cx.apply(ArenaEdit(spawn)).ok()?;
    Some(id)
}

/// Renames `layer`.
pub(super) fn rename(cx: &mut AppletContext<'_>, layer: EntityId, name: &str) {
    let edit = Batch::new(format!("Rename to {name}")).then(Rename::new(layer, name));
    let _ = cx.apply(ArenaEdit(edit));
}

/// Lays `layer` over the layers below with `mode`.
fn blend(cx: &mut AppletContext<'_>, layer: EntityId, mode: BlendMode) {
    let _ = cx.apply(ArenaEdit(doc::set(layer, picture::BLEND, mode.name())));
}

fn opacity(cx: &mut AppletContext<'_>, layer: EntityId, value: f64) {
    let _ = cx.apply(ArenaEdit(doc::set(layer, picture::OPACITY, value)));
}

/// A pen of `size` pixels whose width follows the pressure.
pub(super) fn pen(size: f32) -> Tip {
    Tip {
        size,
        size_by: Dynamics::pressure(0.1),
        ..Tip::default()
    }
}

/// A soft airbrush of `size` pixels at `opacity`.
fn airbrush(size: f32, opacity: f32) -> Tip {
    Tip {
        size,
        opacity,
        hardness: 0.0,
        size_by: Dynamics::NONE,
        opacity_by: Dynamics::pressure(0.0),
        ..Tip::default()
    }
}

/// A brush of even width (no pressure), hard or soft.
pub(super) fn marker(size: f32, hardness: f32, opacity: f32) -> Tip {
    Tip {
        size,
        hardness,
        opacity,
        size_by: Dynamics::NONE,
        ..Tip::default()
    }
}

/// One stroke through `points` with the brush engine, recorded.
pub(super) fn stroke(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    tip: Tip,
    color: [f32; 3],
    points: &[[f32; 2]],
    label: &str,
) {
    sue_paint::paint_stroke(cx, layer, tip, color, points, label);
}

/// Points along a quadratic curve from `a` over `c` to `b`.
pub(super) fn curve(a: [f32; 2], c: [f32; 2], b: [f32; 2], steps: usize) -> Vec<[f32; 2]> {
    (0..=steps)
        .map(|step| {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            [
                u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0],
                u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1],
            ]
        })
        .collect()
}

// ----- The landscape -------------------------------------------------------------

/// The landscape's size.
pub(super) const DUSK: [u32; 2] = [2400, 1600];
/// Where the water meets the far shore.
const HORIZON: f32 = 1010.0;

/// The sky's colors from the top down to the horizon.
const SKY: &[(f32, u32)] = &[
    (0.0, 0x1B_2049),
    (0.3, 0x38_3A70),
    (0.55, 0x76_4E86),
    (0.74, 0xC4_6A80),
    (0.88, 0xEE_9469),
    (1.0, 0xFF_D08C),
];

/// The sky's color at height `y`.
fn sky_at(y: f32) -> [f32; 3] {
    let t = (y / HORIZON).clamp(0.0, 1.0);
    for pair in SKY.windows(2) {
        let ((a, ca), (b, cb)) = (pair[0], pair[1]);
        if t <= b {
            return mix3(rgb(ca), rgb(cb), (t - a) / (b - a));
        }
    }
    rgb(SKY[SKY.len() - 1].1)
}

/// The farthest ridge, the far ridge and the near hills' ridge at `x`.
fn ridges(x: f32) -> [f32; 3] {
    [
        835.0 + 70.0 * fbm(x / 560.0, 23, 4) + 25.0 * (x / 900.0 + 0.6).sin(),
        900.0 + 55.0 * fbm(x / 360.0, 11, 5) - 40.0 * (-((x - 700.0) / 500.0).powi(2)).exp(),
        968.0 + 26.0 * fbm(x / 240.0, 37, 5) + 18.0 * ((x - 1900.0) / 700.0).cos(),
    ]
}

/// The foreground shore's top edge at `x` (below the picture past it).
fn shore(x: f32) -> f32 {
    let slope = ((x - 430.0).max(0.0) / 760.0).powi(2) * 560.0;
    1160.0 + 22.0 * fbm(x / 170.0, 51, 4) + slope
}

/// How much of a pixel at height `y` lies below the edge `edge`.
fn below(y: f32, edge: f32) -> f32 {
    (y - edge + 0.5).clamp(0.0, 1.0)
}

/// The far hills' colors at `(x, y)` with how much of them is there.
fn far_hills(x: f32, y: f32) -> ([f32; 3], f32) {
    let [farthest, far, _] = ridges(x);
    let haze = rgb(0xF3_B48E);
    let mut color = [0.0; 3];
    let mut cover = 0.0;
    let back = below(y, farthest);
    if back > 0.0 {
        let base = mix3(sky_at(farthest), rgb(0x9C_6E9A), 0.32);
        let t = ((y - farthest) / (HORIZON - farthest)).clamp(0.0, 1.0);
        color = mix3(base, haze, t * 0.45);
        cover = back;
    }
    let front = below(y, far);
    if front > 0.0 {
        let base = mix3(sky_at(far), rgb(0x6E_4C80), 0.55);
        let t = ((y - far) / (HORIZON - far)).clamp(0.0, 1.0);
        let shade = 0.03 * fbm(x / 90.0 + y / 260.0, 5, 3);
        let near = mix3(base, haze, t * 0.4).map(|value| value + shade);
        color = mix3(
            color,
            near,
            front / (cover + front * (1.0 - cover)).max(1e-3),
        );
        cover = cover + front * (1.0 - cover);
    }
    (color, cover)
}

/// The near hills' color at `(x, y)` with how much of them is there.
fn near_hills(x: f32, y: f32) -> ([f32; 3], f32) {
    let [_, _, ridge] = ridges(x);
    let cover = below(y, ridge);
    let t = ((y - ridge) / (HORIZON - ridge).max(1.0)).clamp(0.0, 1.0);
    let base = mix3(rgb(0x3E_2C57), rgb(0x5E_4069), t);
    let rim = (1.0 - (y - ridge) / 5.0).clamp(0.0, 1.0) * 0.25;
    let color = mix3(base, rgb(0xF2_A57E), rim);
    (color, cover)
}

/// The water at `(x, y)`: the sky and hills mirrored, darker near.
fn water(x: f32, y: f32) -> [f32; 3] {
    let depth = (y - HORIZON) / (DUSK[1] as f32 - HORIZON);
    let wobble = (y * 0.21).sin() * (1.0 + depth * 6.0) + noise(y / 3.0, 9) * depth * 5.0;
    let (mx, my) = (x + wobble, 2.0 * HORIZON - y);
    let mut color = sky_at(my);
    let (far, far_cover) = far_hills(mx, my);
    color = mix3(color, far, far_cover);
    let (near, near_cover) = near_hills(mx, my);
    color = mix3(color, near, near_cover);
    let deep = rgb(0x1A_1A3A);
    let color = mix3(color, deep, 0.18 + depth * 0.5);
    let streak = noise(x / 260.0 + noise(y / 4.0, 3) * 2.0, 17) * 0.025;
    color.map(|value| value + streak)
}

/// Paints the landscape at dusk: a sky gradient, the sun, hills fading
/// into the haze, mist, water with the sky in it, a shore with pines in
/// ink and the light on the water. Returns the picture, the Highlights
/// layer and the Ink layer.
pub(super) fn dusk(cx: &mut AppletContext<'_>) -> Option<(EntityId, EntityId, EntityId)> {
    let [width, height] = DUSK;
    let (picture, paper, first) = new_picture(cx, "Dusk at the Lake", width, height)?;
    // The sky: a gradient layer, as the Gradient tool makes it.
    let gradient = Gradient {
        line: [[0.0, 0.0], [0.0, HORIZON]],
        look: sue_paint::gradient::Look {
            map: stops(SKY),
            ..sue_paint::gradient::Look::default()
        },
    };
    let (edit, sky) =
        doc::new_gradient_layer(&cx.world.arena, picture, Some(paper), "Sky", gradient);
    cx.apply(ArenaEdit(edit)).ok()?;

    // The sun, setting behind the far hills, and its glow.
    let sun_x = 1610.0;
    let [farthest, far, _] = ridges(sun_x);
    let radius = 58.0;
    let sun_y = farthest.min(far) - radius * 0.3;
    let sun = add_pixels(
        cx,
        picture,
        sky,
        "Sun",
        pixels(width, height, |x, y| {
            // On black, which Screen leaves out: the glow fades in its
            // color, never in its alpha, so it stays smooth.
            let d = (x - sun_x).hypot(y - sun_y);
            let disc = (radius - d + 0.5).clamp(0.0, 1.0);
            let glow = 0.5 * (-(d / 230.0).powi(2)).exp() + 0.2 * (-(d / 720.0).powi(2)).exp();
            let warm = rgb(0xFF_C47E).map(|value| value * glow);
            let color = mix3(warm, rgb(0xFF_F6DC), disc);
            [color[0], color[1], color[2], 1.0]
        }),
    )?;
    blend(cx, sun, BlendMode::Screen);

    // Long thin clouds lit from below, with a soft airbrush.
    let clouds = add_clear(cx, picture, sun, "Clouds")?;
    for n in 0..9 {
        let y = 240.0 + rand(n, 91) * 420.0;
        let x0 = 150.0 + rand(n, 92) * 1900.0;
        let length = 260.0 + rand(n, 93) * 620.0;
        let thick = 14.0 + rand(n, 94) * 30.0;
        let warm = (y - 240.0) / 420.0;
        let color = mix3(rgb(0x9A_7AB4), rgb(0xFF_B89A), warm);
        for (k, (dy, scale)) in [(0.0, 1.0), (thick * 0.35, 0.6)].into_iter().enumerate() {
            let points: Vec<[f32; 2]> = (0..=30)
                .map(|step| {
                    let t = step as f32 / 30.0;
                    [x0 + length * t, y + dy + (t * 4.0 + n as f32).sin() * 5.0]
                })
                .collect();
            let tint = if k == 0 {
                color
            } else {
                mix3(color, rgb(0xFF_E2C0), 0.6)
            };
            stroke(
                cx,
                clouds,
                airbrush(thick * scale, 0.35),
                tint,
                &points,
                "Airbrush",
            );
        }
    }

    let far_layer = add_pixels(
        cx,
        picture,
        clouds,
        "Far Hills",
        pixels(width, height, |x, y| {
            if y > HORIZON + 2.0 {
                return [0.0; 4];
            }
            let (color, cover) = far_hills(x, y);
            [color[0], color[1], color[2], cover]
        }),
    )?;

    // Mist over the far hills, with a soft airbrush.
    let mist = add_clear(cx, picture, far_layer, "Mist")?;
    for band in 0..7 {
        let y = HORIZON - 20.0 - band as f32 * 16.0 - rand(band, 3) * 20.0;
        let x0 = -100.0 + rand(band, 5) * 900.0;
        let length = 900.0 + rand(band, 6) * 900.0;
        let points: Vec<[f32; 2]> = (0..=40)
            .map(|step| {
                let t = step as f32 / 40.0;
                [x0 + length * t, y + (t * 5.0 + band as f32).sin() * 8.0]
            })
            .collect();
        stroke(
            cx,
            mist,
            airbrush(110.0 - band as f32 * 8.0, 0.22),
            rgb(0xFF_DCC4),
            &points,
            "Airbrush",
        );
    }
    opacity(cx, mist, 0.8);

    let hills = add_pixels(
        cx,
        picture,
        mist,
        "Hills",
        pixels(width, height, |x, y| {
            if y > HORIZON + 2.0 {
                return [0.0; 4];
            }
            let (color, cover) = near_hills(x, y);
            [color[0], color[1], color[2], cover]
        }),
    )?;

    let water_layer = add_pixels(
        cx,
        picture,
        hills,
        "Water",
        pixels(width, height, |x, y| {
            let cover = below(y, HORIZON);
            if cover <= 0.0 {
                return [0.0; 4];
            }
            let color = water(x, y);
            [color[0], color[1], color[2], cover]
        }),
    )?;
    // Ripples, with a pen of even pressure.
    for n in 0..70 {
        let t = rand(n, 41);
        let y = HORIZON + 12.0 + t * t * (height as f32 - HORIZON - 20.0);
        let near = (y - HORIZON) / (height as f32 - HORIZON);
        let x = 700.0 + rand(n, 42) * 1700.0;
        let length = 40.0 + near * 260.0 * (0.5 + rand(n, 43));
        let color = mix3(sky_at(2.0 * HORIZON - y), rgb(0xFF_E0B0), 0.3);
        let points = curve(
            [x - length / 2.0, y],
            [x, y - 1.5 - near * 3.0],
            [x + length / 2.0, y],
            12,
        );
        stroke(
            cx,
            water_layer,
            Tip {
                opacity: 0.55,
                ..pen(1.5 + near * 4.0)
            },
            color,
            &points,
            "Ripple",
        );
    }

    let shore_layer = add_pixels(
        cx,
        picture,
        water_layer,
        "Shore",
        pixels(width, height, |x, y| {
            let edge = shore(x);
            let cover = below(y, edge);
            if cover <= 0.0 {
                return [0.0; 4];
            }
            let rim = (1.0 - (y - edge) / 7.0).clamp(0.0, 1.0);
            let color = mix3(rgb(0x1C_1829), rgb(0x8A_5868), rim * 0.6);
            let color = mix3(
                color,
                rgb(0x2A_2238),
                ((y - edge) / 300.0).clamp(0.0, 1.0) * 0.4,
            );
            [color[0], color[1], color[2], cover]
        }),
    )?;
    let _ = shore_layer;

    // The ink: pines on the shore, reeds at the water and birds.
    let ink = first;
    rename(cx, ink, "Ink");
    let ink_color = rgb(0x14_111C);
    pine(cx, ink, [250.0, shore(250.0) + 8.0], 640.0, 1, ink_color);
    pine(cx, ink, [420.0, shore(420.0) + 8.0], 450.0, 2, ink_color);
    pine(cx, ink, [118.0, shore(118.0) + 8.0], 380.0, 3, ink_color);
    reeds(cx, ink, ink_color);
    for (n, (at, span)) in [
        ([1180.0, 470.0], 30.0),
        ([1250.0, 430.0], 24.0),
        ([1305.0, 500.0], 20.0),
        ([1120.0, 540.0], 18.0),
        ([1385.0, 455.0], 15.0),
    ]
    .into_iter()
    .enumerate()
    {
        bird(cx, ink, at, span, n as u32, ink_color);
    }

    // The light on the water under the sun.
    let highlights = add_clear(cx, picture, ink, "Highlights")?;
    let mut y = HORIZON + 6.0;
    let mut n = 0;
    while y < height as f32 - 10.0 {
        let near = (y - HORIZON) / (height as f32 - HORIZON);
        let half = 18.0 + near * 150.0 * (0.4 + rand(n, 61));
        let x = sun_x + (rand(n, 62) - 0.5) * (20.0 + near * 220.0);
        let color = mix3(rgb(0xFF_C98C), rgb(0xFF_EBC4), rand(n, 63));
        stroke(
            cx,
            highlights,
            Tip {
                opacity: 0.85 - near * 0.4,
                ..pen(2.0 + near * 7.0)
            },
            color,
            &curve([x - half, y], [x, y - 1.0], [x + half, y], 10),
            "Glow",
        );
        y += 4.0 + near * near * 40.0 + rand(n, 64) * 6.0;
        n += 1;
    }
    blend(cx, highlights, BlendMode::AddGlow);
    Some((picture, highlights, ink))
}

/// A pine in ink standing at `foot`, `height` tall.
fn pine(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    foot: [f32; 2],
    height: f32,
    seed: u32,
    color: [f32; 3],
) {
    let top = [foot[0] + (rand(0, seed) - 0.5) * 20.0, foot[1] - height];
    let lean = |t: f32| foot[0] + (top[0] - foot[0]) * t + (t * 3.0).sin() * 4.0;
    // The trunk, thick at the foot.
    for (reach, size) in [
        (0.55, height / 38.0),
        (0.85, height / 60.0),
        (0.97, height / 110.0),
    ] {
        let points: Vec<[f32; 2]> = (0..=20)
            .map(|step| {
                let t = step as f32 / 20.0 * reach;
                [lean(t), foot[1] - height * t]
            })
            .collect();
        stroke(cx, layer, marker(size, 1.0, 1.0), color, &points, "G-pen");
    }
    // Branches, longer lower down, drooping, with needles under them.
    let count = (height / 15.0) as u32;
    for index in 0..count {
        let t = 0.12 + 0.86 * index as f32 / count as f32;
        let y = foot[1] - height * t;
        let x = lean(t);
        let reach = height * 0.24 * (1.0 - t).powf(0.85) + 10.0;
        for side in [-1.0_f32, 1.0] {
            let n = index * 2 + u32::from(side > 0.0);
            let length = reach * (0.7 + 0.5 * rand(n, seed + 10));
            let lift = (rand(n, seed + 11) - 0.3) * length * 0.25;
            let end = [x + side * length, y + length * 0.2 - lift];
            let points = curve(
                [x, y],
                [x + side * length * 0.5, y - length * 0.06],
                end,
                14,
            );
            stroke(
                cx,
                layer,
                pen(3.0 + 7.0 * (1.0 - t)),
                color,
                &points,
                "G-pen",
            );
            // Needles hanging from the branch, in one zigzag of the pen
            // down and up along it, and a shorter one over it.
            for (pass, (reach, over)) in [(1.0_f32, false), (0.45, true)].into_iter().enumerate() {
                let steps = (length / 4.5) as usize + 2;
                let zigzag: Vec<[f32; 2]> = (0..=steps * 2)
                    .map(|k| {
                        let s = (k / 2) as f32 / steps as f32;
                        let at = points[((s * 14.0).round() as usize).min(14)];
                        if k % 2 == 0 {
                            at
                        } else {
                            let wobble = rand(k as u32, n * 7 + seed + pass as u32);
                            let drop =
                                (10.0 + 24.0 * (1.0 - s)) * (1.0 - t * 0.55) * (0.6 + 0.6 * wobble);
                            let drop = drop * reach * if over { -1.0 } else { 1.0 };
                            [at[0] + side * drop * 0.35, at[1] + drop]
                        }
                    })
                    .collect();
                stroke(
                    cx,
                    layer,
                    pen(2.0 + 2.5 * (1.0 - t)),
                    color,
                    &zigzag,
                    "G-pen",
                );
            }
        }
    }
}

/// Reeds and grass along the shore.
fn reeds(cx: &mut AppletContext<'_>, layer: EntityId, color: [f32; 3]) {
    for n in 0..90 {
        let x = 560.0 + rand(n, 71).powf(0.8) * 640.0;
        let foot = shore(x) + 6.0;
        if foot > DUSK[1] as f32 + 20.0 {
            continue;
        }
        let tall = 30.0 + rand(n, 72) * 90.0 * (1.0 - (x - 560.0) / 900.0);
        let bend = (rand(n, 73) - 0.35) * tall * 0.5;
        stroke(
            cx,
            layer,
            pen(2.0 + rand(n, 74) * 2.5),
            color,
            &curve(
                [x, foot],
                [x + bend * 0.2, foot - tall * 0.6],
                [x + bend, foot - tall],
                10,
            ),
            "G-pen",
        );
    }
}

/// A bird in flight: two wings from its body at `at`, `span` wide.
fn bird(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    at: [f32; 2],
    span: f32,
    seed: u32,
    color: [f32; 3],
) {
    let lift = span * (0.25 + rand(seed, 81) * 0.25);
    for side in [-1.0_f32, 1.0] {
        let tip = [at[0] + side * span, at[1] - lift * 0.4];
        let points = curve(at, [at[0] + side * span * 0.45, at[1] - lift], tip, 10);
        stroke(cx, layer, pen(span / 7.0 + 1.0), color, &points, "G-pen");
    }
}

/// A flattened copy of `picture`, as straight RGBA8, for a file.
pub(super) fn flattened(arena: &Arena, picture: EntityId) -> Option<RasterTile2D> {
    sue_paint::composite::flatten(
        arena,
        picture,
        sue_paint::composite::RenderOptions::default(),
    )
}

// ----- Shapes in ink -------------------------------------------------------------

/// Points around the ellipse at `c` of radii `r`, from `from` turns
/// through `sweep` turns (1 is all the way round).
pub(super) fn ellipse(
    c: [f32; 2],
    r: [f32; 2],
    from: f32,
    sweep: f32,
    steps: usize,
) -> Vec<[f32; 2]> {
    (0..=steps)
        .map(|step| {
            let a = (from + sweep * step as f32 / steps as f32) * std::f32::consts::TAU;
            [c[0] + a.cos() * r[0], c[1] + a.sin() * r[1]]
        })
        .collect()
}

/// Fills the ellipse at `c` of radii `r` with a hard marker, row by row
/// as a hand would hatch it.
pub(super) fn fill_ellipse(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    c: [f32; 2],
    r: [f32; 2],
    color: [f32; 3],
) {
    let size = (r[1] / 4.0).clamp(4.0, 14.0);
    let rows = ((2.0 * r[1]) / (size * 0.5)).ceil() as usize;
    let mut zigzag = Vec::new();
    for row in 0..=rows {
        let y = -r[1] + 2.0 * r[1] * row as f32 / rows as f32;
        let half = r[0] * (1.0 - (y / r[1]).powi(2)).max(0.0).sqrt() - size * 0.4;
        let half = half.max(0.0);
        let (a, b) = ([c[0] - half, c[1] + y], [c[0] + half, c[1] + y]);
        if row % 2 == 0 {
            zigzag.extend([a, b]);
        } else {
            zigzag.extend([b, a]);
        }
    }
    stroke(cx, layer, marker(size, 1.0, 1.0), color, &zigzag, "Fill");
}

// ----- The comic page ------------------------------------------------------------

/// The comic page's size.
pub(super) const PAGE: [u32; 2] = [1200, 1700];

const INK: [f32; 3] = [0.06, 0.06, 0.07];

/// A layer of `class` holding `pixels`, right above `below`, with
/// `properties`, as Sue Paint's comic tools make it.
fn drawn_layer(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    below: EntityId,
    name: &str,
    class: &str,
    pixels: Vec<u8>,
    properties: Vec<(&str, sue_core::Value)>,
) -> Option<EntityId> {
    let [width, height] = PAGE;
    let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).ok()?;
    let mut entity = sue_core::Entity::new(name, raster).with_class(class);
    for (key, value) in properties {
        entity.properties_mut().set(key, value);
    }
    let id = entity.id();
    let spawn = doc::landed(&cx.world.arena, picture, Some(below), entity);
    cx.apply(ArenaEdit(Batch::new(format!("New {name}")).then(spawn)))
        .ok()?;
    Some(id)
}

/// A text layer saying `words` centered on `at`, as the Text tool makes
/// it.
fn text_layer(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    below: EntityId,
    words: &str,
    at: [f32; 2],
    size: f32,
) -> Option<EntityId> {
    use sue_core::Value;
    use sue_type::raster::{Justify, TextSpec, TextStyle, draw_text};
    let [width, height] = PAGE;
    let mut pixels = vec![0_u8; (width * height * 4) as usize];
    let spec = TextSpec {
        text: words,
        font: "",
        size,
        rgb: [12, 12, 14],
        at,
        center: true,
        vertical: false,
        tracking: 0.0,
        leading: 0.0,
        justify: Justify::Middle,
        path: &[],
        ruby: &[],
        style: TextStyle::default(),
    };
    let covered = draw_text(&mut pixels, width, height, &spec);
    let area = covered.map_or_else(String::new, |[x0, y0, x1, y1]| {
        format!("{x0},{y0},{x1},{y1}")
    });
    let name: String = words
        .lines()
        .next()
        .unwrap_or(words)
        .chars()
        .take(24)
        .collect();
    drawn_layer(
        cx,
        picture,
        below,
        &name,
        doc::TEXT,
        pixels,
        vec![
            ("text.content", Value::from(words.to_owned())),
            ("text.font", Value::from(String::new())),
            ("text.size", Value::from(f64::from(size))),
            (
                "text.color",
                Value::Color(sue_core::Color::srgb8(12, 12, 14)),
            ),
            ("text.x", Value::from(f64::from(at[0]))),
            ("text.y", Value::from(f64::from(at[1]))),
            ("text.center", Value::from(true)),
            ("text.vertical", Value::from(false)),
            ("text.tracking", Value::from(0.0)),
            ("text.leading", Value::from(0.0)),
            ("text.path", Value::from(String::new())),
            ("text.justify", Value::from("middle")),
            ("text.ruby", Value::from(String::new())),
            ("text.box", Value::from(area)),
            ("text.bold", Value::from(false)),
            ("text.italic", Value::from(false)),
            ("text.underline", Value::from(false)),
            ("text.strike", Value::from(false)),
        ],
    )
}

/// Fills the triangle `a`, `b`, `c` with a marker of `size`.
fn fill_triangle(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    [a, b, c]: [[f32; 2]; 3],
    size: f32,
    color: [f32; 3],
) {
    let long = (b[0] - a[0])
        .hypot(b[1] - a[1])
        .max((c[0] - a[0]).hypot(c[1] - a[1]));
    let steps = ((long / (size * 0.45)).ceil() as usize).max(2);
    let zigzag: Vec<[f32; 2]> = (0..=steps)
        .flat_map(|k| {
            let t = k as f32 / steps as f32;
            let lerp =
                |p: [f32; 2], q: [f32; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            [lerp(a, b), lerp(a, c)]
        })
        .collect();
    stroke(cx, layer, marker(size, 1.0, 1.0), color, &zigzag, "Fill");
}

/// A round dot of radius `r`.
fn dot(cx: &mut AppletContext<'_>, layer: EntityId, c: [f32; 2], r: f32, color: [f32; 3]) {
    stroke(
        cx,
        layer,
        marker(r * 2.0, 1.0, 1.0),
        color,
        &[c, [c[0] + 0.5, c[1]]],
        "Fill",
    );
}

/// Spiky hair over a head at `head` of radius `r`, in one zigzag.
fn hair(cx: &mut AppletContext<'_>, layer: EntityId, head: [f32; 2], r: f32, line: f32) {
    let spikes = 9;
    let mut zigzag = Vec::new();
    for k in 0..=spikes * 2 {
        let a = (-152.0 + 124.0 * k as f32 / (spikes * 2) as f32).to_radians();
        let out = if k % 2 == 0 {
            0.98
        } else {
            1.38 + 0.1 * rand(k, 401)
        };
        let lean = if k % 2 == 0 { 0.0 } else { 0.1 };
        zigzag.push([
            head[0] + (a + lean).cos() * r * out,
            head[1] + (a + lean).sin() * r * out,
        ]);
    }
    stroke(cx, layer, pen(line), INK, &zigzag, "G-pen");
}

/// The child, drawn small with a big head, `tall` pixels high standing
/// at `foot`, one hand at `reach`.
fn kid(cx: &mut AppletContext<'_>, layer: EntityId, foot: [f32; 2], tall: f32, reach: [f32; 2]) {
    let hr = tall * 0.2;
    let head = [foot[0], foot[1] - tall + hr * 1.3];
    let line = (tall / 40.0).max(3.0);
    stroke(
        cx,
        layer,
        pen(line),
        INK,
        &ellipse(head, [hr, hr], 0.0, 1.02, 48),
        "G-pen",
    );
    hair(cx, layer, head, hr, line);
    for side in [-1.0_f32, 1.0] {
        dot(
            cx,
            layer,
            [head[0] + side * hr * 0.38, head[1] + hr * 0.05],
            hr * 0.12,
            INK,
        );
    }
    stroke(
        cx,
        layer,
        pen(line * 0.8),
        INK,
        &curve(
            [head[0] - hr * 0.2, head[1] + hr * 0.45],
            [head[0], head[1] + hr * 0.62],
            [head[0] + hr * 0.2, head[1] + hr * 0.45],
            8,
        ),
        "G-pen",
    );
    // The shirt, dark, and the legs.
    let neck = [head[0], head[1] + hr];
    let hip = foot[1] - tall * 0.28;
    let top_w = tall * 0.13;
    let low_w = tall * 0.16;
    fill_triangle(
        cx,
        layer,
        [
            [neck[0] - top_w, neck[1]],
            [neck[0] + top_w, neck[1]],
            [neck[0] - low_w, hip],
        ],
        line * 2.0,
        INK,
    );
    fill_triangle(
        cx,
        layer,
        [
            [neck[0] + top_w, neck[1]],
            [neck[0] + low_w, hip],
            [neck[0] - low_w, hip],
        ],
        line * 2.0,
        INK,
    );
    for side in [-1.0_f32, 1.0] {
        let knee = [foot[0] + side * tall * 0.07, hip + tall * 0.14];
        let ankle = [foot[0] + side * tall * 0.1, foot[1] - line];
        stroke(
            cx,
            layer,
            marker(line * 1.6, 1.0, 1.0),
            INK,
            &[[foot[0] + side * low_w * 0.5, hip], knee, ankle],
            "G-pen",
        );
        dot(
            cx,
            layer,
            [ankle[0] + side * tall * 0.03, foot[1] - line],
            tall * 0.035,
            INK,
        );
    }
    // One arm up to `reach`, the other down.
    let shoulder = [neck[0] + top_w * 0.8, neck[1] + tall * 0.03];
    let elbow = [
        (shoulder[0] + reach[0]) / 2.0 + tall * 0.06,
        (shoulder[1] + reach[1]) / 2.0,
    ];
    stroke(
        cx,
        layer,
        marker(line * 1.5, 1.0, 1.0),
        INK,
        &[shoulder, elbow, reach],
        "G-pen",
    );
    dot(cx, layer, reach, line * 1.6, INK);
    let other = [neck[0] - top_w * 0.8, neck[1] + tall * 0.03];
    stroke(
        cx,
        layer,
        marker(line * 1.5, 1.0, 1.0),
        INK,
        &[
            other,
            [other[0] - tall * 0.1, other[1] + tall * 0.12],
            [other[0] - tall * 0.12, other[1] + tall * 0.24],
        ],
        "G-pen",
    );
}

/// Pip the black cat, sitting with its middle at `c`, `size` its body's
/// half width, facing right when `facing` is 1 and left when -1.
fn cat(cx: &mut AppletContext<'_>, layer: EntityId, c: [f32; 2], size: f32, facing: f32) {
    fill_ellipse(cx, layer, c, [size, size * 0.62], INK);
    let head = [c[0] + facing * size * 0.8, c[1] - size * 0.62];
    let hr = size * 0.48;
    fill_ellipse(cx, layer, head, [hr, hr * 0.88], INK);
    for side in [-1.0_f32, 1.0] {
        let base = head[0] + side * hr * 0.55;
        fill_triangle(
            cx,
            layer,
            [
                [base - hr * 0.38, head[1] - hr * 0.45],
                [base + hr * 0.38, head[1] - hr * 0.45],
                [base + side * hr * 0.15, head[1] - hr * 1.35],
            ],
            (size / 10.0).max(3.0),
            INK,
        );
        // White eyes, looking where it faces.
        let eye = [
            head[0] + side * hr * 0.36 + facing * hr * 0.12,
            head[1] - hr * 0.05,
        ];
        fill_ellipse(cx, layer, eye, [hr * 0.17, hr * 0.23], [1.0; 3]);
        fill_ellipse(
            cx,
            layer,
            [eye[0] + facing * hr * 0.05, eye[1]],
            [hr * 0.06, hr * 0.15],
            INK,
        );
    }
    let back = [c[0] - facing * size * 0.9, c[1] + size * 0.2];
    stroke(
        cx,
        layer,
        pen(size / 5.0),
        INK,
        &curve(
            back,
            [back[0] - facing * size * 1.1, back[1] - size * 0.1],
            [back[0] - facing * size * 0.7, back[1] - size * 1.2],
            14,
        ),
        "G-pen",
    );
}

/// A kite whose middle is at `c`, `size` tall, its tail hanging along
/// `tail`.
fn kite(
    cx: &mut AppletContext<'_>,
    layer: EntityId,
    c: [f32; 2],
    size: f32,
    tilt: f32,
    tail: &[[f32; 2]],
) {
    let (sin, cos) = tilt.to_radians().sin_cos();
    let at = |x: f32, y: f32| [c[0] + x * cos - y * sin, c[1] + x * sin + y * cos];
    let (w, h) = (size * 0.36, size * 0.5);
    let corners = [
        at(0.0, -h),
        at(w, -h * 0.3),
        at(0.0, h),
        at(-w, -h * 0.3),
        at(0.0, -h),
    ];
    let line = pen((size / 30.0).max(2.5));
    stroke(cx, layer, line, INK, &corners, "G-pen");
    stroke(
        cx,
        layer,
        pen(2.0),
        INK,
        &[at(0.0, -h), at(0.0, h)],
        "G-pen",
    );
    stroke(
        cx,
        layer,
        pen(2.0),
        INK,
        &[at(-w, -h * 0.3), at(w, -h * 0.3)],
        "G-pen",
    );
    // Two of its four parts dark, as a kite's two colors.
    let cross = at(0.0, -h * 0.3);
    let size_fill = (size / 14.0).max(3.0);
    for (a, b, c) in [
        (at(0.0, -h), at(-w, -h * 0.3), cross),
        (at(0.0, h), at(w, -h * 0.3), cross),
    ] {
        let steps = 14;
        let zigzag: Vec<[f32; 2]> = (0..=steps)
            .flat_map(|k| {
                let t = k as f32 / steps as f32;
                let lerp =
                    |p: [f32; 2], q: [f32; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                [lerp(a, b), lerp(a, c)]
            })
            .collect();
        stroke(cx, layer, marker(size_fill, 1.0, 1.0), INK, &zigzag, "Fill");
    }
    if tail.len() > 1 {
        let mut path = vec![at(0.0, h)];
        path.extend_from_slice(tail);
        stroke(cx, layer, pen(2.5), INK, &path, "G-pen");
        for point in tail.iter().skip(1).step_by(2) {
            let s = size * 0.07;
            let bow = [
                [point[0] - s, point[1] - s * 0.6],
                [point[0] + s, point[1] + s * 0.6],
                [point[0] + s, point[1] - s * 0.6],
                [point[0] - s, point[1] + s * 0.6],
                [point[0] - s, point[1] - s * 0.6],
            ];
            stroke(cx, layer, pen(2.5), INK, &bow, "G-pen");
        }
    }
}

/// A round tree: a trunk and a scalloped crown at `crown` of radii `r`.
fn tree(cx: &mut AppletContext<'_>, layer: EntityId, foot: [f32; 2], crown: [f32; 2], r: [f32; 2]) {
    for side in [-1.0_f32, 1.0] {
        stroke(
            cx,
            layer,
            pen(5.0),
            INK,
            &curve(
                [foot[0] + side * 16.0, foot[1]],
                [foot[0] + side * 8.0, (foot[1] + crown[1]) / 2.0],
                [crown[0] + side * 10.0, crown[1] + r[1] * 0.6],
                10,
            ),
            "G-pen",
        );
    }
    let bumps = 11;
    let mut outline = Vec::new();
    for k in 0..bumps {
        let a0 = k as f32 / bumps as f32;
        let a1 = (k as f32 + 1.0) / bumps as f32;
        let mid = (a0 + a1) / 2.0 * std::f32::consts::TAU;
        let p0 = [
            crown[0] + (a0 * std::f32::consts::TAU).cos() * r[0],
            crown[1] + (a0 * std::f32::consts::TAU).sin() * r[1],
        ];
        let p1 = [
            crown[0] + (a1 * std::f32::consts::TAU).cos() * r[0],
            crown[1] + (a1 * std::f32::consts::TAU).sin() * r[1],
        ];
        let bulge = [
            crown[0] + mid.cos() * r[0] * 1.28,
            crown[1] + mid.sin() * r[1] * 1.28,
        ];
        outline.extend(curve(p0, bulge, p1, 8));
    }
    stroke(cx, layer, pen(5.0), INK, &outline, "G-pen");
    // A few leaf marks inside.
    for k in 0..14 {
        let a = rand(k, 301) * std::f32::consts::TAU;
        let d = rand(k, 302).sqrt() * 0.75;
        let p = [crown[0] + a.cos() * r[0] * d, crown[1] + a.sin() * r[1] * d];
        stroke(
            cx,
            layer,
            pen(3.0),
            INK,
            &curve(p, [p[0] + 8.0, p[1] - 8.0], [p[0] + 18.0, p[1] - 2.0], 6),
            "G-pen",
        );
    }
}

/// The comic page: four panels in frame borders, inked drawings, a tone
/// for the sky, balloons and words. Returns the page.
pub(super) fn comic(cx: &mut AppletContext<'_>) -> Option<EntityId> {
    use sue_core::Value;
    use sue_paint::manga;
    let [width, height] = PAGE;
    let (edit, page) = doc::create(&NewPicture {
        name: "The Kite".to_owned(),
        width,
        height,
        dpi: 300.0,
        ..NewPicture::default()
    })
    .ok()?;
    cx.apply(ArenaEdit(edit)).ok()?;
    let layers = stack(&cx.world.arena, page);
    let (paper, ink) = (*layers.first()?, *layers.last()?);
    rename(cx, ink, "Ink");

    let hill1 = |x: f32| 560.0 - 150.0 * (1.0 - ((x - 520.0) / 620.0).powi(2)).max(0.0);
    let hill4 = |x: f32| 1580.0 - 90.0 * (1.0 - ((x - 420.0) / 700.0).powi(2)).max(0.0);
    // The tone: the sky of the first and last panels, lighter low down.
    let crown = ([890.0_f32, 250.0_f32], [120.0_f32, 95.0_f32]);
    let tone_pixels = pixels(width, height, |x, y| {
        let in_one = y < 600.0 && y < hill1(x) && {
            let (dx, dy) = (
                (x - crown.0[0]) / (crown.1[0] * 1.3),
                (y - crown.0[1]) / (crown.1[1] * 1.3),
            );
            dx * dx + dy * dy > 1.0
        };
        let in_four = y > 1178.0 && y < hill4(x);
        if !(in_one || in_four) {
            return [0.0; 4];
        }
        let top = if in_one { 70.0 } else { 1178.0 };
        let v = 0.55 + 0.4 * ((y - top) / 450.0).clamp(0.0, 1.0);
        [v, v, v, 1.0]
    });
    let tone = add_pixels(cx, page, paper, "Sky Tone", tone_pixels)?;
    for (key, value) in [
        (sue_paint::effects::TONE, Value::from(true)),
        (sue_paint::effects::TONE_LINES, Value::from(32.0)),
    ] {
        let _ = cx.apply(ArenaEdit(doc::set(tone, key, value)));
    }

    // Panel 1: the hill, the tree with the kite caught in it, the child.
    let ground: Vec<[f32; 2]> = (0..=40)
        .map(|k| {
            let x = 60.0 + 1080.0 * k as f32 / 40.0;
            [x, hill1(x)]
        })
        .collect();
    stroke(cx, ink, pen(5.0), INK, &ground, "G-pen");
    tree(cx, ink, [890.0, hill1(890.0) + 4.0], crown.0, crown.1);
    kite(
        cx,
        ink,
        [835.0, 200.0],
        70.0,
        -20.0,
        &[
            [838.0, 250.0],
            [846.0, 285.0],
            [842.0, 320.0],
            [850.0, 355.0],
        ],
    );
    kid(
        cx,
        ink,
        [330.0, hill1(330.0) + 4.0],
        140.0,
        [372.0, hill1(330.0) - 150.0],
    );
    cat(cx, ink, [420.0, hill1(420.0) - 12.0], 20.0, 1.0);
    for k in 0..8 {
        let x = 120.0 + k as f32 * 125.0 + rand(k, 311) * 40.0;
        let y = hill1(x) + 30.0 + rand(k, 312) * 25.0;
        stroke(
            cx,
            ink,
            pen(3.0),
            INK,
            &curve([x, y], [x + 6.0, y - 10.0], [x + 14.0, y - 14.0], 5),
            "G-pen",
        );
    }

    // Panel 2: the child looking up, worried.
    let head = [325.0, 990.0];
    let hr = 120.0;
    stroke(
        cx,
        ink,
        pen(7.0),
        INK,
        &ellipse(head, [hr, hr * 1.02], 0.0, 1.02, 90),
        "G-pen",
    );
    hair(cx, ink, head, hr, 7.0);
    for side in [-1.0_f32, 1.0] {
        let eye = [head[0] + side * 44.0, head[1] - 8.0];
        fill_ellipse(cx, ink, eye, [14.0, 21.0], INK);
        fill_ellipse(cx, ink, [eye[0] - 4.0, eye[1] - 9.0], [4.0, 5.0], [1.0; 3]);
        stroke(
            cx,
            ink,
            pen(6.0),
            INK,
            &curve(
                [eye[0] - side * 22.0, eye[1] - 50.0],
                [eye[0], eye[1] - 46.0],
                [eye[0] + side * 22.0, eye[1] - 34.0],
                8,
            ),
            "G-pen",
        );
    }
    stroke(
        cx,
        ink,
        pen(5.0),
        INK,
        &ellipse([head[0], head[1] + 62.0], [12.0, 15.0], 0.0, 1.02, 24),
        "G-pen",
    );
    for side in [-1.0_f32, 1.0] {
        for k in 0..3 {
            let x = head[0] + side * (64.0 + k as f32 * 9.0);
            stroke(
                cx,
                ink,
                pen(3.0),
                INK,
                &[[x, head[1] + 26.0], [x - side * 5.0, head[1] + 40.0]],
                "G-pen",
            );
        }
        stroke(
            cx,
            ink,
            pen(6.0),
            INK,
            &curve(
                [head[0] + side * 40.0, head[1] + hr * 0.95],
                [head[0] + side * 52.0, 1130.0],
                [head[0] + side * 200.0, 1160.0],
                10,
            ),
            "G-pen",
        );
    }
    stroke(
        cx,
        ink,
        pen(4.0),
        INK,
        &[
            [head[0] + 108.0, head[1] - 88.0],
            [head[0] + 98.0, head[1] - 62.0],
            [head[0] + 108.0, head[1] - 52.0],
            [head[0] + 118.0, head[1] - 62.0],
            [head[0] + 108.0, head[1] - 88.0],
        ],
        "G-pen",
    );

    // Panel 3: Pip on the branch, reaching for the kite's string.
    let branch = curve([590.0, 1000.0], [860.0, 900.0], [1140.0, 700.0], 40);
    let branch_y = |x: f32| {
        branch
            .windows(2)
            .find(|pair| pair[1][0] >= x)
            .map_or(700.0, |pair| {
                pair[0][1]
                    + (pair[1][1] - pair[0][1]) * (x - pair[0][0])
                        / (pair[1][0] - pair[0][0]).max(1e-3)
            })
    };
    stroke(cx, ink, marker(18.0, 1.0, 1.0), INK, &branch, "G-pen");
    for k in 0..4 {
        let x = 650.0 + k as f32 * 120.0;
        let y = branch_y(x);
        stroke(
            cx,
            ink,
            pen(4.0),
            INK,
            &curve([x, y], [x + 18.0, y - 40.0], [x + 50.0, y - 52.0], 8),
            "G-pen",
        );
        fill_ellipse(cx, ink, [x + 58.0, y - 58.0], [16.0, 8.0], INK);
    }
    let cat_x = 760.0;
    cat(cx, ink, [cat_x, branch_y(cat_x) - 40.0], 64.0, 1.0);
    let paw_from = [cat_x + 50.0, branch_y(cat_x) - 20.0];
    let paw = [935.0, 905.0];
    stroke(
        cx,
        ink,
        marker(12.0, 1.0, 1.0),
        INK,
        &curve(paw_from, [880.0, 870.0], paw, 10),
        "G-pen",
    );
    fill_ellipse(cx, ink, paw, [11.0, 9.0], INK);
    kite(
        cx,
        ink,
        [1010.0, 1030.0],
        160.0,
        15.0,
        &[[990.0, 1110.0], [1015.0, 1135.0], [995.0, 1150.0]],
    );
    stroke(
        cx,
        ink,
        pen(3.0),
        INK,
        &curve(
            [1022.0, 955.0],
            [960.0, 880.0],
            [990.0, branch_y(990.0) + 6.0],
            14,
        ),
        "G-pen",
    );

    // Panel 4: the kite up again, the child and Pip on the hill.
    let ground4: Vec<[f32; 2]> = (0..=40)
        .map(|k| {
            let x = 60.0 + 1080.0 * k as f32 / 40.0;
            [x, hill4(x)]
        })
        .collect();
    stroke(cx, ink, pen(5.0), INK, &ground4, "G-pen");
    let hand = [410.0, hill4(330.0) - 170.0];
    kid(cx, ink, [330.0, hill4(330.0) + 4.0], 200.0, hand);
    cat(cx, ink, [560.0, hill4(560.0) - 18.0], 30.0, 1.0);
    kite(
        cx,
        ink,
        [910.0, 1290.0],
        120.0,
        25.0,
        &[
            [895.0, 1365.0],
            [905.0, 1400.0],
            [895.0, 1435.0],
            [902.0, 1470.0],
            [890.0, 1505.0],
        ],
    );
    stroke(
        cx,
        ink,
        pen(3.0),
        INK,
        &curve(hand, [680.0, 1400.0], [905.0, 1300.0], 24),
        "G-pen",
    );

    // The frame borders: four panels, as the Frame Border tool lays them.
    let panels = vec![
        manga::rectangle([70.0, 70.0], [1130.0, 600.0]),
        manga::rectangle([70.0, 628.0], [575.0, 1150.0]),
        manga::rectangle([603.0, 628.0], [1130.0, 1150.0]),
        manga::rectangle([70.0, 1178.0], [1130.0, 1630.0]),
    ];
    let frame = drawn_layer(
        cx,
        page,
        ink,
        "Frame",
        manga::FRAME,
        manga::render_frames(&panels, width, height, 6.0, [255, 255, 255]),
        vec![
            (manga::PANELS, Value::from(manga::encode_panels(&panels))),
            (manga::BORDER, Value::from(6.0)),
            (manga::GUTTER, Value::from(28.0)),
        ],
    )?;

    // Balloons, and the words in them.
    let lines: [([f32; 4], [f32; 2], &str); 3] = [
        (
            [110.0, 650.0, 540.0, 800.0],
            [300.0, 840.0],
            "My kite is stuck\nup there again!",
        ),
        (
            [650.0, 655.0, 1010.0, 760.0],
            [800.0, 730.0],
            "Leave it to me.",
        ),
        (
            [100.0, 1192.0, 420.0, 1262.0],
            [290.0, 1284.0],
            "Thanks, Pip!",
        ),
    ];
    let mut shapes = vec![manga::Shape::Rounded([100.0, 96.0, 520.0, 170.0])];
    for (rect, to, _) in &lines {
        let middle = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        shapes.push(manga::Shape::Ellipse(*rect));
        shapes.push(manga::tail(middle, *to, 34.0));
    }
    let mut above = drawn_layer(
        cx,
        page,
        frame,
        "Balloon",
        manga::BALLOON,
        manga::render_balloons(&shapes, width, height, 4.0),
        vec![
            (manga::SHAPES, Value::from(manga::encode_shapes(&shapes))),
            (manga::LINE, Value::from(4.0)),
        ],
    )?;
    above = text_layer(
        cx,
        page,
        above,
        "Saturday, up on the hill.",
        [310.0, 133.0],
        30.0,
    )?;
    for (rect, _, words) in lines {
        let middle = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        above = text_layer(cx, page, above, words, middle, 34.0)?;
    }
    Some(page)
}

// ----- The animation -------------------------------------------------------------

/// The animation's size.
pub(super) const BALL: [u32; 2] = [1280, 720];
/// How many cels the bounce has.
pub(super) const CELS: usize = 12;
const FLOOR: f32 = 580.0;

/// Where the ball is on cel `index` and how it is squashed: its middle
/// and its radii.
fn ball_at(index: usize) -> ([f32; 2], [f32; 2]) {
    let r = 52.0;
    let t = index as f32 / CELS as f32;
    let x = 170.0 + 940.0 * t;
    // Two arcs, the second lower; the ball meets the floor at 0 and 6.
    let phase = (t * 2.0).fract();
    let high = if t < 0.5 { 330.0 } else { 250.0 };
    let lift = high * (1.0 - (2.0 * phase - 1.0).powi(2));
    let (sx, sy) = match index % 6 {
        0 => (1.32, 0.7),
        1 | 5 => (0.86, 1.18),
        _ => (1.0, 1.0),
    };
    let y = FLOOR - r * sy - lift;
    ([x, y], [r * sx, r * sy])
}

/// The animation: a ball bouncing across the floor in twelve cels on the
/// timeline, over a background. Returns the picture.
pub(super) fn bounce(cx: &mut AppletContext<'_>) -> Option<EntityId> {
    let [width, height] = BALL;
    let (picture, paper, first) = new_picture(cx, "Bouncing Ball", width, height)?;
    let background = add_pixels(
        cx,
        picture,
        paper,
        "Background",
        pixels(width, height, |x, y| {
            let wall = mix3(rgb(0xF6_F1E8), rgb(0xEC_E3D4), y / FLOOR);
            let floor = mix3(
                rgb(0xD9_CDBA),
                rgb(0xC9_BBA5),
                (y - FLOOR) / (height as f32 - FLOOR),
            );
            let light = 0.03 * (-((x - 640.0) / 500.0).powi(2)).exp();
            let color = if y < FLOOR { wall } else { floor }.map(|value| value + light);
            [color[0], color[1], color[2], 1.0]
        }),
    )?;
    let _ = background;
    rename(cx, first, "Floor Line");
    stroke(
        cx,
        first,
        pen(4.0),
        rgb(0x4A_4038),
        &[[40.0, FLOOR + 2.0], [width as f32 - 40.0, FLOOR - 2.0]],
        "Pencil",
    );
    // The cels, blank, on a new animation folder of the timeline.
    let blank = RasterTile2D::blank(width, height, PixelFormat::Rgba8).ok()?;
    let cels: Vec<(String, RasterTile2D)> =
        (1..=CELS).map(|n| (n.to_string(), blank.clone())).collect();
    let (edit, _) = sue_paint::anim::import_cels(
        &cx.world.arena,
        picture,
        Some(first),
        "Ball",
        cels,
        12.0,
        "New Animation Cels",
    )
    .ok()?;
    cx.apply(ArenaEdit(edit)).ok()?;
    let ids: Vec<EntityId> = doc::layers(&cx.world.arena, picture)
        .into_iter()
        .filter(|info| info.name.parse::<usize>().is_ok())
        .map(|info| info.id)
        .collect();
    for (index, cel) in ids.into_iter().enumerate().take(CELS) {
        let (c, r) = ball_at(index);
        // Its shadow on the floor, smaller the higher it is.
        let height_off = (FLOOR - (c[1] + r[1])).max(0.0);
        let spread = 60.0 * (1.0 - height_off / 500.0);
        stroke(
            cx,
            cel,
            airbrush(26.0, 0.35 * (1.0 - height_off / 450.0)),
            rgb(0x5A_4E44),
            &[[c[0] - spread, FLOOR + 6.0], [c[0] + spread, FLOOR + 6.0]],
            "Airbrush",
        );
        fill_ellipse(cx, cel, c, r, rgb(0xE8_5A3F));
        // Its shade, low on the far side, and a light near the top.
        let shade: Vec<[f32; 2]> = ellipse(c, [r[0] * 0.72, r[1] * 0.72], 0.02, 0.38, 20);
        stroke(
            cx,
            cel,
            marker(r[1] * 0.42, 0.6, 0.6),
            rgb(0xB0_3A2C),
            &shade,
            "Brush",
        );
        stroke(
            cx,
            cel,
            marker(r[1] * 0.28, 0.5, 0.85),
            rgb(0xFF_C2A8),
            &ellipse(c, [r[0] * 0.55, r[1] * 0.55], 0.6, 0.12, 8),
            "Brush",
        );
        stroke(
            cx,
            cel,
            pen(5.0),
            rgb(0x3A_2420),
            &ellipse(c, r, 0.0, 1.02, 60),
            "G-pen",
        );
        // Speed lines behind it while it flies.
        if index % 6 != 0 {
            for k in 0..3 {
                let dy = (k as f32 - 1.0) * r[1] * 0.5;
                let back = c[0] - r[0] - 14.0;
                stroke(
                    cx,
                    cel,
                    pen(3.0),
                    rgb(0x8A_7A6C),
                    &[[back - 50.0 + k as f32 * 8.0, c[1] + dy], [back, c[1] + dy]],
                    "G-pen",
                );
            }
        }
    }
    Some(picture)
}

// ----- The figure study ----------------------------------------------------------

/// The figure study's size.
pub(super) const POSE: [u32; 2] = [1600, 1200];

/// A picture for a posed 3D figure.
pub(super) fn pose_study(cx: &mut AppletContext<'_>) -> Option<EntityId> {
    let [width, height] = POSE;
    new_picture(cx, "Pose Study", width, height).map(|(picture, _, _)| picture)
}

/// Construction lines over the figure drawn on `figure` (its rendered
/// pixels): the head, the line of action, the shoulders and hips and the
/// ground, in a blue pencil on a new layer Sketch. Returns that layer.
pub(super) fn sketch_over(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    figure: EntityId,
) -> Option<EntityId> {
    let (rows, height) = {
        let raster = doc::raster(&cx.world.arena, figure)?;
        let (width, height) = (raster.width() as usize, raster.height() as usize);
        let bytes = raster.bytes()?;
        let solid = |x: usize, y: usize| bytes[(y * width + x) * 4 + 3] > 60;
        // Each row's leftmost and rightmost solid pixel.
        let rows: Vec<Option<(f32, f32)>> = (0..height)
            .map(|y| {
                let left = (0..width).find(|&x| solid(x, y))?;
                let right = (0..width).rev().find(|&x| solid(x, y))?;
                Some((left as f32, right as f32))
            })
            .collect();
        (rows, height)
    };
    let top = rows.iter().position(Option::is_some)? as f32;
    let bottom = rows.iter().rposition(Option::is_some)? as f32;
    let tall = bottom - top;
    let row = |t: f32| rows[((top + tall * t) as usize).min(height - 1)];
    let middle = |t: f32| row(t).map(|(l, r)| (l + r) / 2.0);
    let sketch = {
        let below = stack(&cx.world.arena, picture).last().copied()?;
        add_clear(cx, picture, below, "Sketch")?
    };
    let blue = rgb(0x2F_6FD6);
    let line = Tip {
        opacity: 0.85,
        ..pen(4.5)
    };
    // The head.
    let head_c = [middle(0.065)?, top + tall * 0.065];
    let head_r = tall * 0.065;
    stroke(
        cx,
        sketch,
        line,
        blue,
        &ellipse(head_c, [head_r * 0.9, head_r * 1.12], 0.1, 1.05, 40),
        "Pencil",
    );
    stroke(
        cx,
        sketch,
        line,
        blue,
        &[
            [head_c[0] - head_r * 0.9, head_c[1]],
            [head_c[0] + head_r * 0.9, head_c[1] + head_r * 0.1],
        ],
        "Pencil",
    );
    // The line of action, from the head down the body.
    let action: Vec<[f32; 2]> = [0.14, 0.3, 0.45, 0.6, 0.78, 0.97]
        .into_iter()
        .filter_map(|t| Some([middle(t)? + 14.0, top + tall * t]))
        .collect();
    if action.len() > 2 {
        stroke(
            cx,
            sketch,
            Tip { size: 6.0, ..line },
            blue,
            &manga_smooth(&action),
            "Pencil",
        );
    }
    // Shoulders and hips.
    for (t, inset) in [(0.2, 0.18), (0.5, 0.3)] {
        if let Some((l, r)) = row(t) {
            let pad = (r - l) * inset;
            let y = top + tall * t;
            stroke(
                cx,
                sketch,
                line,
                blue,
                &[[l + pad - 10.0, y + 6.0], [r - pad + 10.0, y - 6.0]],
                "Pencil",
            );
        }
    }
    // The ground under the feet, and a few strokes of its shadow.
    let (low_l, low_r) = (85..=100)
        .filter_map(|k| row(k as f32 / 100.0))
        .fold((f32::MAX, f32::MIN), |(l, r), (a, b)| (l.min(a), r.max(b)));
    let foot = [(low_l + low_r) / 2.0, bottom + 4.0];
    stroke(
        cx,
        sketch,
        line,
        blue,
        &ellipse(foot, [tall * 0.24, tall * 0.04], 0.02, 1.0, 50),
        "Pencil",
    );
    for k in 0..6 {
        let x = foot[0] - tall * 0.16 + k as f32 * tall * 0.055;
        stroke(
            cx,
            sketch,
            Tip {
                opacity: 0.6,
                ..pen(3.0)
            },
            blue,
            &[
                [x, foot[1] + tall * 0.02],
                [x + tall * 0.04, foot[1] - tall * 0.01],
            ],
            "Pencil",
        );
    }
    Some(sketch)
}

/// `points` joined by a smooth curve.
fn manga_smooth(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    sue_paint::manga::smooth_open(points, 10)
}
