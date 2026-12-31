//! A set of tiles: the part of a layer that is painted again.

use super::tile::{TILE, TileKey};
use crate::raster::PixelRect;

/// Some tiles of a layer, asked about for every row a dab lays: a bit
/// for each tile of the box around them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileSet {
    /// The first column and row, and how many of each.
    at: [i32; 2],
    size: [usize; 2],
    inside: Vec<bool>,
    count: usize,
}

impl TileSet {
    /// The tiles `keys`.
    #[must_use]
    pub fn new(keys: impl IntoIterator<Item = TileKey>) -> Self {
        let keys: Vec<TileKey> = keys.into_iter().collect();
        let Some(first) = keys.first() else {
            return Self::default();
        };
        let (mut low, mut high) = ([first.x, first.y], [first.x, first.y]);
        for key in &keys {
            low = [low[0].min(key.x), low[1].min(key.y)];
            high = [high[0].max(key.x), high[1].max(key.y)];
        }
        let size = [
            (high[0] - low[0]) as usize + 1,
            (high[1] - low[1]) as usize + 1,
        ];
        let mut out = Self {
            at: low,
            size,
            inside: vec![false; size[0] * size[1]],
            count: 0,
        };
        for key in keys {
            if let Some(at) = out.index(key)
                && !std::mem::replace(&mut out.inside[at], true)
            {
                out.count += 1;
            }
        }
        out
    }

    /// The tiles that layer pixels `rect` lie in.
    #[must_use]
    pub fn of_rect(rect: PixelRect) -> Self {
        if rect.is_empty() {
            return Self::default();
        }
        let (a, b) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        let size = [(b.x - a.x) as usize + 1, (b.y - a.y) as usize + 1];
        Self {
            at: [a.x, a.y],
            size,
            inside: vec![true; size[0] * size[1]],
            count: size[0] * size[1],
        }
    }

    fn index(&self, key: TileKey) -> Option<usize> {
        let (x, y) = (
            usize::try_from(key.x - self.at[0]).ok()?,
            usize::try_from(key.y - self.at[1]).ok()?,
        );
        (x < self.size[0] && y < self.size[1]).then(|| y * self.size[0] + x)
    }

    /// Whether `key` is one of them.
    #[must_use]
    pub fn has(&self, key: TileKey) -> bool {
        self.index(key).is_some_and(|at| self.inside[at])
    }

    /// How many there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The tiles, by row, then column.
    pub fn keys(&self) -> impl Iterator<Item = TileKey> + '_ {
        let [x, y] = self.at;
        self.inside
            .iter()
            .enumerate()
            .filter(|(_, inside)| **inside)
            .map(move |(at, _)| TileKey {
                x: x + (at % self.size[0]) as i32,
                y: y + (at / self.size[0]) as i32,
            })
    }

    /// The layer pixels of the box around them.
    #[must_use]
    pub fn rect(&self) -> PixelRect {
        PixelRect {
            x0: self.at[0] * TILE,
            y0: self.at[1] * TILE,
            x1: (self.at[0] + self.size[0] as i32) * TILE,
            y1: (self.at[1] + self.size[1] as i32) * TILE,
        }
    }

    /// Whether the layer pixels `rect` meet one of them.
    #[must_use]
    pub fn meets(&self, rect: PixelRect) -> bool {
        let all = self.rect();
        let rect = PixelRect {
            x0: rect.x0.max(all.x0),
            y0: rect.y0.max(all.y0),
            x1: rect.x1.min(all.x1),
            y1: rect.y1.min(all.y1),
        };
        if self.is_empty() || rect.x0 >= rect.x1 || rect.y0 >= rect.y1 {
            return false;
        }
        let (a, b) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        (a.y..=b.y).any(|y| (a.x..=b.x).any(|x| self.has(TileKey { y, x })))
    }

    /// These tiles and every one within `by` pixels of them.
    #[must_use]
    pub fn grown(&self, by: i32) -> Self {
        if by <= 0 || self.is_empty() {
            return self.clone();
        }
        let reach = (by + TILE - 1) / TILE;
        Self::new(self.keys().flat_map(|key| {
            (-reach..=reach).flat_map(move |y| {
                (-reach..=reach).map(move |x| TileKey {
                    y: key.y + y,
                    x: key.x + x,
                })
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_knows_its_tiles_and_what_meets_them() {
        let key = |x, y| TileKey { y, x };
        let set = TileSet::new([key(3, -1), key(-2, 4), key(3, -1)]);
        assert_eq!(set.len(), 2);
        assert_eq!(set.keys().collect::<Vec<_>>(), [key(3, -1), key(-2, 4)]);
        assert!(set.has(key(3, -1)) && !set.has(key(0, 0)) && !set.has(key(9, 9)));
        let rect = |x0, y0, x1, y1| PixelRect { x0, y0, x1, y1 };
        assert!(set.meets(rect(255, -1, 256, 0)), "its last pixel");
        assert!(!set.meets(rect(256, -64, 300, 0)));
        assert!(!set.meets(rect(0, 0, 60, 60)), "between them");
        assert!(set.meets(rect(-1000, -1000, 1000, 1000)));
        assert!(!set.meets(rect(200, -10, 200, 10)), "nothing");
        assert_eq!(TileSet::of_rect(rect(-1, 0, 65, 64)).len(), 3);
        assert_eq!(TileSet::new([key(0, 0)]).grown(1).len(), 9);
        assert_eq!(TileSet::new([key(0, 0)]).grown(65).len(), 25);
        assert!(!TileSet::default().meets(rect(0, 0, 9, 9)));
        assert!(TileSet::default().is_empty());
    }
}
