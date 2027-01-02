//! The GPU's drag preview of a 3D layer against the software's quick
//! drawing it stands in for: the silhouette (how much is covered and
//! where its middle lies) and the shading inside it, for a body, a hand
//! and shapes, with shadows, the floor shadow, fog and lines. Each test
//! passes when this machine has no GPU. With `SUE_GPU3D_SHOTS` set to a
//! folder, each scene is also written there as a picture: the GPU's
//! preview as it is shown (with the shading in hollows the quick drawing
//! leaves out), the software's quick drawing and its fine drawing side
//! by side, over white.

use std::sync::{Mutex, OnceLock};

use sue_core::Entity;
use sue_platform::{CanvasGpu, GpuCanvas, GpuContext};

use super::gpu::layer_mesh;
use super::{Placement, View3D, draw, render_model};
use crate::figure::{self, Kind};

struct TestGpu {
    _gpu: GpuContext,
    canvas: GpuCanvas,
}

static GPU: OnceLock<Mutex<Option<TestGpu>>> = OnceLock::new();

/// Runs `work` on the test GPU, or says there is none.
fn with_gpu<R>(work: impl FnOnce(&mut GpuCanvas) -> R) -> Option<R> {
    let gpu = GPU.get_or_init(|| {
        Mutex::new(match GpuContext::headless_for_tests() {
            Ok(gpu) => {
                println!("3D preview on {}", gpu.adapter_label());
                let canvas = GpuCanvas::new(&gpu);
                Some(TestGpu { _gpu: gpu, canvas })
            }
            Err(error) => {
                println!("skipped on the GPU: no GPU adapter to test on ({error})");
                None
            }
        })
    });
    let mut gpu = gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    gpu.as_mut().map(|gpu| work(&mut gpu.canvas))
}

/// The GPU's preview of `model` over the whole `size` canvas, straight
/// RGBA; without the shading in hollows unless `hollows`.
fn gpu_preview(model: &Entity, view: &View3D, size: [u32; 2], hollows: bool) -> Option<Vec<u8>> {
    let mut mesh = layer_mesh(
        sue_core::EntityId::default(),
        model,
        view,
        size,
        &Placement::of(model),
    )
    .expect("a mesh");
    if !hollows {
        mesh.params[15][0] = 0.0;
        mesh.params[15][2] = 0.0;
    }
    with_gpu(|canvas| {
        let (key, source) = mesh.program;
        while !canvas
            .mesh_ready(key, source, mesh.solid.stride)
            .expect("the mesh program compiles")
        {
            std::thread::yield_now();
        }
        let mut out = vec![0_u8; (size[0] * size[1] * 4) as usize];
        let [x0, y0, x1, y1] = mesh.rect;
        if x1 <= x0 || y1 <= y0 {
            return out;
        }
        canvas
            .draw_mesh(
                key,
                &sue_platform::MeshJob {
                    rect: mesh.rect,
                    solid: 0,
                    stride: mesh.solid.stride,
                    vertices: &mesh.solid.vertices,
                    indices: &mesh.solid.indices,
                    guides: &mesh.solid.guides,
                    params: &mesh.params,
                    shadow: mesh.shadow,
                    relief: mesh
                        .solid
                        .relief
                        .as_ref()
                        .map(|(size, values)| (*size, values.as_slice())),
                    pages: &[],
                },
            )
            .expect("drawn");
        let drawn = canvas.read_mesh([x1 - x0, y1 - y0]).expect("read");
        let w = (x1 - x0) as usize;
        for y in y0..y1 {
            let from = (y - y0) as usize * w * 4;
            let to = ((y * size[0] + x0) * 4) as usize;
            out[to..to + w * 4].copy_from_slice(&drawn[from..from + w * 4]);
        }
        out
    })
}

/// The software's drawing of `model`, quick or fine.
fn software(model: &Entity, view: &View3D, size: [u32; 2], fast: bool) -> Vec<u8> {
    let view = View3D {
        fast,
        shrink: 1,
        ..*view
    };
    let buffers = render_model(model, &view, size, &Placement::of(model)).expect("drawn");
    draw(&buffers, &view)
        .and_then(|raster| raster.bytes().map(<[u8]>::to_vec))
        .expect("pixels")
}

