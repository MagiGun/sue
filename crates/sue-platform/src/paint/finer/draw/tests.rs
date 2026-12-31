//! Finer parts drawn over a picture by a real GPU, read back.

use egui::{Color32, Pos2, Rect, pos2, vec2};

use super::{FinerPart, FinerView, Program};
use crate::GpuContext;
use crate::paint::{EguiPainter, IMAGE_KEEP, TextureUpload};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const GRAY: [u8; 4] = [128, 128, 128, 255];

/// A white picture of 8 by 8 with a gray pixel at (3, 4).
fn picture() -> Vec<u8> {
    let mut pixels = vec![WHITE; 64];
    pixels[4 * 8 + 3] = GRAY;
    pixels.concat()
}

fn known([r, g, b, _]: [u8; 4], drawn: bool) -> u32 {
    u32::from_le_bytes([r, g, b, if drawn { 255 } else { 0 }])
}

/// What the picture pixels 2..6 show, the gray one with a black left and
/// a white right half, 4 finer pixels a side; and the pixel left of it
/// drawn too.
fn cells() -> (Vec<[u32; 2]>, Vec<u8>) {
    let mut cells = vec![[known(WHITE, false), 0]; 16];
    cells[2 * 4 + 1] = [known(GRAY, true), 1];
    cells[2 * 4] = [known(WHITE, true), 0];
    let half = [[0, 0, 0, 255], [0, 0, 0, 255], WHITE, WHITE];
    (cells, [half; 4].as_flattened().concat())
}

/// Waits until `painter` can draw parts over its picture `id`.
fn get_ready(painter: &mut EguiPainter, id: egui::TextureId) {
    let started = crate::time::Instant::now();
    while !matches!(painter.finer, Some(Program::Ready(_))) {
        let (shape, more) = painter.finer(&FinerView {
            picture: id,
            origin: 0,
            corners: UPRIGHT,
            size: [8, 8],
            exact: false,
            clip: Rect::EVERYTHING,
            parts: &[],
        });
        assert!(shape.is_none() && !more && painter.draws_finer());
        assert!(started.elapsed().as_secs() < 60, "the program is made");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

struct Shot {
    pixels: Vec<u8>,
    side: usize,
}

impl Shot {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        self.pixels[(y * self.side + x) * 4..][..4]
            .try_into()
            .unwrap()
    }
}

/// The picture at 8 times its size (a finer pixel is 2 by 2 there) with
/// its part over it.
fn shoot(
    painter: &mut EguiPainter,
    format: wgpu::TextureFormat,
    pixels: &[u8],
    corners: [Pos2; 4],
    wrapped: Option<u32>,
) -> Shot {
    let side = pixels.len().isqrt() as u32 / 2;
    let id = match wrapped {
        Some(_) => painter.texture_wrapped(1, 1, [side; 2], pixels, true, &|_| None),
        None => painter.texture(1, 1, [side; 2], 4, pixels, true),
    }
    .expect("a texture");
    let (cells, detail) = cells();
    let part = FinerPart {
        key: 5,
        core: [2, 2, 6, 6],
        rect: [2, 2, 6, 6],
        scale: 4,
        cells: &cells,
        detail: &detail,
        detail_size: [4, 4],
    };
    get_ready(painter, id);
    let clip = Rect::from_min_size(Pos2::ZERO, vec2(64.0, 64.0));
    let (shape, more) = painter.finer(&FinerView {
        picture: id,
        origin: wrapped.unwrap_or(0),
        corners,
        size: [8, 8],
        exact: true,
        clip,
        parts: &[part],
    });
    assert!(!more, "it is small");
    let shape = shape.expect("a shape");
    let ctx = egui::Context::default();
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let (from, to) = (corners[0], corners[2]);
        let start = wrapped.unwrap_or(0) as f32 / side as f32;
        let size = 8.0 / side as f32;
        // egui draws the quad upright or turned over, by its corners.
        let uv = Rect::from_two_pos(pos2(start, start), pos2(start + size, start + size));
        let mut mesh = egui::Mesh::with_texture(id);
        for (corner, uv) in corners.iter().zip([
            uv.left_top(),
            uv.right_top(),
            uv.right_bottom(),
            uv.left_bottom(),
        ]) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: *corner,
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        assert_ne!(from, to);
        let painter = ui.painter().with_clip_rect(clip);
        painter.add(egui::Shape::mesh(mesh));
        painter.add(shape.clone());
    });
    let pixels = painter
        .paint_into(
            format,
            &ctx,
            [64, 64],
            Color32::from_rgb(200, 0, 0),
            output.shapes,
            output.textures_delta,
            1.0,
        )
        .unwrap();
    Shot { pixels, side: 64 }
}

const UPRIGHT: [Pos2; 4] = [
    pos2(0.0, 0.0),
    pos2(64.0, 0.0),
    pos2(64.0, 64.0),
    pos2(0.0, 64.0),
];

fn near(got: [u8; 4], want: [u8; 4]) -> bool {
    got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1)
}

/// A graphics card, or a line that says there is none.
fn card() -> Option<GpuContext> {
    match GpuContext::headless_for_tests() {
        Ok(gpu) => {
            println!("finer parts on {}", gpu.adapter_label());
            Some(gpu)
        }
        Err(error) => {
            println!("skipped on the GPU: {error}");
            None
        }
    }
}

