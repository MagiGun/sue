//! Layers the GPU program does not draw itself, baked on the CPU into
//! pages and blended on the GPU (see `bake_reason` in `gpu.rs`), against
//! the CPU compositor: tone, borders, the watercolor edge, extracted
//! lines, gradient, material and pattern layers, a folder with an effect,
//! and a stroke painted on a baked layer. Each passes when this machine
//! has no GPU.

use sue_core::{Arena, Color, EntityId, PixelFormat, RasterTile2D, UndoStack};
use sue_model::{BlendMode, picture};

use sue_platform::CanvasGpu;

use super::RenderOptions;
use super::gpu::GpuCompositor;
use super::gpu_tests::{compare, live_case_with, noise, picture, set, with_gpu};
use crate::doc;
use crate::effects;

/// A shape of soft blobs, clear between them: something for borders and
/// edges to go round.
fn blobs(x: u32, y: u32) -> bool {
    let (cx, cy) = ((x % 120) as f32 - 60.0, (y % 110) as f32 - 55.0);
    cx.hypot(cy) < 38.0 + 6.0 * ((x / 120 + y / 110) % 3) as f32
}

/// Turns the tone effect on for `layer`, at `lines` a inch and `angle`.
fn tone(arena: &mut Arena, history: &mut UndoStack<Arena>, layer: EntityId, lines: f64) {
    set(arena, history, layer, effects::TONE, true);
    set(arena, history, layer, effects::TONE_LINES, lines);
    set(arena, history, layer, effects::TONE_ANGLE, 30.0);
}