/// How two drawings of the same model differ.
#[derive(Debug)]
struct Difference {
    /// How much alpha lies in one and not the other, as a share of the
    /// alpha in either (0 the same silhouette, 1 none shared).
    coverage: f32,
    /// How far apart the middles of their alpha lie, in pixels.
    middle: f32,
    /// The mean and the largest difference of a channel (0 to 255)
    /// where both are opaque.
    mean: f32,
    worst: u8,
    /// Where both are opaque, the share of pixels that differ by more
    /// than 24 in a channel.
    off: f32,
    /// The mean difference of alpha where either is neither clear nor
    /// opaque (the floor shadow, soft edges).
    faint: f32,
}

fn difference(a: &[u8], b: &[u8], width: usize) -> Difference {
    let (mut either, mut one) = (0.0_f64, 0.0_f64);
    let mut middles = [[0.0_f64; 3]; 2];
    let (mut sum, mut count, mut worst, mut off) = (0.0_f64, 0_usize, 0_u8, 0_usize);
    let (mut faint, mut faints) = (0.0_f64, 0_usize);
    for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
        let (x, y) = ((i % width) as f64, (i / width) as f64);
        for (k, pixel) in [p, q].into_iter().enumerate() {
            let alpha = f64::from(pixel[3]);
            middles[k][0] += alpha * x;
            middles[k][1] += alpha * y;
            middles[k][2] += alpha;
        }
        either += f64::from(p[3].max(q[3]));
        one += f64::from(p[3].abs_diff(q[3]));
        if (1..255).contains(&p[3]) || (1..255).contains(&q[3]) {
            faint += f64::from(p[3].abs_diff(q[3]));
            faints += 1;
        }
        if p[3] == 255 && q[3] == 255 {
            let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
            sum += f64::from(d);
            count += 1;
            worst = worst.max(d);
            if d > 24 {
                off += 1;
            }
        }
    }
    let middle = |m: [f64; 3]| [m[0] / m[2].max(1.0), m[1] / m[2].max(1.0)];
    let (ma, mb) = (middle(middles[0]), middle(middles[1]));
    Difference {
        coverage: (one / either.max(1.0)) as f32,
        middle: ((ma[0] - mb[0]).powi(2) + (ma[1] - mb[1]).powi(2)).sqrt() as f32,
        mean: (sum / count.max(1) as f64) as f32,
        worst,
        off: off as f32 / count.max(1) as f32,
        faint: (faint / faints.max(1) as f64) as f32,
    }
}

/// Writes the three drawings side by side over white when asked.
fn shoot(name: &str, size: [u32; 2], drawings: [&[u8]; 3]) {
    let Some(folder) = std::env::var_os("SUE_GPU3D_SHOTS") else {
        return;
    };
    let [w, h] = size.map(|v| v as usize);
    let gap = 8;
    let width = w * 3 + gap * 2;
    let mut out = vec![255_u8; width * h * 4];
    for (k, drawing) in drawings.iter().enumerate() {
        for y in 0..h {
            for x in 0..w {
                let p = &drawing[(y * w + x) * 4..(y * w + x) * 4 + 4];
                let a = f32::from(p[3]) / 255.0;
                let at = (y * width + k * (w + gap) + x) * 4;
                for c in 0..3 {
                    out[at + c] = (f32::from(p[c]) * a + 255.0 * (1.0 - a)).round() as u8;
                }
            }
        }
    }
    let png = sue_io::encode_png_rgba(width as u32, h as u32, &out).expect("a png");
    let path = std::path::Path::new(&folder).join(format!("{name}.png"));
    std::fs::create_dir_all(&folder).expect("the folder");
    std::fs::write(path, png).expect("written");
}

/// Compares the GPU's preview of `model` (without the shading in
/// hollows) with the software's quick drawing, and prints how the
/// preview as it is shown differs from the fine drawing; `None` without
/// a GPU.
fn compare(
    name: &str,
    model: &Entity,
    view: &View3D,
    size: [u32; 2],
) -> Option<(Difference, Difference)> {
    let gpu = gpu_preview(model, view, size, false)?;
    let shown = gpu_preview(model, view, size, true)?;
    let quick = software(model, view, size, true);
    let fine = software(model, view, size, false);
    shoot(name, size, [&shown, &quick, &fine]);
    let mut release = None;
    for (what, a) in [("shown", &shown), ("quick", &quick)] {
        let found = difference(a, &fine, size[0] as usize);
        println!(
            "{name:<16} {what} against fine: coverage {:.5}, middle {:.3} px, mean {:.3}, worst {}, over 24 {:.5}, faint {:.3}",
            found.coverage, found.middle, found.mean, found.worst, found.off, found.faint
        );
        release.get_or_insert(found);
    }
    let found = difference(&gpu, &quick, size[0] as usize);
    println!(
        "{name:<16} coverage {:.5}, middle {:.3} px, mean {:.3}, worst {}, over 24 {:.5}, faint {:.3}",
        found.coverage, found.middle, found.mean, found.worst, found.off, found.faint
    );
    Some((found, release?))
}

