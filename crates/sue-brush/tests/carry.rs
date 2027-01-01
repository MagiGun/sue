//! One stroke through a picture that is zoomed, turned and moved under
//! the pen while it draws.

use sue_brush::input::{Carry, Device, Kind, Pipeline, Sample, Settings, StrokePoint};
use sue_model::BrushPreset;
use sue_model::brush::{BrushRegistry, param};

fn preset(size: f32, level: u32) -> BrushPreset {
    let mut preset = BrushPreset::new("Pen");
    preset.set(param::SIZE, size);
    preset.input.stabilization = level;
    preset.input.flick = false;
    preset
}

fn pipeline(preset: &BrushPreset) -> Pipeline {
    let mut settings = Settings::new(Device::MOUSE);
    settings.step = Some(0.5);
    Pipeline::new(preset, &BrushRegistry::standard(), settings)
}

/// The picture zoomed `times` about `at`.
fn zoomed(times: f64, at: [f64; 2]) -> Carry {
    Carry::new([
        [times, 0.0, at[0] * (1.0 - times)],
        [0.0, times, at[1] * (1.0 - times)],
    ])
    .expect("a zoom")
}

/// A view: a place of the picture is at `place * zoom + by` of the screen.
#[derive(Clone, Copy)]
struct View {
    zoom: f64,
    by: [f64; 2],
}

impl View {
    fn zoom_at(&mut self, at: [f64; 2], times: f64) {
        self.zoom *= times;
        self.by = [0, 1].map(|i| at[i] + (self.by[i] - at[i]) * times);
    }

    fn back(&self, at: [f32; 2]) -> [f64; 2] {
        [0, 1].map(|i| (f64::from(at[i]) - self.by[i]) / self.zoom)
    }
}

/// Draws for `frames` frames of four samples each, the hand at
/// `hand(time)`, the view zooming by `times(time)` a frame about `about`
/// or the hand itself. The points as they are in the picture, with the
/// zoom there was at each one's time.
fn drawn(
    preset: &BrushPreset,
    frames: usize,
    hand: impl Fn(f64) -> [f32; 2],
    times: impl Fn(f64) -> f64,
    about: Option<[f64; 2]>,
) -> Vec<(StrokePoint, [f64; 2], f64, f64)> {
    let mut pipeline = pipeline(preset);
    let mut view = View {
        zoom: 1.0,
        by: [0.0; 2],
    };
    let mut zooms = vec![(0.0, 1.0)];
    let mut out = Vec::new();
    let mut take = |points: Vec<StrokePoint>, view: &View, zooms: &[(f64, f64)]| {
        for point in points {
            let at = zooms.partition_point(|(time, _)| *time < point.time);
            let next = zooms[at.min(zooms.len() - 1)];
            let last = zooms[at.saturating_sub(1)];
            let share = if next.0 > last.0 {
                (point.time - last.0) / (next.0 - last.0)
            } else {
                0.0
            };
            let zoom = last.1 * (next.1 / last.1).powf(share);
            let radius = f64::from(point.size) * 0.5 / view.zoom;
            out.push((point.clone(), view.back(point.pos), radius, zoom));
        }
    };
    pipeline.push(Sample::new(Kind::Down, hand(0.0), 0.0));
    for frame in 0..frames {
        let from = frame as f64 / 60.0;
        // The view goes on between two frames.
        let end = from + 1.0 / 60.0;
        let by = times(from);
        let at = about.unwrap_or_else(|| hand(end).map(f64::from));
        view.zoom_at(at, by);
        pipeline.carry(&zoomed(by, at));
        zooms.push((end, view.zoom));
        for share in 1..=4 {
            let share = f64::from(share) / 4.0;
            let time = from + share / 60.0;
            let since = zoomed(by.powf(1.0 - share), at);
            pipeline.push_since(Sample::new(Kind::Move, hand(time), time), Some(&since));
        }
        take(pipeline.take_committed(), &view, &zooms);
    }
    let end = frames as f64 / 60.0;
    pipeline.push(Sample::new(Kind::Up, hand(end), end + 0.004));
    take(pipeline.take_committed(), &view, &zooms);
    out
}

