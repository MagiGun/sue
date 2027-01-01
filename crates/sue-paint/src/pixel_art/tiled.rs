//! View, Tiled: the picture shows again and again around itself, and what
//! leaves it at one side comes in at the other. For patterns and ground
//! tiles whose sides have to meet.

use egui::{Pos2, Shape, TextureId};
use sue_core::Arena;

use crate::brush::SAME;
use crate::canvas::fill::{flooded, like};
use crate::canvas::view::picture_quad;
use crate::fill::{AreaSettings, Look};
use crate::select::{Op, Selection};
use crate::studio::SuePaint;
use crate::studio::later::Stop;
use crate::vector::Line;

/// Which sides of a picture meet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tiled {
    /// Left and right.
    pub across: bool,
    /// Top and bottom.
    pub down: bool,
}

/// After so many rounds a fill that still finds more on the other side
/// stops looking.
const ROUNDS: usize = 256;

impl Tiled {
    pub(crate) fn is_on(self) -> bool {
        self.across || self.down
    }

    /// Where the picture shows, in pictures to the right and down: itself
    /// first, then the ones around it.
    pub(crate) fn places(self) -> Vec<[i64; 2]> {
        let along = |on: bool| if on { -1..=1 } else { 0..=0 };
        let mut places: Vec<[i64; 2]> = along(self.down)
            .flat_map(|y| along(self.across).map(move |x| [x, y]))
            .collect();
        places.sort_by_key(|place| *place != [0, 0]);
        places
    }

    /// Which of [`Self::places`] picture point `at` lies in, the nearest
    /// one when it lies past them all.
    pub(crate) fn place_of(self, at: [f32; 2], size: [u32; 2]) -> [i64; 2] {
        let on = [self.across, self.down];
        [0, 1].map(|i| {
            if on[i] && size[i] > 0 {
                ((at[i] / size[i] as f32).floor() as i64).clamp(-1, 1)
            } else {
                0
            }
        })
    }

    /// Point `at` of a picture around it as the point of the picture
    /// itself that shows there.
    pub(crate) fn inside(self, at: [f32; 2], size: [u32; 2]) -> [f32; 2] {
        let place = self.place_of(at, size);
        [0, 1].map(|i| at[i] - place[i] as f32 * size[i] as f32)
    }

    /// The copies a stroke is laid in so it comes in where it leaves:
    /// each of `copies` once for every picture the pen can reach, when the
    /// stroke starts in the one at `place`. The first stays the first.
    pub(crate) fn copies(
        self,
        size: [u32; 2],
        place: [i64; 2],
        copies: &[[f32; 6]],
    ) -> Vec<[f32; 6]> {
        let mut out = Vec::new();
        for around in self.places() {
            // Seen from the picture it starts in the others lie here.
            let by = [0, 1].map(|i| {
                let other = around[i] - place[i];
                // Itself first, whatever it starts in.
                let other = if around[i] == 0 {
                    0
                } else if other == 0 {
                    -place[i]
                } else {
                    other
                };
                -other as f32 * size[i] as f32
            });
            out.extend(
                copies
                    .iter()
                    .map(|[a, b, c, d, e, f]| [*a, *b, *c, *d, e + by[0], f + by[1]]),
            );
        }
        out
    }

    /// What `area` gives for the picture and for every one around it,
    /// moved by so many pixels, together.
    pub(crate) fn together(
        self,
        size: [u32; 2],
        mut area: impl FnMut([f32; 2]) -> Selection,
    ) -> Selection {
        let mut all = area([0.0; 2]);
        for [x, y] in self.places().into_iter().skip(1) {
            let by = [x as f32 * size[0] as f32, y as f32 * size[1] as f32];
            all.apply(&area(by), Op::Add);
        }
        all
    }

    /// The pictures around the one whose corners are `corners`, drawn with
    /// the same texture.
    pub(crate) fn around(self, texture: TextureId, corners: [Pos2; 4], opacity: f32) -> Vec<Shape> {
        let (right, down) = (corners[1] - corners[0], corners[3] - corners[0]);
        (self.places().into_iter().skip(1))
            .map(|[x, y]| {
                let by = right * x as f32 + down * y as f32;
                picture_quad(texture, corners.map(|corner| corner + by), opacity)
            })
            .collect()
    }

    /// [`flooded`], going on at the other side wherever it reaches one.
    pub(crate) fn flooded(
        self,
        look: &Look<'_>,
        seeds: &[[u32; 2]],
        settings: &AreaSettings,
        stop: Stop<'_>,
    ) -> Option<Selection> {
        let mut area = flooded(look, seeds, settings, stop)?;
        if !self.is_on() || !settings.connected_only {
            return Some(area);
        }
        let first = look.at(*seeds.first()?);
        let alike = |at: [u32; 2]| like(first, look.at(at), settings.tolerance);
        for _ in 0..ROUNDS {
            let beyond: Vec<[u32; 2]> = self
                .sides(area.size())
                .into_iter()
                .filter(|[from, to]| {
                    area.value(from[0], from[1]) > 0
                        && area.value(to[0], to[1]) == 0
                        && alike(*from)
                        && alike(*to)
                })
                .map(|[_, to]| to)
                .collect();
            if beyond.is_empty() || stop() {
                break;
            }
            for seed in beyond {
                if area.value(seed[0], seed[1]) == 0 {
                    area.apply(&crate::fill::area(look, seed, settings, stop)?, Op::Add);
                }
            }
        }
        Some(area)
    }

