//! Extend the color under the soft side of the ink, without changing
//! the segmented regions. Only the original open runs can seed a pixel.
//! A newly covered pixel can never lead the fill across a thin stroke.

use super::super::{Claim, Hit};
use super::{Frame, INK, MAX_RUNS};

// At a shared boundary, prefer the side touching more of this pixel.
// Equal votes have a spatial tie break, independent of pin creation order.
fn contact(frame: &Frame, x: u32, y: usize, claims: &[Claim]) -> Option<usize> {
    if x == 0 || x + 1 >= frame.width || y == 0 || y + 2 >= frame.rows.len() {
        return None;
    }
    let mut votes = [None; 4];
    for (i, (u, v)) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
        .into_iter()
        .enumerate()
    {
        let row = &frame.runs[frame.rows[v]..frame.rows[v + 1]];
        let n = row.partition_point(|run| run.end <= u);
        if let Some(run) = row.get(n).filter(|r| r.start <= u) {
            // Never put a hard edge under the outside of a silhouette,
            // an exclusion mark, an open contour or an unresolved region.
            let Claim::Paint(index) = claims[run.label] else {
                return None;
            };
            votes[i] = Some(index);
        }
    }
    let mut best = None;
    let mut score = 0;
    for index in votes.iter().flatten() {
        let n = votes.iter().filter(|v| **v == Some(*index)).count();
        if n > score {
            best = Some(*index);
            score = n;
        }
    }
    best
}

impl Frame {
    pub(in super::super) fn paint_spans(
        &self,
        rgba: &[u8],
        claims: &[Claim],
        hits: &mut [Hit],
    ) -> Option<()> {
        if !claims.iter().any(|c| matches!(c, Claim::Paint(_))) {
            return Some(());
        }
        let mut budget = MAX_RUNS;
        let mut append = |index: usize, y: u32, a: u32, b: u32| -> Option<()> {
            let spans = &mut hits[index].spans;
            if let Some([row, _, end]) = spans.last_mut()
                && *row == y
                && *end == a
            {
                *end = b;
            } else {
                budget = budget.checked_sub(1)?;
                spans.push([y, a, b]);
            }
            Some(())
        };
        let stride = self.width as usize;
        for (y, bounds) in self.rows.windows(2).enumerate() {
            let row = &self.runs[bounds[0]..bounds[1]];
            let mut cursor = 0;
            for run in row.iter().map(Some).chain([None]) {
                let stop = run.map_or(self.width, |r| r.start);
                if self.soft_edges {
                    for x in cursor..stop {
                        let alpha = rgba[4 * (y * stride + x as usize) + 3];
                        // A transparent gap repaired for tracking is still clear.
                        if (INK..255).contains(&alpha)
                            && let Some(index) = contact(self, x, y, claims)
                        {
                            append(index, y as u32, x, x + 1)?;
                        }
                    }
                }
                if let Some(r) = run {
                    if let Claim::Paint(index) = claims[r.label] {
                        append(index, r.y, r.start, r.end)?;
                    }
                    cursor = r.end;
                }
            }
        }
        Some(())
    }
}
