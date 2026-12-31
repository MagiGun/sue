//! The window of a large picture against the picture composited whole:
//! at every zoom, through pans, strokes and edits, and in frames that
//! have no time at all.

use std::sync::Arc;

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, StrokeWorker};
use sue_core::txn::SetProperty;
use sue_core::{EntityId, JobPool, ReversibleTransaction};
use sue_model::BrushPreset;
use sue_model::brush::param;

use super::super::tiles_tests::{Dice, busy_picture, reference};
use super::super::{BrushLive, LiveStroke};
use super::*;
use crate::doc;

/// The view of `rect` at `scale`, with all the time it takes.
fn look(rect: [u32; 4], scale: f32) -> Look {
    Look {
        visible: rect,
        scale,
        budget: Duration::from_secs(60),
        still: true,
    }
}

/// Frame after frame as the studio draws them, until all is shown: what
/// each tile shows is found again a frame after a stroke.
fn settle(screen: &mut Compositor, arena: &Arena, look: &Look) {
    let mut frames = 0;
    while screen.look(arena, look) {
        frames += 1;
        assert!(frames < 4000, "the window settles");
        screen.sync(arena);
    }
}

/// The sample of `image` that shows picture pixel `at`.
fn sample(image: &WindowImage<'_>, at: [i64; 2]) -> [u8; 4] {
    let size = image.size();
    let [x, y] = [0, 1].map(|axis| {
        let step = i64::from(image.step());
        let at = at[axis].div_euclid(step) + i64::from(image.window.side);
        at.rem_euclid(i64::from(size[axis])) as usize
    });
    let at = (y * size[0] as usize + x) * 4;
    image.pixels()[at..at + 4].try_into().unwrap()
}

/// What `whole` (the picture of `size` at full detail) shows in samples
/// of `step`, from the pixel `at` on: the mean of its light.
fn mean(whole: &[u8], size: [u32; 2], at: [i64; 2], step: u32) -> [u8; 4] {
    let light = light();
    let mut sum = [0_u32; 3];
    for y in 0..i64::from(step) {
        for x in 0..i64::from(step) {
            let [x, y] = [at[0] + x, at[1] + y];
            let x = x.clamp(0, i64::from(size[0]) - 1) as usize;
            let y = y.clamp(0, i64::from(size[1]) - 1) as usize;
            let pixel = &whole[(y * size[0] as usize + x) * 4..][..4];
            for (sum, byte) in sum.iter_mut().zip(pixel) {
                *sum += u32::from(light.of[usize::from(*byte)]);
            }
        }
    }
    let count = step * step;
    let [r, g, b] = sum.map(|sum| light.byte[(sum / count) as usize >> 4]);
    [r, g, b, 255]
}

/// Asserts that `image` shows `rect` of the picture `whole` of `size`,
/// and one sample past its edges, exactly.
#[track_caller]
fn shows(image: &WindowImage<'_>, whole: &[u8], size: [u32; 2], rect: [u32; 4], what: &str) {
    let step = image.step();
    let from = |at: u32| i64::from(at / step * step) - i64::from(step);
    for y in (from(rect[1])..=i64::from(rect[3])).step_by(step as usize) {
        for x in (from(rect[0])..=i64::from(rect[2])).step_by(step as usize) {
            let expected = if step == 1 {
                let x = x.clamp(0, i64::from(size[0]) - 1) as usize;
                let y = y.clamp(0, i64::from(size[1]) - 1) as usize;
                whole[(y * size[0] as usize + x) * 4..][..4]
                    .try_into()
                    .unwrap()
            } else {
                mean(whole, size, [x, y], step)
            };
            let got = sample(image, [x, y]);
            let near = got
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= u8::from(step > 1));
            assert!(near, "{what}: at {x}, {y}: {got:?}, not {expected:?}");
        }
    }
}

/// Asserts that `screen` comes to show all of `whole` exactly.
#[track_caller]
pub(in super::super) fn settles_to(
    screen: &mut Compositor,
    arena: &Arena,
    whole: &[u8],
    size: [u32; 2],
    what: &str,
) {
    let all = [0, 0, size[0], size[1]];
    settle(screen, arena, &look(all, 1.0));
    shows(&screen.window().unwrap(), whole, size, all, what);
}

fn windowed(arena: &Arena, picture: EntityId) -> Compositor {
    let mut screen = Compositor::new(picture);
    screen.keep_window(true);
    screen.sync(arena);
    assert!(screen.display().0.is_empty(), "no image of all of it");
    screen
}

