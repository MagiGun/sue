//! An extra line can move the drawing bounds far enough to make stationary
//! ink look like a worse match than a parallel stroke across the canvas.
use super::{Choice, INCOMPATIBLE, Line};
use crate::brush::Sample;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

type Shift = [u32; 2];
const STILL: Shift = [0; 2];

fn shift(a: [f32; 2], b: [f32; 2]) -> Shift {
    [0, 1].map(|i| {
        if a[i] == b[i] {
            0
        } else {
            (b[i] - a[i]).to_bits()
        }
    })
}

/// A direction-independent filter. Confirm the actual points after
/// checking uniqueness so dense paths are only scanned a few times.
fn geometry(line: &Line) -> (u64, [f32; 2]) {
    let start = line.samples[0].at;
    let end = line.samples[line.samples.len() - 1].at;
    let origin = [0, 1].map(|i| start[i].min(end[i]));
    let mut forward = DefaultHasher::new();
    let mut backward = DefaultHasher::new();
    let points = line.samples.iter().map(|s| shift(origin, s.at));
    for (a, b) in points.clone().zip(points.rev()) {
        a.hash(&mut forward);
        b.hash(&mut backward);
    }
    (forward.finish().min(backward.finish()), origin)
}

/// A translated row of bars can land on its own old positions. Only
/// prefer motion over an overlap if one shift explains the whole smaller
/// drawing. The first stroke limits the number of shifts to one per line.
fn translation(n: usize, m: usize, candidate: &impl Fn(usize, usize) -> Option<Shift>) -> Shift {
    if n.min(m) < 2 || n == m {
        return STILL;
    }
    let mut votes = HashMap::new();
    for k in 0..n.max(m) {
        if let Some(d) = if n < m {
            candidate(0, k)
        } else {
            candidate(k, 0)
        } {
            votes.insert(d, 0);
        }
    }
    for i in 0..n {
        for j in 0..m {
            if let Some(d) = candidate(i, j)
                && let Some(count) = votes.get_mut(&d)
            {
                *count += 1;
            }
        }
    }
    let mut full = votes.into_iter().filter(|&(_, count)| count == n.min(m));
    match (full.next(), full.next()) {
        (Some((shift, _)), None) => shift,
        _ => STILL,
    }
}

pub(super) fn reserve(
    first: &[Line],
    last: &[Line],
    choices: &mut [Vec<Choice>],
    costs: &mut [Vec<f64>],
) {
    let [a, b] = [first, last].map(|lines| lines.iter().map(geometry).collect::<Vec<_>>());
    let brush = |line: &Line| line.engine.as_ref().map(|e| (e.engine, e.brush_hash));
    let candidate = |i: usize, j: usize| {
        let (p, q) = (&first[i], &last[j]);
        (choices[i][j].allowed
            && a[i].0 == b[j].0
            && p.tip == q.tip
            && p.colors == q.colors
            && p.finish == q.finish
            && p.copies == q.copies
            && brush(p) == brush(q))
        .then(|| shift(a[i].1, b[j].1))
    };
    let verified = |delta| {
        let mut rows = vec![(0, 0); first.len()];
        let mut columns = vec![0; last.len()];
        for (i, row) in rows.iter_mut().enumerate() {
            for (j, count) in columns.iter_mut().enumerate() {
                if candidate(i, j) == Some(delta) {
                    row.0 += 1;
                    row.1 = j;
                    *count += 1;
                }
            }
        }
        let mut pairs = Vec::new();
        for (i, (count, j)) in rows.into_iter().enumerate() {
            if count != 1 || columns[j] != 1 {
                continue;
            }
            let p = &first[i].samples;
            let q = &last[j].samples;
            if p.len() != q.len() {
                continue;
            }
            let same = |(x, y): (&Sample, &Sample)| shift(x.at, y.at) == delta;
            let reverse = !p.iter().zip(q).all(same);
            if !reverse || p.iter().zip(q.iter().rev()).all(same) {
                pairs.push((i, j, reverse));
            }
        }
        pairs
    };
    let delta = translation(a.len(), b.len(), &candidate);
    let mut pairs = verified(delta);
    if delta != STILL && pairs.len() != a.len().min(b.len()) {
        pairs = verified(STILL);
    }
    for (i, j, reverse) in pairs {
        // Restrict only the initial assignment. The full compatibility
        // table is still available for manual matches and their anchors.
        costs[i].fill(INCOMPATIBLE);
        for row in costs.iter_mut() {
            row[j] = INCOMPATIBLE;
        }
        costs[i][j] = 0.;
        choices[i][j].reverse = reverse;
        choices[i][j].shifts[usize::from(reverse)] = 0;
    }
}
