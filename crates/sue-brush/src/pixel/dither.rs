//! Ordered dithering: patterns that lay two colors pixel by pixel so the
//! eye mixes them. A pattern is fixed to the picture's pixels, so areas
//! laid beside each other, and strokes over each other, always fit.

/// After how many pixels every pattern repeats, both ways.
pub(crate) const WIDE: i64 = 8;

/// An ordered pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dither {
    /// Every other pixel, with plain color on both sides of it.
    Checker,
    /// Bayer's pattern of 2 by 2 pixels.
    Bayer2,
    /// Bayer's pattern of 4 by 4 pixels, the one pixel art uses most.
    #[default]
    Bayer4,
    /// Bayer's pattern of 8 by 8 pixels.
    Bayer8,
}

impl Dither {
    /// Every pattern, in the order they are offered.
    pub const ALL: [Self; 4] = [Self::Checker, Self::Bayer2, Self::Bayer4, Self::Bayer8];

    /// Its stable name in settings and documents.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Checker => "checker",
            Self::Bayer2 => "bayer2",
            Self::Bayer4 => "bayer4",
            Self::Bayer8 => "bayer8",
        }
    }

    /// The pattern named `id` ([`Self::id`]).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|dither| dither.id() == id)
    }

    /// How much of the second color there has to be before pixel
    /// `[x, y]` takes it: more than 0 and less than 1.
    #[must_use]
    pub fn threshold(self, [x, y]: [i64; 2]) -> f32 {
        let bits = match self {
            Self::Checker => return if (x ^ y) & 1 == 0 { 0.25 } else { 0.75 },
            Self::Bayer2 => 1,
            Self::Bayer4 => 2,
            Self::Bayer8 => 3,
        };
        // Bayer's matrix, a bit of each coordinate at a time.
        let value = (0..bits).fold(0, |value, bit| {
            let (x, y) = (x >> bit & 1, y >> bit & 1);
            value * 4 + (x ^ y) * 2 + y
        });
        (value as f32 + 0.5) / (1 << (2 * bits)) as f32
    }

    /// `true` where pixel `at` takes the second color when it makes up
    /// `share` (0 to 1) of the area.
    #[must_use]
    pub fn takes(self, at: [i64; 2], share: f32) -> bool {
        share > self.threshold(at)
    }
}

/// How an area or a stroke is dithered: some of its pixels take the
/// drawing color; those between take the other one, or stay as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DitherMix {
    /// The pattern.
    pub pattern: Dither,
    /// How many of a hundred pixels take the drawing color.
    pub percent: u8,
    /// Those between take the other color (the sub color while drawing
    /// with the main one).
    pub both: bool,
}

impl Default for DitherMix {
    fn default() -> Self {
        Self {
            pattern: Dither::default(),
            percent: 50,
            both: false,
        }
    }
}

impl DitherMix {
    /// `true` where pixel `at` takes the drawing color.
    #[must_use]
    pub fn takes(self, at: [i64; 2]) -> bool {
        self.pattern.takes(at, f32::from(self.percent) / 100.0)
    }

    /// The part of `mask` (the pixels of a box `wide` across, whose first
    /// is pixel `at` of the picture) that takes the drawing color, or
    /// with `between` the rest of it.
    #[must_use]
    pub fn part(self, mask: &[u8], wide: u32, at: [i64; 2], between: bool) -> Vec<u8> {
        let wide = wide.max(1) as usize;
        mask.iter()
            .enumerate()
            .map(|(i, cover)| {
                let pixel = [at[0] + (i % wide) as i64, at[1] + (i / wide) as i64];
                if self.takes(pixel) == between {
                    0
                } else {
                    *cover
                }
            })
            .collect()
    }

    /// As a brush preset keeps it.
    #[must_use]
    pub fn to_text(self) -> String {
        let between = if self.both { "both" } else { "one" };
        format!("{} {} {between}", self.pattern.id(), self.percent)
    }

    /// Reads [`Self::to_text`].
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        Some(Self {
            pattern: Dither::from_id(words.next()?)?,
            percent: words.next()?.parse::<u8>().ok()?.min(100),
            both: words.next()? == "both",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(dither: Dither, share: f32, n: i64) -> Vec<String> {
        (0..n)
            .map(|y| {
                (0..n)
                    .map(|x| {
                        if dither.takes([x, y], share) {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn bayers_patterns_are_his_matrices() {
        let matrix = |dither: Dither, n: i64| -> Vec<i64> {
            (0..n * n)
                .map(|i| (dither.threshold([i % n, i / n]) * (n * n) as f32) as i64)
                .collect()
        };
        assert_eq!(matrix(Dither::Bayer2, 2), [0, 2, 3, 1]);
        assert_eq!(
            matrix(Dither::Bayer4, 4),
            [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
        );
        let mut eight = matrix(Dither::Bayer8, 8);
        eight.sort_unstable();
        assert_eq!(eight, (0..64).collect::<Vec<_>>(), "each level once");
    }

    #[test]
    fn half_is_a_checker_and_the_ends_are_plain() {
        for dither in Dither::ALL {
            let half: usize = rows(dither, 0.5, 8).concat().matches('#').count();
            assert_eq!(half, 32, "{dither:?}");
            assert!(!rows(dither, 0.0, 8).concat().contains('#'));
            assert!(!rows(dither, 1.0, 8).concat().contains('.'));
            assert_eq!(Dither::from_id(dither.id()), Some(dither));
        }
        for dither in Dither::ALL {
            assert_eq!(rows(dither, 0.5, 4), ["#.#.", ".#.#", "#.#.", ".#.#"]);
        }
        // Left of the picture and above it the pattern goes on.
        for dither in Dither::ALL {
            for at in [[-3, -5], [-8, 2], [5, -1]] {
                let on = at.map(|v: i64| v + 16);
                assert_eq!(dither.threshold(at), dither.threshold(on));
            }
        }
    }

    #[test]
    fn a_mix_divides_an_area_in_two_and_is_kept_as_text() {
        let mix = DitherMix {
            pattern: Dither::Bayer8,
            percent: 30,
            both: true,
        };
        assert_eq!(DitherMix::from_text(&mix.to_text()), Some(mix));
        assert_eq!(DitherMix::from_text("bayer3 50 one"), None);
        let mask: Vec<u8> = (0..240_u8).collect();
        let at = [-5, 3];
        let (ink, rest) = (
            mix.part(&mask, 16, at, false),
            mix.part(&mask, 16, at, true),
        );
        for (i, cover) in mask.iter().enumerate() {
            assert_eq!(ink[i] + rest[i], *cover, "one of them has it");
            assert!(ink[i] == 0 || rest[i] == 0);
        }
        // The same picture pixel is the same in every box it lies in.
        let moved = mix.part(&mask[1..], 16, [at[0] + 1, at[1]], false);
        assert_eq!(moved[..15], ink[1..16]);
    }
}
