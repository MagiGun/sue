//! The exact inks a picture remembers: colors picked by their C, M, Y and
//! K while a printer profile was loaded, or read from a CMYK file. They
//! are kept on the picture, so they undo, save and open with it.

use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Value};
use sue_io::press::ExactColor;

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

/// Adds `colors` to the exact colors of `picture`. Those it has keep their
/// inks. `None` when none of them is new.
#[must_use]
pub fn add(arena: &Arena, picture: EntityId, colors: &[ExactColor]) -> Option<SetProperty> {
    let mut all = exact(arena, picture);
    let before = all.len();
    for color in colors {
        if all.len() < MOST && all.iter().all(|known| known.rgb != color.rgb) {
            all.push(*color);
        }
    }
    (all.len() > before).then(|| remember(picture, &all))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::Entity;
    use sue_io::press::BLACK;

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
        // A color keeps the inks it was given first.
        let other = ExactColor {
            inks: [0; 4],
            ..colors[0]
        };
        assert!(add(&arena, id, &[other]).is_none());
        let new = ExactColor {
            rgb: [9; 3],
            ..other
        };
        let step = add(&arena, id, &[other, new]).unwrap();
        stack.apply(&mut arena, step).unwrap();
        assert_eq!(exact(&arena, id), [colors[0], colors[1], new]);
        stack.undo(&mut arena).unwrap();
        assert_eq!(exact(&arena, id), colors);
        stack.undo(&mut arena).unwrap();
        assert!(exact(&arena, id).is_empty());
        // Bytes that are not such a list name no color.
        let odd = SetProperty::new(id, EXACT_INKS, Value::Bytes(vec![9, 1, 2]));
        stack.apply(&mut arena, odd).unwrap();
        assert!(exact(&arena, id).is_empty());
    }
}
