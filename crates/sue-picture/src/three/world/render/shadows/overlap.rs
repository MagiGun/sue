//! Keep common pixels inline. Three more distinct surfaces are needed only
//! where at least four silhouettes actually meet. Allocate those depths in
//! small runs. A single line need not double a whole 768 by 768 light map.
use super::{Block, Cell, EMPTY, Map};

const RUN: usize = 128;

#[derive(Default)]
pub(super) struct Overlap {
    runs: Vec<Vec<Cell>>,
    exhausted: bool,
}

impl Overlap {
    fn cell(&mut self, index: usize, count: usize) -> Option<&mut Cell> {
        let slots = count.div_ceil(RUN);
        if self.runs.is_empty() {
            if self.exhausted || self.runs.try_reserve_exact(slots).is_err() {
                self.exhausted = true;
                return None;
            }
            self.runs.resize_with(slots, Vec::new);
        }
        let run = &mut self.runs[index / RUN];
        if run.is_empty() {
            if self.exhausted || run.try_reserve_exact(RUN).is_err() {
                self.exhausted = true;
                return None;
            }
            run.resize(RUN, Cell::CLEAR);
        }
        Some(&mut run[index % RUN])
    }

    fn get(&self, index: usize) -> Option<Cell> {
        self.runs.get(index / RUN)?.get(index % RUN).copied()
    }
}

impl Cell {
    /// Keep the three nearest members in light order. Return a displaced
    /// surface only when the pixel has more than three distinct members.
    fn insert(&mut self, mut block: Block) -> Option<Block> {
        let source = block.source();
        if source == EMPTY {
            return None;
        }
        for slot in &mut self.0 {
            if slot.source() == source {
                // A nearer hit may already be in the preceding slot.
                if block.source() != source || block.nearer(*slot) {
                    *slot = block;
                }
                return None;
            }
            if block.nearer(*slot) {
                std::mem::swap(&mut block, slot);
                if block.source() == EMPTY {
                    return None;
                }
            }
        }
        Some(block)
    }

    fn remove(&mut self, source: u32) {
        if let Some(k) = self.0.iter().position(|block| block.source() == source) {
            self.0[k..].rotate_left(1);
            self.0[2] = Block::CLEAR;
        }
    }
}

impl Map {
    pub(super) fn put(&mut self, index: usize, block: Block) {
        let Some(behind) = self.cells[index].insert(block) else {
            return;
        };
        if let Some(extra) = self.extra.cell(index, self.cells.len()) {
            if behind.source() != block.source() {
                // A later triangle may move a member into the front three.
                extra.remove(block.source());
            }
            // The two nearest remaining blockers and the strongest below
            // them survive. A receiver skips its own member at either depth.
            extra.put(behind);
        }
    }

    pub(super) fn blocked(&self, index: usize, receiver: u32, height: f32) -> f32 {
        let front = self.cells[index];
        let shade = front.blocked(receiver, height);
        if shade < 1.
            && front.0[2].height > height
            && let Some(extra) = self.extra.get(index)
        {
            return shade + (1. - shade) * extra.blocked(receiver, height);
        }
        shade
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Axes, COVER_SCALE};
    use super::*;

    fn map(len: usize) -> Map {
        Map {
            axes: Axes::new([0., 0., 1.]),
            origin: [0.; 2],
            cell: 1.,
            size: [len, 1],
            cells: vec![Cell::CLEAR; len],
            extra: Overlap::default(),
            radius: 0.,
            darken: [1.; 3],
            slopes: Vec::new(),
        }
    }

    #[test]
    fn toggling_the_receivers_cast_or_adding_a_prop_behind_keeps_the_shadow() {
        let mut entries = [
            Block::new(1, 5., 0.1),
            Block::new(2, 4., 0.1),
            Block::new(3, 3., 0.9),
            Block::new(4, 2., 1.),
            Block::new(5, 1., 1.),
        ];
        for turn in 0..entries.len() {
            for reverse in [true, false] {
                let mut order = entries;
                if reverse {
                    order.reverse();
                }
                for omit in [EMPTY, 4, 5, 0] {
                    let mut shadows = map(1);
                    for hit in order {
                        if hit.source() != omit && (omit != 0 || hit.source() < 4) {
                            shadows.put(0, hit);
                        }
                    }
                    let expected = 1. - 0.9 * 0.9 * 0.1;
                    assert!(
                        (shadows.tap(0., 0., 2.25, 4, [0.; 2]) - expected).abs() < 1e-6,
                        "turn {turn}"
                    );
                    assert!((shadows.blocked(0, 4, 1.25) - expected).abs() < 1e-6);
                }
            }
            entries.rotate_left(1);
        }
    }

    fn verify(stacks: &Map, expected: &[Block]) {
        for ignore in 0..=6 {
            for h in -1..=9 {
                let height = h as f32;
                let t: f32 = expected
                    .iter()
                    .filter(|b| b.height > height && b.source() != ignore)
                    .map(|b| 1. - b.coverage() as f32 / COVER_SCALE)
                    .product();
                let actual = stacks.blocked(0, ignore, height);
                assert!(
                    (actual - (1. - t)).abs() < 1e-6,
                    "receiver {ignore}, depth {height}, {actual} vs {t}"
                );
            }
        }
    }

    #[test]
    fn every_six_layer_order_and_promoted_face_matches_full_depth() {
        fn arrange(entries: &mut [Block; 6], start: usize) {
            if start < entries.len() {
                for k in start..entries.len() {
                    entries.swap(start, k);
                    arrange(entries, start + 1);
                    entries.swap(start, k);
                }
                return;
            }
            let mut shadows = map(1);
            for hit in *entries {
                shadows.put(0, hit);
            }
            verify(&shadows, entries);
            // Move the last face into the first slot. A subsequent back
            // face of the same source must not hide any other blocker.
            shadows.put(0, Block::new(6, 9., 0.5));
            shadows.put(0, Block::new(6, 7., 1.));
            let mut moved = *entries;
            *moved.iter_mut().find(|b| b.source() == 6).unwrap() = Block::new(6, 9., 0.5);
            verify(&shadows, &moved);
        }
        let mut faces =
            std::array::from_fn(|i| Block::new(i as u32 + 1, (6 - i) as f32, (i + 1) as f32 / 8.));
        arrange(&mut faces, 0);
    }

    #[test]
    fn only_overlapping_run_allocates_and_exhaustion_keeps_nearest_members() {
        let mut shadows = map(3 * RUN);
        let at = RUN;
        for hit in 1..=3 {
            shadows.put(at, Block::new(hit, hit as f32, 0.5));
        }
        assert!(shadows.extra.runs.is_empty());
        shadows.put(at, Block::new(4, 4., 0.5));
        assert_eq!(shadows.extra.runs.iter().map(Vec::len).sum::<usize>(), RUN);
        assert_eq!(shadows.blocked(at, 0, 0.), 0.9375);
        assert_eq!(shadows.blocked(at - 1, 0, 0.), 0.);
        shadows.extra.exhausted = true;
        for hit in 1..=6 {
            shadows.put(at - 1, Block::new(hit, hit as f32, 0.5));
        }
        assert_eq!(shadows.cells[at - 1].0.map(Block::source), [6, 5, 4]);
        assert_eq!(shadows.blocked(at - 1, 0, 0.), 0.875);
        assert_eq!(shadows.blocked(at, 0, 0.), 0.9375);
    }
}