#[test]
fn the_window_shows_the_picture_at_every_zoom_and_through_pans() {
    let mut dice = Dice(0x000B_16CA);
    let size = [433, 389];
    let (arena, picture) = busy_picture(size, &mut dice);
    let whole = reference(&arena, picture, None);
    let mut screen = windowed(&arena, picture);
    for round in 0..60 {
        let scale = [4.0, 1.0, 0.7, 0.5, 0.26, 0.12, 0.03, 0.01][dice.below(8)];
        let x0 = dice.below(size[0] as usize) as u32;
        let y0 = dice.below(size[1] as usize) as u32;
        let rect = [
            x0,
            y0,
            (x0 + 1 + dice.below(260) as u32).min(size[0]),
            (y0 + 1 + dice.below(260) as u32).min(size[1]),
        ];
        settle(&mut screen, &arena, &look(rect, scale));
        let image = screen.window().unwrap();
        assert!(image.step() as f32 * scale <= 1.0 || image.step() == 1);
        shows(&image, &whole, size, rect, &format!("round {round}"));
    }
    // The overview holds all of it.
    let image = screen.overview().unwrap();
    shows(&image, &whole, size, [0, 0, size[0], size[1]], "overview");
    let (small, [w, h]) = screen.overview_pixels().unwrap();
    assert_eq!(small.len(), (w * h * 4) as usize);
    assert_eq!(small[..4], sample(&image, [0, 0]));
    assert_eq!(screen.screen_pixel(&arena, 200, 100).unwrap()[..], {
        let at = (100 * size[0] as usize + 200) * 4;
        whole[at..at + 4].to_vec()
    });
}

/// With no time given, every frame still brings something, and the window
/// comes to the same picture.
#[test]
fn frames_without_time_come_to_the_same_picture() {
    let mut dice = Dice(0x00F4_A3E5);
    let size = [300, 260];
    let (arena, picture) = busy_picture(size, &mut dice);
    let whole = reference(&arena, picture, None);
    let mut screen = windowed(&arena, picture);
    let hurried = Look {
        budget: Duration::ZERO,
        ..look([0, 0, size[0], size[1]], 0.5)
    };
    // While drawing: nothing of the picture is missing, only rough.
    let mut frames = 0;
    while screen.look(
        &arena,
        &Look {
            still: false,
            ..hurried
        },
    ) {
        frames += 1;
        assert!(frames < 400);
    }
    let wide = screen.window.as_ref().unwrap();
    let whole_range = [0, 0, wide.grid.columns, wide.grid.rows];
    assert!(
        wide.views[0]
            .in_state(whole_range, &[State::Empty, State::Stale])
            .is_empty()
    );
    settle(&mut screen, &arena, &hurried);
    shows(
        &screen.window().unwrap(),
        &whole,
        size,
        [0, 0, size[0], size[1]],
        "settled",
    );
}

/// Tiles far slower than the ones before (a layer has a mask now) are cut
/// off when the time is up. The next frames go on with the ones left out,
/// and what was measured is known from then on.
#[test]
fn a_look_that_takes_too_long_goes_on_in_the_next_frame() {
    let mut dice = Dice(0x0051_0E57);
    let size = [900, 700];
    let (arena, picture) = busy_picture(size, &mut dice);
    let whole = reference(&arena, picture, None);
    let mut screen = windowed(&arena, picture);
    let all = [0, 0, size[0], size[1]];
    let hurried = Look {
        budget: Duration::ZERO,
        ..look(all, 0.5)
    };
    let known = Rate {
        tiles: 1e12,
        points: 1e12,
    };
    screen.window.as_mut().unwrap().rates = [known; 2];
    let mut frames = 0;
    while screen.look(&arena, &hurried) {
        frames += 1;
        assert!(frames < 4000, "the window settles");
        let wide = screen.window.as_mut().unwrap();
        assert!(frames > 1 || wide.rates[0].tiles < known.tiles, "learned");
        // Forgotten again: each frame begins as wrong as the first.
        wide.rates = [known; 2];
        screen.sync(&arena);
    }
    shows(&screen.window().unwrap(), &whole, size, all, "settled");
    shows(&screen.overview().unwrap(), &whole, size, all, "overview");
}

/// What a texture that takes only the rectangles told holds.
struct Texture {
    id: u64,
    version: u64,
    size: [u32; 2],
    pixels: Vec<u8>,
}

impl Texture {
    /// Takes `image`, and answers how many samples were sent.
    fn take(&mut self, image: &WindowImage<'_>) -> usize {
        let whole = [0, 0, image.size()[0], image.size()[1]];
        let rects = if (self.id, self.size) == (image.id(), image.size()) {
            image.changed_since(self.version)
        } else {
            self.pixels = vec![0; image.pixels().len()];
            None
        };
        (self.id, self.size, self.version) = (image.id(), image.size(), image.version());
        let mut sent = 0;
        for [x0, y0, x1, y1] in rects.unwrap_or_else(|| vec![whole]) {
            for y in y0..y1 {
                let at = |x: u32| (y as usize * self.size[0] as usize + x as usize) * 4;
                self.pixels[at(x0)..at(x1)].copy_from_slice(&image.pixels()[at(x0)..at(x1)]);
            }
            sent += ((x1 - x0) * (y1 - y0)) as usize;
        }
        assert!(
            self.pixels == image.pixels(),
            "the texture holds the window"
        );
        sent
    }
}