#[test]
fn a_picture_that_stays_changes_no_bit_of_a_stroke() {
    let hand = |time: f64| {
        let turn = time as f32 * 9.0;
        [300.0 + turn.cos() * 80.0, 200.0 + turn.sin() * 50.0]
    };
    for level in [0, 30, 90] {
        let preset = preset(12.0, level);
        let (mut plain, mut carried) = (pipeline(&preset), pipeline(&preset));
        let still = Carry::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]).unwrap();
        for at in 0..400 {
            let time = f64::from(at) * 0.005;
            let kind = match at {
                0 => Kind::Down,
                399 => Kind::Up,
                _ => Kind::Move,
            };
            let sample = Sample::new(kind, hand(time), time);
            plain.push(sample);
            carried.push_since(sample, Some(&still));
        }
        assert!(plain.committed().len() > 500);
        assert_eq!(plain.committed(), carried.committed());
        assert!(plain.committed().iter().all(|point| point.wide == 1.0));
    }
}

#[test]
fn the_brush_is_as_large_as_ever_at_every_zoom() {
    // Six turns while going in until all is 2^24 times as large, and out
    // again.
    let hand = |time: f64| {
        let turn = time as f32 * 2.5;
        [600.0 + turn.cos() * 200.0, 400.0 + turn.sin() * 200.0]
    };
    let times = |time: f64| if time < 8.0 { 1.0353 } else { 1.0 / 1.0353 };
    for (level, about) in [(0, None), (0, Some([600.0, 400.0])), (40, None)] {
        let points = drawn(&preset(10.0, level), 960, hand, times, about);
        assert!(points.len() > 5000, "{}", points.len());
        let mut last: Option<(f64, [f64; 2], f64)> = None;
        for (point, at, radius, zoom) in &points {
            let on_screen = radius * zoom;
            // An average reaches back a little: it is a hair behind.
            let off = if level == 0 { 0.1 } else { 1.2 };
            assert!(
                (on_screen - 5.0).abs() < off,
                "{level} {about:?}: {on_screen} at {} s, zoom {zoom}",
                point.time
            );
            // Never a gap: each point is within the disc before it.
            if let Some((_, before, wide)) = last {
                let far = (at[0] - before[0]).hypot(at[1] - before[1]);
                assert!(far < wide.max(*radius) * 1.5, "{far} {radius} {wide}");
            }
            last = Some((*zoom, *at, *radius));
        }
    }
}

#[test]
fn a_pen_at_rest_lays_a_larger_dot_as_one_zooms_out() {
    let points = drawn(
        &preset(10.0, 0),
        120,
        |_| [100.0, 100.0],
        |_| 1.0 / 1.05,
        None,
    );
    let largest = points.iter().map(|(_, _, r, _)| *r).fold(0.0, f64::max);
    let wanted = 5.0 * 1.05_f64.powi(120);
    assert!((largest / wanted - 1.0).abs() < 0.05, "{largest} {wanted}");
    // Zooming about another place, the line goes on over what passes.
    let points = drawn(
        &preset(10.0, 0),
        60,
        |_| [100.0, 100.0],
        |_| 1.0 / 1.05,
        Some([400.0, 100.0]),
    );
    let last = points.last().unwrap();
    let far = 300.0 * (1.05_f64.powi(60) - 1.0);
    assert!((last.1[0] - (100.0 - far)).abs() < 1.0, "{last:?} {far}");
    assert!(points.len() > 100);
}

#[test]
fn a_picture_that_went_nowhere_to_be_seen_is_refused() {
    assert!(Carry::new([[0.0, 0.0, 9.0], [0.0, 1.0, 0.0]]).is_none());
    assert!(Carry::new([[1.0, 0.0, f64::NAN], [0.0, 1.0, 0.0]]).is_none());
    let mirrored = Carry::new([[-2.0, 0.0, 9.0], [0.0, 2.0, 0.0]]).unwrap();
    assert_eq!(mirrored.at([3.0, 4.0]), [3.0, 8.0]);
    assert_eq!(mirrored.scale(), 2.0);
}
