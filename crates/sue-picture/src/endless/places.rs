//! Views of an endless canvas kept under a name, to come back to. The
//! picture holds them all in one property, [`PLACES`], in their order.

use std::collections::BTreeMap;

use sue_core::{Arena, EntityId, Value};

use super::cell::Cell;
use crate::doc::Edit;

/// The views kept of an endless canvas (a `List` of `Map`s, on the
/// picture).
pub const PLACES: &str = "sue.paint.places";

/// A view kept under a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// What people read.
    pub name: String,
    /// The cell under the middle of the view, and where in it that is.
    pub cell: Cell,
    pub at: [f64; 2],
    /// Points of the screen for a unit of the cell.
    pub zoom: f64,
    /// Clockwise, in degrees.
    pub turn: f64,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
}

impl Spot {
    fn value(&self) -> Value {
        let parts = [
            ("name", Value::Text(self.name.clone())),
            ("cell", Value::Bytes(self.cell.to_bytes())),
            ("at", Value::Vec2(self.at)),
            ("zoom", Value::Float(self.zoom)),
            ("turn", Value::Float(self.turn)),
            ("flip_h", Value::Bool(self.flip[0])),
            ("flip_v", Value::Bool(self.flip[1])),
        ];
        Value::Map(BTreeMap::from(
            parts.map(|(name, value)| (name.to_owned(), value)),
        ))
    }

    /// The view `value` holds, if it is one that can be shown.
    fn of(value: &Value) -> Option<Self> {
        let Value::Map(map) = value else {
            return None;
        };
        let float = |name: &str| match map.get(name) {
            Some(Value::Float(value)) if value.is_finite() => Some(*value),
            _ => None,
        };
        let flag = |name: &str| map.get(name).and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            name: match map.get("name") {
                Some(Value::Text(name)) => name.clone(),
                _ => String::new(),
            },
            cell: match map.get("cell") {
                Some(Value::Bytes(bytes)) => Cell::from_bytes(bytes)?,
                _ => return None,
            },
            at: match map.get("at") {
                Some(Value::Vec2(at)) if at.iter().all(|v| v.is_finite()) => *at,
                _ => return None,
            },
            zoom: float("zoom").filter(|zoom| (1e-3..1e3).contains(zoom))?,
            turn: float("turn").unwrap_or(0.0),
            flip: [flag("flip_h"), flag("flip_v")],
        })
    }
}

/// The views kept of `picture`, in their order. One that cannot be read
/// is left out.
#[must_use]
pub fn kept(arena: &Arena, picture: EntityId) -> Vec<Spot> {
    let value = arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(PLACES));
    match value {
        Some(Value::List(all)) => all.iter().filter_map(Spot::of).collect(),
        _ => Vec::new(),
    }
}

/// The edit named `label` that keeps `spots`, and no other views.
#[must_use]
pub fn keep(picture: EntityId, spots: &[Spot], label: &str) -> Edit {
    let all = Value::List(spots.iter().map(Spot::value).collect());
    Edit::new(label).then(sue_core::txn::SetProperty::new(picture, PLACES, all))
}

#[cfg(test)]
mod tests {
    use sue_core::{ReversibleTransaction, SueFile};

    use super::*;
    use crate::endless::store;

    #[test]
    fn views_are_kept_however_deep_they_are() {
        let mut arena = Arena::new();
        let (mut made, picture) =
            store::create("A World", sue_core::Color::srgb8(255, 255, 255)).unwrap();
        made.apply(&mut arena).unwrap();
        assert_eq!(kept(&arena, picture), []);
        let spots: Vec<Spot> = [0, 60, 400, 3000]
            .into_iter()
            .map(|down| Spot {
                name: format!("Down {down}"),
                cell: Cell::new(3, -5, 9).below(down).beside([1, -7]),
                at: [0.1 + f64::from(down), 511.9],
                zoom: 1.25,
                turn: -30.0,
                flip: [down == 60, false],
            })
            .collect();
        let mut edit = keep(picture, &spots, "Keep");
        edit.apply(&mut arena).unwrap();
        assert_eq!(kept(&arena, picture), spots);
        let mut file = SueFile::new();
        file.set_arena(&arena);
        let read = SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(kept(&read, picture), spots, "as a file has them");
        edit.revert(&mut arena).unwrap();
        assert_eq!(kept(&arena, picture), []);
    }

    #[test]
    fn a_view_that_cannot_be_shown_is_left_out() {
        let good = Spot {
            name: "Here".to_owned(),
            cell: Cell::new(0, 0, 0),
            at: [1.0, 2.0],
            zoom: 1.0,
            turn: 0.0,
            flip: [false; 2],
        };
        assert_eq!(Spot::of(&good.value()), Some(good.clone()));
        for bad in [
            Spot {
                zoom: f64::NAN,
                ..good.clone()
            },
            Spot {
                zoom: 0.0,
                ..good.clone()
            },
            Spot {
                at: [f64::INFINITY, 0.0],
                ..good
            },
        ] {
            assert_eq!(Spot::of(&bad.value()), None);
        }
        assert_eq!(Spot::of(&Value::Int(3)), None);
    }
}
