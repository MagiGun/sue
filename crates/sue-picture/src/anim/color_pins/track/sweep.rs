//! Find unclaimed, closed regions crossed by a pen path. Use exactly
//! the same alpha barriers, gap repairs and labels as the tracker.

use super::super::{Drawing, MAX_PINS, Pins};
use super::{Frame, Point};
use crate::doc;
use sue_core::Arena;

/// Maximum number of vertices in one interactive stroke.
pub const MAX_POINTS: usize = 8192;
// Bound work even on a zigzag across a very large drawing.
const MAX_SAMPLES: usize = 1 << 18;

/// Return new, ink-local pixel centers in stroke order. The caller should
/// finish tracking this drawing first so inherited marks also reserve space.
/// No anchors are changed if the raster or path exceeds the review limits.
#[must_use]
pub fn targets(
    arena: &Arena,
    drawing: &Drawing,
    pins: &Pins,
    path: &[[f32; 2]],
) -> Option<Vec<[f32; 2]>> {
    let room = MAX_PINS.saturating_sub(pins.pins.len());
    if room == 0 || path.len() < 2 {
        return Some(Vec::new());
    }
    let source = doc::raster(arena, drawing.ink)?;
    let frame = Frame::read(source.bytes()?, source.width(), source.height(), pins.gap)?;
    let anchors = pins.pins.iter().flat_map(|pin| {
        pin.marks
            .iter()
            .filter(|mark| mark.ink == drawing.ink)
            .map(|mark| mark.at)
    });
    let tracked = drawing.hits.iter().map(|hit| [hit.x, hit.y]);
    crossed(&frame, path, anchors.chain(tracked), room)
}

fn crossed(
    frame: &Frame,
    path: &[[f32; 2]],
    occupied: impl Iterator<Item = [f32; 2]>,
    room: usize,
) -> Option<Vec<[f32; 2]>> {
    if path.len() > MAX_POINTS || path.iter().flatten().any(|n| !n.is_finite()) {
        return None;
    }
    let mut taken = vec![false; frame.regions.len()];
    taken[0] = true; // All openings to the canvas edge share label zero.
    for [x, y] in occupied {
        if let Ok(label) = frame.locate(Point(x, y)) {
            taken[label] = true;
        }
    }
    let mut marks = Vec::new();
    let mut budget = MAX_SAMPLES;
    let mut label = 0;
    let mut passage = Vec::<Point>::new();
    let mut visit = |at: Point, next: usize| {
        if next != label {
            // Require actual travel inside one region. Multiple brief
            // grazes or jitter over a tiny speck never add up to a pin.
            if let Some(&first) = passage.first()
                && passage.iter().any(|&p| (p - first).length() >= 2.)
            {
                // Keep the pin on the stroke, even for a crescent whose
                // center of mass is in a different region.
                let p = passage[passage.len() / 2];
                marks.push([p.0.floor() + 0.5, p.1.floor() + 0.5]);
                taken[label] = true;
            }
            passage.clear();
            label = next;
        }
        if !taken[label] && frame.regions[label].area >= 6. {
            passage.push(at);
        }
        marks.len() == room
    };
    for pair in path.windows(2) {
        let [a, b] = [pair[0], pair[1]].map(|[x, y]| Point(x, y));
        let delta = b - a;
        let steps = (2. * delta.length()).ceil() as usize;
        budget = budget.checked_sub(steps)?;
        // Half-pixel intervals catch slim folds even with sparse events.
        for i in 0..steps {
            let at = a + delta * ((i as f32 + 0.5) / steps as f32);
            if visit(at, frame.locate(at).unwrap_or(0)) {
                return Some(marks);
            }
        }
    }
    visit(Point::default(), 0);
    Some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Five folds and one very thin sliver. The fourth fold opens to the
    // outside through one missing pixel, repaired only when requested.
    fn folds(gap: u32) -> Frame {
        let mut rgba = vec![0; 76 * 32 * 4];
        for y in 4..=28 {
            for x in 4..=70 {
                if (y == 4 || y == 28 || [4, 16, 28, 40, 52, 55, 70].contains(&x))
                    && (x, y) != (46, 4)
                {
                    rgba[(y * 76 + x) * 4 + 3] = 126;
                }
            }
        }
        Frame::read(&rgba, 76, 32, gap).unwrap()
    }

    #[test]
    fn sparse_sweep_skips_openings_barriers_and_repeated_passes() {
        let path = [[0., 20.], [75., 20.], [0., 16.]];
        for (gap, expected) in [(0, vec![10, 22, 34, 63]), (1, vec![10, 22, 34, 46, 63])] {
            let frame = folds(gap);
            let marks = crossed(&frame, &path, std::iter::empty(), MAX_PINS).unwrap();
            assert_eq!(
                marks.iter().map(|p| p[0] as i32).collect::<Vec<_>>(),
                expected
            );
            for [x, y] in marks {
                assert_ne!(frame.locate(Point(x, y)).unwrap(), 0);
            }
            assert!(
                crossed(&frame, &[[0., 4.], [75., 4.]], std::iter::empty(), MAX_PINS)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn occupied_folds_and_brief_grazes_leave_room_for_intended_marks() {
        let frame = folds(1);
        let occupied = [[67., 8.], [44., 17.]];
        let marks = crossed(&frame, &[[75., 21.], [0., 21.]], occupied.into_iter(), 1).unwrap();
        assert_eq!(marks, [[34.5, 21.5]]);
        // Repeated short touches cannot form one long crossing.
        let path = [[15.2, 10.], [17.8, 10.], [14.9, 10.], [18., 10.]];
        assert!(
            crossed(&frame, &path, std::iter::empty(), MAX_PINS)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn unbounded_input_never_returns_partial_marks() {
        let frame = folds(0);
        for end in [f32::NAN, f32::INFINITY, 300_000.] {
            let path = [[0., 15.], [30., 15.], [end, 15.]];
            assert!(crossed(&frame, &path, std::iter::empty(), MAX_PINS).is_none());
        }
    }
}