fn body() -> (Entity, View3D) {
    (figure::new_model("Body"), super::figure_view(Kind::Body))
}

fn hand() -> (Entity, View3D) {
    (
        figure::new_of("Hand", Kind::Hand),
        super::figure_view(Kind::Hand),
    )
}

fn shape(kind: usize) -> (Entity, View3D) {
    (
        Entity::empty("Shape", sue_model::class::MODEL).with_ext(super::shape(kind)),
        View3D {
            yaw: 30.0,
            pitch: 20.0,
            ..View3D::default()
        },
    )
}

/// The bounds: alpha in one drawing only, as a share of the alpha in
/// either; how far apart the middles of the silhouettes may
/// lie, in pixels; inside both, the mean difference of a channel (of
/// 255) and the share of pixels off by more than 24 (where a line or an
/// edge falls a pixel apart); the mean difference of alpha where either
/// is faint (the floor shadow).
const COVERAGE: f32 = 0.005;
const MIDDLE: f32 = 0.25;
const MEAN: f32 = 1.0;
const OFF: f32 = 0.002;
const FAINT: f32 = 4.0;
/// The mean difference of a channel inside the silhouette between the
/// preview as shown and the fine drawing that replaces it.
const RELEASE: f32 = 2.5;
/// The share of pixels inside the silhouette that letting go changes by
/// more than 24 in a channel (a line or an edge a pixel apart, a
/// speckle of shadow where the light grazes).
const RELEASE_OFF: f32 = 0.01;

fn check(name: &str, model: &Entity, view: &View3D, size: [u32; 2]) {
    let Some((found, release)) = compare(name, model, view, size) else {
        return;
    };
    // What letting go changes: the shading inside, as the fine drawing
    // has it (the quick drawing is off by 15 to 18 on average there).
    assert!(release.mean <= RELEASE, "{name}: {release:?}");
    assert!(release.off <= RELEASE_OFF, "{name}: {release:?}");
    assert!(found.coverage <= COVERAGE, "{name}: {found:?}");
    assert!(found.middle <= MIDDLE, "{name}: {found:?}");
    assert!(found.mean <= MEAN, "{name}: {found:?}");
    assert!(found.off <= OFF, "{name}: {found:?}");
    assert!(found.faint <= FAINT, "{name}: {found:?}");
}

#[test]
fn a_body_on_the_gpu_looks_as_the_quick_drawing() {
    let (model, view) = body();
    check("body", &model, &view, [800, 600]);
    check(
        "body-lines",
        &model,
        &View3D {
            style: 1,
            line_width: 3.0,
            ..view
        },
        [800, 600],
    );
    check(
        "body-shadows",
        &model,
        &View3D {
            shadows: true,
            floor: true,
            fog: 0.5,
            ..view
        },
        [800, 600],
    );
    check(
        "body-self-shadows",
        &model,
        &View3D {
            shadows: true,
            ..view
        },
        [800, 600],
    );
}

#[test]
fn a_hand_on_the_gpu_looks_as_the_quick_drawing() {
    let (model, view) = hand();
    check("hand", &model, &view, [800, 600]);
    check(
        "hand-shadows",
        &model,
        &View3D {
            shadows: true,
            floor: true,
            ..view
        },
        [800, 600],
    );
}

#[test]
fn shapes_on_the_gpu_look_as_the_quick_drawing() {
    let (cube, view) = shape(0);
    check(
        "cube-floor-only",
        &cube,
        &View3D {
            floor: true,
            shadows: false,
            light: -60.0,
            ..view
        },
        [640, 480],
    );
    for (kind, name) in [(0, "cube"), (1, "sphere"), (3, "cone")] {
        let (model, view) = shape(kind);
        check(name, &model, &view, [640, 480]);
        check(
            &format!("{name}-shadows"),
            &model,
            &View3D {
                shadows: true,
                line_width: 4.0,
                ..view
            },
            [640, 480],
        );
    }
}

