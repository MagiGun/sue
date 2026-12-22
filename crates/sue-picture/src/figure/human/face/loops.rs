//! Follow the actual quad loops in human.sfig before cutting the head.
//! The seeds refer only to this bundled topology. A failed loop walk
//! leaves the corresponding detail off instead of marking other skin.

use super::{Mark, Marks, neighbors};

/// At a regular quad vertex, neighbors on the same face have another
/// common neighbor. The one across the vertex continues the edge loop.
fn ring<const N: usize>(a: usize, b: usize) -> Option<[usize; N]> {
    let near = neighbors();
    let mut row = [0; N];
    (row[0], row[1]) = (a, b);
    for i in 2..=N {
        let (prev, here) = (row[i - 2], row[i - 1]);
        let around = near.get(here)?;
        if around.len() != 4 || !around.contains(&(prev as u32)) {
            return None;
        }
        let &next = around.iter().find(|&&n| {
            n as usize != prev
                && !near[n as usize]
                    .iter()
                    .any(|&k| k as usize != here && near[prev].contains(&k))
        })?;
        if i == N {
            return (next as usize == a).then_some(row);
        }
        row[i] = next as usize;
    }
    None
}

fn rows<const N: usize>(
    mut before: [usize; N],
    mut here: [usize; N],
    levels: &[f32],
    mut visit: impl FnMut(usize, usize, f32),
) {
    let near = neighbors();
    for &level in levels {
        // The last row of the mouth closes over the back of the cavity.
        // Finish every point before seeking a row beyond this one.
        for (i, &point) in here.iter().enumerate() {
            visit(point, i, level);
        }
        let mut next = here;
        for (i, &point) in here.iter().enumerate() {
            let Some(&other) = near[point].iter().find(|&&n| {
                ![before[i], here[(i + N - 1) % N], here[(i + 1) % N]].contains(&(n as usize))
            }) else {
                return;
            };
            next[i] = other as usize;
        }
        before = here;
        here = next;
    }
}

impl Marks {
    pub(in super::super) fn new(slots: &[Option<u32>], count: usize) -> Self {
        let mut tags = vec![Mark::default(); count];
        let mut tag = |point: usize, mark: Mark| {
            if let Some(i) = slots[point] {
                tags[i as usize] = mark;
            }
        };
        // The mouth has its own closed internal wall. Follow its depth
        // from the lip seam, including the far end visible in a shout.
        let mut mouth = None;
        if let (Some(seam), Some(inner)) = (ring::<38>(520, 7267), ring::<38>(537, 7282)) {
            let mut shade = |point, i: usize, tone: f32| {
                let j = i.min(38 - i) as f32;
                let arch = if j < 12. {
                    super::bell(j / 12.)
                } else {
                    -super::bell((19. - j) / 7.)
                };
                tag(
                    point,
                    Mark {
                        shade: 1. - tone,
                        lip: arch * super::bell((tone - 0.88).abs() / 0.12),
                        ..Mark::default()
                    },
                );
            };
            rows(
                inner,
                seam,
                &[0.46, 0.67, 0.81, 0.87, 0.90, 0.94, 0.98],
                &mut shade,
            );
            rows(
                seam,
                inner,
                &[
                    0.36, 0.29, 0.24, 0.20, 0.175, 0.155, 0.135, 0.12, 0.105, 0.095, 0.09,
                ],
                shade,
            );
            // Upper/lower center and both corners remain the same point
            // numbers through the one step of Catmull-Clark subdivision.
            if let [Some(top), Some(low), Some(left), Some(right)] =
                [0, 19, 12, 26].map(|i| slots[seam[i]].map(|n| n as usize))
            {
                mouth = Some([top, low, left, right]);
            }
        }
        // Each seed runs from the upper lid center towards the nose.
        // Pitch follows the iris most near the center, never tugging
        // the canthi or carrying the whole socket with the eyeball.
        for (a, b, c, d) in [(13352, 13359, 6785, 6838), (6756, 6763, 1, 54)] {
            let (Some(rim), Some(front)) = (ring::<28>(a, b), ring::<28>(c, d)) else {
                continue;
            };
            let mut lid = |point, i, level: f32| {
                let height = (i as f32 * std::f32::consts::TAU / 28.).cos();
                let strength = level.abs();
                let crease = if height >= 0. { 0.34 } else { 0.19 };
                let shade = if level < 0. {
                    0.32
                } else {
                    crease * strength.powi(8)
                };
                tag(
                    point,
                    Mark {
                        shade,
                        follow: height * height.abs() * strength,
                        exterior: if level > 0. { 1. } else { 0. },
                        lip: 0.,
                    },
                );
            };
            rows(front, rim, &[1., -0.87, -0.55, -0.23, -0.07], &mut lid);
            rows(
                rim,
                front,
                &[1., 0.94, 0.85, 0.75, 0.62, 0.47, 0.32, 0.19, 0.08],
                lid,
            );
        }
        Self { tags, mouth }
    }

    /// Reuse exactly the geometry's subdivision weights to preserve a
    /// smooth lip edge and continuous motion all the way around the lid.
    pub(in super::super) fn refine(&mut self, shares: &[Vec<(u32, f32)>]) {
        self.tags = shares
            .iter()
            .map(|parts| {
                let mut out = Mark::default();
                for &(n, weight) in parts {
                    let m = self.tags[n as usize];
                    out.shade += m.shade * weight;
                    out.follow += m.follow * weight;
                    out.exterior += m.exterior * weight;
                    out.lip += m.lip * weight;
                }
                out
            })
            .collect();
    }
}