    /// Every pixel at a side that meets another, with the one it meets.
    fn sides(self, [w, h]: [u32; 2]) -> Vec<[[u32; 2]; 2]> {
        let mut out = Vec::new();
        if w == 0 || h == 0 {
            return out;
        }
        if self.across {
            for y in 0..h {
                out.extend([[[0, y], [w - 1, y]], [[w - 1, y], [0, y]]]);
            }
        }
        if self.down {
            for x in 0..w {
                out.extend([[[x, 0], [x, h - 1]], [[x, h - 1], [x, 0]]]);
            }
        }
        out
    }
}

impl SuePaint {
    /// Which sides of the picture in focus meet.
    pub(crate) fn tiled(&self) -> Tiled {
        self.doc().map(|doc| doc.tiled).unwrap_or_default()
    }

    /// A figure's `line` laid in every picture shown.
    pub(crate) fn tiled_line(&self, mut line: Line, arena: &Arena) -> Line {
        let tiled = self.tiled();
        if tiled.is_on()
            && let Some(size) = self.picture_size(self.active, arena)
        {
            line.copies = tiled.copies(size, [0, 0], &[SAME]);
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Tiled = Tiled {
        across: true,
        down: true,
    };

    #[test]
    fn a_pen_anywhere_in_the_pictures_shown_paints_in_the_picture() {
        let size = [16, 10];
        for tiled in [
            BOTH,
            Tiled {
                down: false,
                ..BOTH
            },
            Tiled {
                across: false,
                ..BOTH
            },
        ] {
            let on = [tiled.across, tiled.down];
            let reach = |i: usize| if on[i] { -1..=1 } else { 0..=0 };
            for start in tiled.places() {
                let copies = tiled.copies(size, start, &[SAME]);
                assert_eq!(copies.len(), if tiled == BOTH { 9 } else { 3 });
                assert_eq!(copies[0], SAME, "the pen's own first");
                for (x, y) in reach(0).flat_map(|x| reach(1).map(move |y| (x, y))) {
                    // The pen in the picture at [x, y], read from the one
                    // the stroke started in.
                    let pen = [
                        (x - start[0]) as f32 * 16.0 + 3.0,
                        (y - start[1]) as f32 * 10.0 + 7.0,
                    ];
                    let inside = copies
                        .iter()
                        .filter(|copy| [pen[0] + copy[4], pen[1] + copy[5]] == [3.0, 7.0])
                        .count();
                    assert_eq!(inside, 1, "{tiled:?} from {start:?} at {x}, {y}");
                }
            }
        }
        assert_eq!(Tiled::default().copies(size, [0, 0], &[SAME]), [SAME]);
    }

    #[test]
    fn a_point_of_a_picture_around_it_is_the_same_point_inside() {
        let size = [16, 10];
        assert_eq!(BOTH.inside([-1.0, 12.0], size), [15.0, 2.0]);
        assert_eq!(BOTH.inside([3.5, 4.5], size), [3.5, 4.5]);
        let across = Tiled {
            across: true,
            down: false,
        };
        assert_eq!(across.inside([17.0, 12.0], size), [1.0, 12.0]);
        assert_eq!(Tiled::default().inside([-1.0, 12.0], size), [-1.0, 12.0]);
    }

    #[test]
    fn a_fill_goes_on_at_the_other_side() {
        // Two walls: the middle, and the two ends that meet.
        let row = "..#....#..";
        let pixels: Vec<u8> = (0..4)
            .flat_map(|_| row.chars())
            .flat_map(|c| if c == '#' { [0, 0, 0, 255] } else { [0; 4] })
            .collect();
        let look = Look::pixels(pixels, [10, 4]).unwrap();
        let settings = AreaSettings {
            exact: true,
            ..AreaSettings::default()
        };
        let filled = |tiled: Tiled, at: [u32; 2]| -> String {
            let area = tiled.flooded(&look, &[at], &settings, &|| false).unwrap();
            (0..10)
                .map(|x| if area.value(x, 2) > 0 { '#' } else { '.' })
                .collect()
        };
        assert_eq!(filled(Tiled::default(), [0, 0]), "##........");
        assert_eq!(filled(BOTH, [0, 0]), "##......##");
        assert_eq!(filled(BOTH, [4, 0]), "...####...");
        // Reaching under a wall at the side is not reaching the side.
        let settings = AreaSettings::default();
        let pixels: Vec<u8> = (0..4)
            .flat_map(|_| "#....#....".chars())
            .flat_map(|c| if c == '#' { [0, 0, 0, 255] } else { [0; 4] })
            .collect();
        let look = Look::pixels(pixels, [10, 4]).unwrap();
        let area = BOTH
            .flooded(&look, &[[2, 0]], &settings, &|| false)
            .unwrap();
        assert_eq!(area.value(9, 2), 0);
        assert_eq!(area.value(7, 2), 0);
    }
}