#[test]
fn textured_metal_preview_matches_software_between_vertices() {
    use crate::model3d::{import, sample};
    use serde_json::json;

    let mut data: serde_json::Value = serde_json::from_slice(&sample::painted_gltf(false)).unwrap();
    let material = &mut data["materials"][0];
    material["pbrMetallicRoughness"]["metallicRoughnessTexture"] = json!({"index":0});
    material["pbrMetallicRoughness"]["roughnessFactor"] = json!(0.7);
    material["occlusionTexture"] = json!({"index":0,"strength":0.5});
    let model = import(
        serde_json::to_vec(&data).unwrap(),
        "Coated",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        light: 6.,
        light_height: 4.,
        ambient: 0.38,
        style: 0,
        ..View3D::default()
    };
    let size = [512, 384];
    let mesh = layer_mesh(
        sue_core::EntityId::default(),
        &model,
        &view,
        size,
        &Placement::default(),
    )
    .unwrap();
    assert_eq!(mesh.params[14][0], -1.);
    assert_eq!(mesh.params[16], [0., 2., 2., 0.]);
    let (_, pixels) = mesh.solid.relief.as_ref().unwrap();
    assert_eq!(pixels.as_slice(), &[255., 65280., 16711680., 16777215.]);
    // One 2 by 2 picture drives all three maps. Reading only the
    // corners of the square would produce the same gray at all four.
    assert!(
        mesh.solid
            .vertices
            .as_chunks::<16>()
            .0
            .iter()
            .all(|v| v[3] == 4161.)
    );
    check("texture-metal", &model, &view, size);
}

#[test]
fn holes_in_a_picture_show_on_the_gpu() {
    use crate::model3d::{import, sample};
    let model = import(sample::clear_gltf("MASK"), "Holes", "gltf", &|_| None).unwrap();
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        style: 0,
        floor: true,
        ..View3D::default()
    };
    let size = [512, 384];
    let place = Placement::default();
    let mesh = layer_mesh(sue_core::EntityId::default(), &model, &view, size, &place).unwrap();
    // Four colors, then how solid each of them is.
    assert_eq!(mesh.params[16], [0., 2., 2., 4.]);
    let (_, pixels) = mesh.solid.relief.as_ref().unwrap();
    assert_eq!(pixels[4..8], [0., 1., 128. / 255., 1.]);
    let vertices = mesh.solid.vertices.as_chunks::<16>().0;
    assert!(vertices.iter().all(|v| v[3] == (1 + (31 << 18)) as f32));
    let bare = View3D {
        floor: false,
        ..view
    };
    check("holes", &model, &bare, size);
    // The light grazes the square, so its shadow is little but edges:
    // the quick and the fine drawing differ there by 31.
    if let Some((found, _)) = compare("holes-shadow", &model, &view, size) {
        assert!(found.faint <= 1.5 * FAINT, "{found:?}");
    }
    // With the hole filled the same square covers more.
    let solid = import(sample::clear_gltf("OPAQUE"), "Solid", "gltf", &|_| None).unwrap();
    let covered = |model: &Entity| {
        let bytes = gpu_preview(model, &bare, size, false)?;
        Some(bytes.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count())
    };
    if let (Some(holes), Some(solid)) = (covered(&model), covered(&solid)) {
        assert!(holes * 10 < solid * 9, "{holes} of {solid}");
    }
}

#[test]
fn glossy_skinned_material_preview_matches_the_render() {
    use crate::model3d::{MATERIALS, Materials, import, sample};
    let model = import(sample::painted_gltf(true), "Gloss", "gltf", &|_| None).unwrap();
    let mut slots = Materials::of(&model).unwrap();
    slots.set_finish(0, [0.2, 0.35]);
    slots.show_picture(0, false);
    let model = model.with_property(MATERIALS, slots.value());
    let view = View3D {
        yaw: 10.,
        pitch: 6.,
        light: -12.,
        light_height: -5.,
        style: 0,
        ..View3D::default()
    };
    check("gloss-skin", &model, &view, [640, 480]);
}