#[test]
fn a_finer_part_shows_over_the_picture_and_never_over_what_changed() {
    let Some(gpu) = card() else {
        return;
    };
    for format in [
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Rgba8Unorm,
    ] {
        let mut painter = EguiPainter::new(&gpu, format);
        assert!(painter.draws_finer());
        let shot = shoot(&mut painter, format, &picture(), UPRIGHT, None);
        // The gray pixel is at 24..32 across and 32..40 down.
        for y in [32, 36, 39] {
            assert!(near(shot.at(24, y), [0, 0, 0, 255]), "{:?}", shot.at(24, y));
            assert!(near(shot.at(27, y), [0, 0, 0, 255]));
            assert!(near(shot.at(28, y), WHITE), "{:?}", shot.at(28, y));
            assert!(near(shot.at(31, y), WHITE));
        }
        assert!(near(shot.at(23, 36), WHITE) && near(shot.at(24, 31), WHITE));
        // Painted since: what the picture shows now, at once.
        let mut painter = EguiPainter::new(&gpu, format);
        let mut pixels = picture();
        pixels[(4 * 8 + 3) * 4..][..3].copy_from_slice(&[90, 128, 200]);
        let shot = shoot(&mut painter, format, &pixels, UPRIGHT, None);
        for x in [24, 27, 28, 31] {
            assert!(near(shot.at(x, 36), [90, 128, 200, 255]), "{x}");
        }
        // A step of rounding is not a change.
        let mut painter = EguiPainter::new(&gpu, format);
        let mut pixels = picture();
        pixels[(4 * 8 + 3) * 4] = 130;
        let shot = shoot(&mut painter, format, &pixels, UPRIGHT, None);
        assert!(near(shot.at(24, 36), [0, 0, 0, 255]));
    }
}

#[test]
fn a_finer_part_follows_the_view_and_a_texture_whose_edges_meet() {
    let Some(gpu) = card() else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let black = [0, 0, 0, 255];
    // Turned over from left to right: the black half is right of the
    // white one.
    let mut painter = EguiPainter::new(&gpu, format);
    let flipped = [UPRIGHT[1], UPRIGHT[0], UPRIGHT[3], UPRIGHT[2]];
    let shot = shoot(&mut painter, format, &picture(), flipped, None);
    assert!(near(shot.at(39, 36), black) && near(shot.at(33, 36), WHITE));
    // A quarter turn clockwise: the black half is above.
    let mut painter = EguiPainter::new(&gpu, format);
    let turned = [UPRIGHT[1], UPRIGHT[2], UPRIGHT[3], UPRIGHT[0]];
    let shot = shoot(&mut painter, format, &picture(), turned, None);
    assert!(near(shot.at(28, 25), black) && near(shot.at(28, 30), WHITE));
    // In a texture of 16 by 16 with its first pixel at (11, 11): the gray
    // one is at (14, 15), and others past its edges at its other side.
    let mut pixels = vec![WHITE; 256];
    pixels[15 * 16 + 14] = GRAY;
    let mut painter = EguiPainter::new(&gpu, format);
    let shot = shoot(&mut painter, format, &pixels.concat(), UPRIGHT, Some(11));
    assert!(near(shot.at(25, 36), black) && near(shot.at(30, 36), WHITE));
}

#[test]
fn parts_are_sent_once_a_few_at_a_time_and_freed_when_unused() {
    let Some(gpu) = card() else {
        return;
    };
    let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let id = painter
        .texture(1, 1, [8, 8], 4, &picture(), true)
        .expect("a texture");
    let cells = vec![[known(WHITE, true), 1]; 16];
    let detail = vec![9_u8; 512 * 512 * 4];
    let parts: Vec<FinerPart<'_>> = (0..9)
        .map(|key| FinerPart {
            key,
            core: [2, 2, 6, 6],
            rect: [2, 2, 6, 6],
            scale: 512,
            cells: &cells,
            detail: &detail,
            detail_size: [512, 512],
        })
        .collect();
    let view = FinerView {
        picture: id,
        origin: 0,
        corners: UPRIGHT,
        size: [8, 8],
        exact: false,
        clip: Rect::from_min_size(Pos2::ZERO, vec2(64.0, 64.0)),
        parts: &parts,
    };
    let sent = |painter: &EguiPainter| match &painter.finer {
        Some(Program::Ready(finer)) => finer.sent.len(),
        _ => 0,
    };
    let first = painter.finer(&view);
    assert!(first.0.is_none() && first.1, "asked again when it is made");
    get_ready(&mut painter, id);
    let mut calls = 0;
    while painter.finer(&view).1 {
        calls += 1;
        // Up to 4 MB, and fewer on a graphics card that is slow to take
        // them, but always one.
        assert!((calls..=calls * 4).contains(&sent(&painter)) && calls < 9);
    }
    assert_eq!(sent(&painter), 9);
    assert!(calls >= 2);
    // Of a texture that is not known there is nothing to draw.
    let other = FinerView {
        picture: egui::TextureId::User(9999),
        ..view
    };
    assert!(painter.finer(&other).0.is_none());
    let start = crate::time::Instant::now();
    painter.sweep(start);
    painter.sweep(start);
    assert_eq!(sent(&painter), 9, "they may be asked for again soon");
    painter.sweep(start + IMAGE_KEEP);
    assert_eq!(sent(&painter), 0);
}