/// A stroke of the brush worker shows as the merge will lay it, its
/// landing changes nothing on screen, and neither makes more than its own
/// part again.
#[test]
fn a_stroke_shows_and_lands_in_the_window() {
    let mut dice = Dice(0x05E7_70CE);
    let size = [900, 700];
    let (mut arena, picture) = busy_picture(size, &mut dice);
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    SetProperty::new(layer, sue_model::picture::X, -7_i64)
        .apply(&mut arena)
        .unwrap();
    for scale in [1.0, 0.25] {
        let whole_rect = [0, 0, size[0], size[1]];
        let mut screen = windowed(&arena, picture);
        settle(&mut screen, &arena, &look(whole_rect, scale));
        let mut texture = Texture {
            id: 0,
            version: 0,
            size: [0, 0],
            pixels: Vec::new(),
        };
        texture.take(&screen.window().unwrap());
        let mut preset = BrushPreset::new("Pen");
        preset.set(param::SIZE, 40.0);
        let brush = Brush::new(preset, [0.1, 0.3, 0.9]);
        let mut worker = StrokeWorker::start(
            Arc::new(JobPool::new(2)),
            &brush,
            Settings::new(Device::Pen),
        );
        let live: Arc<dyn LiveStroke> = Arc::new(BrushLive::new(layer, worker.live()));
        screen.set_live(&arena, Some(live));
        let rects_of = |keys: Vec<sue_brush::buffer::TileKey>| -> Vec<[u32; 4]> {
            keys.iter()
                .map(|key| {
                    let [x, y] = key.origin();
                    let at = |v: i32| v.max(0) as u32;
                    [at(x - 7), at(y), at(x + 57), at(y + 64)]
                })
                .collect()
        };
        let mut samples: Vec<Sample> = (0..=30)
            .map(|i| {
                let kind = if i == 0 { Kind::Down } else { Kind::Move };
                let at = [300.0 + 6.0 * i as f32, 200.0 + 3.0 * i as f32];
                Sample::new(kind, at, f64::from(i) / 100.0).pressing(0.4 + i as f32 * 0.02)
            })
            .collect();
        samples.push(Sample::new(Kind::Up, [480.0, 290.0], 0.32));
        let painting = Look {
            still: false,
            ..look(whole_rect, scale)
        };
        for frame in samples.chunks(8) {
            worker.push_all(frame);
            let mut dirty = worker.poll();
            while worker.is_busy() {
                std::thread::yield_now();
                dirty.extend(worker.poll());
            }
            screen.refresh_view(&arena, &rects_of(dirty), Some(layer), whole_rect, 1);
            screen.look(&arena, &painting);
            let sent = texture.take(&screen.window().unwrap());
            assert!(sent < 400 * 300, "only the stroke's part: {sent}");
        }
        let before = texture.pixels.clone();
        let mut stroke = worker.finish().unwrap();
        let tail = rects_of(stroke.take_dirty());
        let mut edit = stroke
            .commit(
                doc::raster_mut(&mut arena, layer).unwrap(),
                [0, 0],
                layer,
                "Pen",
            )
            .unwrap();
        stroke.live().end();
        let mut rects: Vec<[u32; 4]> = edit
            .patches()
            .iter()
            .map(|p| [p.x.saturating_sub(7), p.y, p.x + p.width, p.y + p.height])
            .collect();
        rects.extend(&tail);
        screen.land(&arena, layer, &rects, &tail, (whole_rect, 1));
        assert!(screen.live().is_none());
        assert!(!screen.sync(&arena), "the landing is known already");
        screen.look(&arena, &painting);
        texture.take(&screen.window().unwrap());
        let off = texture
            .pixels
            .iter()
            .zip(&before)
            .filter(|(a, b)| a.abs_diff(**b) > 1)
            .count();
        assert_eq!(off, 0, "nothing jumps when the pen lifts");
        settle(&mut screen, &arena, &look(whole_rect, scale));
        let whole = reference(&arena, picture, None);
        let image = screen.window().unwrap();
        shows(&image, &whole, size, whole_rect, "landed");
        texture.take(&image);
        // Undo makes only the stroke's part again.
        edit.revert(&mut arena).unwrap();
        assert!(screen.sync(&arena));
        settle(&mut screen, &arena, &look(whole_rect, scale));
        let image = screen.window().unwrap();
        let sent = texture.take(&image);
        let limit = 520 * 520 / (image.step() * image.step()) as usize;
        assert!(sent < limit, "only what undo changed: {sent}");
        let whole = reference(&arena, picture, None);
        shows(&image, &whole, size, whole_rect, "undone");
        assert!(!screen.sync(&arena));
        assert!(!screen.look(&arena, &look(whole_rect, scale)), "rests");
    }
}
