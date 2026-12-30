//! The exact inks a picture remembers: colors picked by their C, M, Y and
//! K while a printer profile was loaded, or read from a CMYK file. They
//! are kept on the picture, so they undo, save and open with it.

use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Value};
use sue_io::press::{ExactColor, Inks, PressProfile};

/// The picture's exact colors (`Bytes`): a version, then for each color
/// its R, G and B and its four inks as big-endian 16 bits.
pub const EXACT_INKS: &str = "print.exact_inks";

const VERSION: u8 = 1;
const EACH: usize = 11;

/// The most exact colors a picture remembers.
pub const MOST: usize = 1024;

/// The exact colors of `picture`, oldest first.
#[must_use]
pub fn exact(arena: &Arena, picture: EntityId) -> Vec<ExactColor> {
    let Some(Value::Bytes(bytes)) = arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(EXACT_INKS))
    else {
        return Vec::new();
    };
    let Some((&VERSION, colors)) = bytes.split_first() else {
        return Vec::new();
    };
    colors
        .as_chunks::<EACH>()
        .0
        .iter()
        .take(MOST)
        .map(|color| ExactColor {
            rgb: [color[0], color[1], color[2]],
            inks: std::array::from_fn(|ink| {
                u16::from_be_bytes([color[3 + ink * 2], color[4 + ink * 2]])
            }),
        })
        .collect()
}

/// [`EXACT_INKS`] of `colors`.
#[must_use]
pub fn value(colors: &[ExactColor]) -> Value {
    let mut bytes = Vec::with_capacity(1 + colors.len() * EACH);
    bytes.push(VERSION);
    for color in colors.iter().take(MOST) {
        bytes.extend(color.rgb);
        bytes.extend(color.inks.iter().flat_map(|ink| ink.to_be_bytes()));
    }
    Value::Bytes(bytes)
}

/// Makes `colors` the exact colors of `picture`.
#[must_use]
pub fn remember(picture: EntityId, colors: &[ExactColor]) -> SetProperty {
    SetProperty::new(picture, EXACT_INKS, value(colors))
}

/// The color to paint `inks` with in a picture whose exact colors are
/// `known`: the one it already has for them, or the way they print moved
/// to the nearest color without inks of its own. Black ink alone stays a
/// pure gray while grays print in black (`black_only`); anything else
/// keeps off the pure grays, whose inks are not its to change.
#[must_use]
pub fn color_for(
    press: &PressProfile,
    black_only: bool,
    known: &[ExactColor],
    inks: Inks,
) -> [u8; 3] {
    if let Some(color) = known.iter().find(|color| color.inks == inks) {
        return color.rgb;
    }
    let first = press.color_of(inks);
    let gray = black_only && inks[..3] == [0; 3];
    let free = |rgb: [u8; 3]| {
        let is_gray = rgb[0] == rgb[1] && rgb[1] == rgb[2];
        is_gray == gray && known.iter().all(|color| color.rgb != rgb)
    };
    if free(first) {
        return first;
    }
    // A picture's few colors leave room close by.
    for reach in 1..=16_i16 {
        let mut best: Option<(i16, [u8; 3])> = None;
        for r in -reach..=reach {
            for g in -reach..=reach {
                for b in -reach..=reach {
                    let off = [r, g, b];
                    if off.iter().all(|step| step.abs() < reach) {
                        continue;
                    }
                    let moved: [i16; 3] = std::array::from_fn(|c| i16::from(first[c]) + off[c]);
                    let Ok(rgb) = <[u8; 3]>::try_from(
                        moved
                            .iter()
                            .filter_map(|&v| u8::try_from(v).ok())
                            .collect::<Vec<_>>(),
                    ) else {
                        continue;
                    };
                    let far = off.iter().map(|step| step * step).sum();
                    if best.is_none_or(|(least, _)| far < least) && free(rgb) {
                        best = Some((far, rgb));
                    }
                }
            }
        }
        if let Some((_, rgb)) = best {
            return rgb;
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::Entity;
    use sue_io::press::{BLACK, Separation};

    fn press() -> PressProfile {
        let bytes = include_bytes!("../../sue-io/src/press/test-press.icc");
        PressProfile::from_icc(bytes.to_vec()).unwrap()
    }

    #[test]
    fn exact_colors_are_kept_on_the_picture() {
        let mut arena = Arena::new();
        let picture = Entity::empty("Page", sue_model::class::IMAGE);
        let id = picture.id();
        arena.insert(picture);
        assert!(exact(&arena, id).is_empty());
        let colors = [
            ExactColor {
                rgb: [1, 2, 3],
                inks: [4, 500, 60_000, u16::MAX],
            },
            ExactColor {
                rgb: [0; 3],
                inks: BLACK,
            },
        ];
        let mut stack = sue_core::UndoStack::new();
        stack.apply(&mut arena, remember(id, &colors)).unwrap();
        assert_eq!(exact(&arena, id), colors);
        stack.undo(&mut arena).unwrap();
        assert!(exact(&arena, id).is_empty());
        // Bytes that are not such a list name no color.
        let odd = SetProperty::new(id, EXACT_INKS, Value::Bytes(vec![9, 1, 2]));
        stack.apply(&mut arena, odd).unwrap();
        assert!(exact(&arena, id).is_empty());
    }

    #[test]
    fn every_pick_gets_a_color_of_its_own_and_keeps_off_the_grays() {
        let press = press();
        let mut known: Vec<ExactColor> = Vec::new();
        // Shades that look alike on the screen, and all steps of black.
        let picks = (0..=20_u16)
            .map(|step| [65_535, 65_535, 40_000 + step * 40, 65_535])
            .chain((0..=100).map(|k| [0, 0, 0, (k * 65_535 / 100) as u16]));
        for inks in picks {
            let rgb = color_for(&press, true, &known, inks);
            assert!(known.iter().all(|color| color.rgb != rgb), "{inks:?}");
            let gray = rgb[0] == rgb[1] && rgb[1] == rgb[2];
            assert_eq!(gray, inks[..3] == [0; 3], "{inks:?} {rgb:?}");
            known.push(ExactColor { rgb, inks });
            assert_eq!(color_for(&press, true, &known, inks), rgb, "picked again");
        }
        let own = Separation::new(press.clone(), true, &known);
        for color in &known {
            assert_eq!(own.inks_of(color.rgb), color.inks);
        }
        assert_eq!(color_for(&press, true, &[], BLACK), [0; 3]);
        // Where grays print in four inks, black alone is a color as well.
        assert_ne!(color_for(&press, false, &[], BLACK), [0; 3]);
    }
}