#[test]
fn tone_layers_and_the_tone_effect_match_the_cpu() {
    let (width, height) = (300, 270);
    let (mut arena, picture, mut history) =
        picture(width, height, Some(Color::srgb8(255, 255, 255)));
    noise(&mut arena, &mut history, picture, 51, |x, _| x % 80 < 60);
    // A shaded layer as tone, multiplied at 70%, with a mask.
    let shade = noise(&mut arena, &mut history, picture, 52, blobs);
    tone(&mut arena, &mut history, shade, 20.0);
    set(&mut arena, &mut history, shade, picture::BLEND, "multiply");
    set(&mut arena, &mut history, shade, picture::OPACITY, 0.7);
    let (edit, _) = doc::new_mask(&arena, shade, |x, _| (x % 256) as f32 / 255.0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // A layer clipped to it, so the baked one is a clipping base.
    let clipped = noise(&mut arena, &mut history, picture, 53, |_, y| y % 40 < 30);
    set(&mut arena, &mut history, clipped, picture::CLIP, true);
    // A fill layer as tone, reflecting its opacity, in dots of a shape.
    let (edit, fill) = doc::new_fill_layer(&arena, picture, None, "Tone", Color::srgb8(60, 60, 60));
    history.apply(&mut arena, edit).unwrap();
    tone(&mut arena, &mut history, fill, 30.0);
    set(
        &mut arena,
        &mut history,
        fill,
        effects::TONE_REFLECT_OPACITY,
        true,
    );
    set(&mut arena, &mut history, fill, effects::TONE_SHAPE, 2_i64);
    set(&mut arena, &mut history, fill, picture::OPACITY, 0.4);
    let (edit, _) = doc::new_mask(&arena, fill, |_, y| if y < 150 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    compare(
        "tone",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
    // A noise tone and posterized levels.
    set(
        &mut arena,
        &mut history,
        fill,
        effects::TONE_SHAPE,
        i64::from(effects::TONE_NOISE),
    );
    set(&mut arena, &mut history, shade, effects::TONE_LEVELS, 4_i64);
    compare(
        "noise",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
}

#[test]
fn borders_watercolor_edges_and_extracted_lines_match_the_cpu() {
    let (width, height) = (300, 270);
    let (mut arena, picture, mut history) =
        picture(width, height, Some(Color::srgb8(250, 245, 230)));
    let bordered = noise(&mut arena, &mut history, picture, 61, blobs);
    set(&mut arena, &mut history, bordered, effects::BORDER, true);
    set(
        &mut arena,
        &mut history,
        bordered,
        effects::BORDER_WIDTH,
        6.0,
    );
    set(
        &mut arena,
        &mut history,
        bordered,
        effects::BORDER_COLOR,
        Color::srgb8(20, 160, 90),
    );
    // Moved, so the border crosses page edges the other way.
    set(&mut arena, &mut history, bordered, picture::X, 9_i64);
    let wet = noise(&mut arena, &mut history, picture, 62, |x, y| {
        blobs(x + 50, y + 30)
    });
    set(&mut arena, &mut history, wet, effects::WATERCOLOR, true);
    set(
        &mut arena,
        &mut history,
        wet,
        effects::WATERCOLOR_WIDTH,
        10.0,
    );
    set(&mut arena, &mut history, wet, picture::BLEND, "overlay");
    let lined = noise(&mut arena, &mut history, picture, 63, |x, y| blobs(y, x));
    set(&mut arena, &mut history, lined, effects::EXTRACT, true);
    set(&mut arena, &mut history, lined, effects::EXTRACT_WIDTH, 3.0);
    set(&mut arena, &mut history, lined, picture::OPACITY, 0.8);
    compare(
        "edges",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
}

#[test]
fn gradient_material_and_pattern_layers_match_the_cpu() {
    let (width, height) = (300, 270);
    let (mut arena, picture, mut history) = picture(width, height, None);
    noise(&mut arena, &mut history, picture, 71, |_, _| true);
    let linear = doc::Gradient::two(
        [[10.0, 20.0], [280.0, 240.0]],
        [[1.0, 0.2, 0.0, 1.0], [0.0, 0.3, 1.0, 0.3]],
        false,
    );
    let (edit, sky) = doc::new_gradient_layer(&arena, picture, None, "Sky", linear);
    history.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut history, sky, picture::BLEND, "soft_light");
    let round = doc::Gradient::two(
        [[150.0, 130.0], [150.0, 30.0]],
        [[1.0, 1.0, 1.0, 0.9], [0.1, 0.0, 0.2, 0.0]],
        true,
    );
    let (edit, glow) = doc::new_gradient_layer(&arena, picture, None, "Glow", round);
    history.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut history, glow, picture::OPACITY, 0.6);
    // A small image, placed turned and scaled, and as a repeating pattern.
    let mut pixels = Vec::new();
    for y in 0..40_u32 {
        for x in 0..56_u32 {
            pixels.extend_from_slice(&[(x * 4) as u8, (y * 6) as u8, 200, 128 + (x + y) as u8]);
        }
    }
    let image = RasterTile2D::from_bytes(56, 40, PixelFormat::Rgba8, pixels).unwrap();
    let placed = doc::Placement {
        at: [120.0, 100.0],
        scale: 2.5,
        angle: 20.0,
        tile: false,
    };
    let (edit, _) =
        doc::new_material_layer(&arena, picture, None, "Material", image.clone(), placed);
    history.apply(&mut arena, edit).unwrap();
    let pattern = doc::Placement {
        at: [0.0, 0.0],
        scale: 0.75,
        angle: 0.0,
        tile: true,
    };
    let (edit, tiled) = doc::new_material_layer(&arena, picture, None, "Pattern", image, pattern);
    history.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut history, tiled, picture::BLEND, "multiply");
    set(&mut arena, &mut history, tiled, picture::OPACITY, 0.5);
    compare(
        "fills",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
}

#[test]
fn a_folder_with_a_tone_and_layers_inside_matches_the_cpu() {
    let (width, height) = (290, 280);
    let (mut arena, picture, mut history) =
        picture(width, height, Some(Color::srgb8(255, 255, 255)));
    noise(&mut arena, &mut history, picture, 81, |x, _| x % 50 < 40);
    let inner = noise(&mut arena, &mut history, picture, 82, blobs);
    let over = noise(&mut arena, &mut history, picture, 83, |x, y| {
        (x + y) % 60 < 20
    });
    set(&mut arena, &mut history, over, picture::BLEND, "screen");
    let (edit, folder) = doc::new_folder(&arena, picture, Some(over), true);
    history.apply(&mut arena, edit).unwrap();
    for member in [inner, over] {
        if doc::folder_of(&arena, member) != Some(folder) {
            let into = doc::set_folder(&arena, member, Some(folder)).unwrap();
            history.apply(&mut arena, into).unwrap();
        }
    }
    set(&mut arena, &mut history, folder, picture::BLEND, "multiply");
    tone(&mut arena, &mut history, folder, 25.0);
    compare(
        "folder",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
}

#[test]
fn a_baked_layer_is_baked_again_only_where_it_changed() {
    let (width, height) = (600, 300);
    let (mut arena, picture, mut history) = picture(width, height, None);
    let layer = noise(&mut arena, &mut history, picture, 91, |x, _| x < 500);
    tone(&mut arena, &mut history, layer, 30.0);
    let mut own = GpuCompositor::new(6);
    let mut drawn = |arena: &Arena| {
        with_gpu(|canvas, _| {
            own.render(canvas, arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it")
                .len()
        })
    };
    let Some(first) = drawn(&arena) else {
        return;
    };
    assert_eq!(first, 6, "every tile at first");
    assert_eq!(drawn(&arena), Some(0), "nothing changed");
    let mut raster = doc::raster(&arena, layer).unwrap().clone();
    raster.bytes_mut_in([290, 10, 1, 1]).unwrap()[(10 * width as usize + 290) * 4..][..4]
        .copy_from_slice(&[1, 2, 3, 255]);
    history
        .apply(
            &mut arena,
            doc::Edit::new("Paint")
                .then(sue_core::txn::ReplaceComponent::new(layer, raster, "Paint")),
        )
        .unwrap();
    assert_eq!(drawn(&arena), Some(1), "one tile changed");
    compare(
        "painted",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
    // A setting of the effect bakes all of it again: the 4 tiles it
    // shows in are drawn (the 2 past its pixels show nothing either way).
    set(&mut arena, &mut history, layer, effects::TONE_ANGLE, 10.0);
    assert_eq!(drawn(&arena), Some(4));
    with_gpu(|canvas, _| {
        own.release(canvas);
        canvas.free_canvas(6);
    });
}

#[test]
fn a_stroke_on_a_tone_layer_shows_on_the_gpu_as_on_the_cpu() {
    live_case_with("sue.pen.g_pen", 14.0, false, |arena, history, layer| {
        tone(arena, history, layer, 20.0);
    });
}

#[test]
fn a_stroke_on_a_bordered_layer_shows_on_the_gpu_as_on_the_cpu() {
    live_case_with("sue.pen.g_pen", 10.0, false, |arena, history, layer| {
        set(arena, history, layer, effects::BORDER, true);
        set(arena, history, layer, effects::BORDER_WIDTH, 5.0);
    });
}

#[test]
fn every_gradient_shape_and_edge_is_drawn_by_the_program_as_on_the_cpu() {
    use crate::gradient::{Edge, Shape};
    let (width, height) = (300, 270);
    for shape in Shape::ALL {
        for edge in Edge::ALL {
            let (mut arena, picture, mut history) = picture(width, height, None);
            noise(&mut arena, &mut history, picture, 101, |x, _| x % 90 < 70);
            let mut gradient = doc::Gradient::two(
                [[120.0, 90.0], [190.0, 150.0]],
                [[0.9, 0.1, 0.3, 1.0], [0.1, 0.8, 0.6, 0.2]],
                false,
            );
            gradient.look.shape = shape;
            gradient.look.edge = edge;
            gradient.look.aspect = 0.4;
            let (edit, layer) = doc::new_gradient_layer(&arena, picture, None, "G", gradient);
            history.apply(&mut arena, edit).unwrap();
            set(&mut arena, &mut history, layer, picture::BLEND, "overlay");
            set(&mut arena, &mut history, layer, picture::OPACITY, 0.85);
            let what = format!("{}/{}", shape.id(), edge.id());
            if compare(
                &what,
                BlendMode::Overlay,
                &arena,
                picture,
                [0, 0, width, height],
            )
            .is_none()
            {
                return;
            }
        }
    }
    // The program draws it from two pages of colors (16 bits a channel),
    // not baked pages.
    let (mut arena, picture, mut history) = picture(600, 520, None);
    let gradient = doc::Gradient::two(
        [[0.0, 0.0], [600.0, 0.0]],
        [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
        false,
    );
    let (edit, _) = doc::new_gradient_layer(&arena, picture, None, "Sky", gradient);
    history.apply(&mut arena, edit).unwrap();
    let mut own = GpuCompositor::new(7);
    with_gpu(|canvas, _| {
        own.render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        assert_eq!(
            own.memory(),
            2 * u64::from(sue_platform::PAGE * sue_platform::PAGE * 4)
        );
        own.release(canvas);
        canvas.free_canvas(7);
    });
}

#[test]
fn a_dithered_gradient_shows_on_the_gpu_as_on_the_cpu() {
    for dither in sue_brush::pixel::dither::Dither::ALL {
        let (mut arena, picture, mut history) = picture(300, 270, None);
        noise(&mut arena, &mut history, picture, 101, |x, _| x % 90 < 70);
        let mut gradient = doc::Gradient::two(
            [[20.0, 30.0], [290.0, 250.0]],
            [[0.9, 0.1, 0.3, 1.0], [0.1, 0.8, 0.6, 0.2]],
            false,
        );
        gradient.look.dither = Some(dither);
        let (edit, _) = doc::new_gradient_layer(&arena, picture, None, "G", gradient);
        history.apply(&mut arena, edit).unwrap();
        let area = [0, 0, 300, 270];
        if compare(dither.id(), BlendMode::Normal, &arena, picture, area).is_none() {
            return;
        }
    }
}

#[test]
fn corrections_that_mix_channels_are_drawn_by_the_program_as_on_the_cpu() {
    // Each over noise and a half transparent layer, with a mask, at 80%,
    // in a few modes; Binarize turns at a threshold, so a value a rounding
    // away may land on its other side: at most 1 pixel in a thousand
    // differs by more than 1 there.
    let corrections = [
        ("hue", "hue:47,0.35,0.2"),
        ("hue dark", "hue:-120,-0.5,-0.3"),
        ("balance", "balance:0.3,-0.2,0.1,-0.4,0.5,0.2,0.1,0.1,-0.6"),
        ("map", "gradient:1a3060,f0c080"),
        (
            "stops",
            "gradient:0,0 0.6,0.4 1,1|0@200010ff@c;0.4@ff8000c0@c;1@f0f0ffff@c",
        ),
        ("binarize", "binarize:0.45"),
    ];
    let (width, height) = (300, 270);
    for (name, text) in corrections {
        assert!(crate::filters::Filter::from_text(text).is_some(), "{name}");
        for mode in [BlendMode::Normal, BlendMode::Multiply, BlendMode::Color] {
            let (mut arena, picture, mut history) = picture(width, height, None);
            noise(&mut arena, &mut history, picture, 111, |_, _| true);
            let half = noise(&mut arena, &mut history, picture, 112, blobs);
            set(&mut arena, &mut history, half, picture::OPACITY, 0.5);
            let (edit, correction) = doc::new_correction(&arena, picture, None, name, text);
            history.apply(&mut arena, edit).unwrap();
            let (edit, _) =
                doc::new_mask(&arena, correction, |x, y| ((x + y) % 256) as f32 / 255.0).unwrap();
            history.apply(&mut arena, edit).unwrap();
            set(&mut arena, &mut history, correction, picture::OPACITY, 0.8);
            set(
                &mut arena,
                &mut history,
                correction,
                picture::BLEND,
                mode.name(),
            );
            let Some(gpu) = super::gpu_tests::gpu_render(&arena, picture, [0, 0, width, height])
            else {
                return;
            };
            let gpu = gpu.expect("the GPU draws it");
            let cpu = super::render_view(
                &arena,
                picture,
                [0, 0, width, height],
                RenderOptions::default(),
                None,
            );
            let (most, over) = super::gpu_tests::differences(&cpu, &gpu);
            println!("{name:>9} {:<10} most {most}, over 1: {over}", mode.label());
            if name == "binarize" {
                assert!(
                    over * 1000 <= (width * height) as usize,
                    "{name} {mode:?}: {over} pixels differ by more than 1"
                );
            } else {
                assert!(most <= 1, "{name} {mode:?}: differs by {most}");
            }
        }
    }
}
