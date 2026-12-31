//! Rulers that go along when their canvas is widened, cut, turned,
//! mirrored or scaled.

use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId};
use sue_model::picture::LayerStyle;

use super::{ALL, ANCHOR, GuideLine, MORE, Path, Perspective, Rulers, Special};
use crate::doc::{Band, Edit};

/// Where the pixels of a canvas go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Map {
    /// Where one pixel across goes.
    across: [f32; 2],
    /// Where one pixel down goes.
    down: [f32; 2],
    /// Where the top left corner goes.
    at: [f32; 2],
    /// Rows put in or taken out after that.
    band: Option<Band>,
}

impl Map {
    /// All of it moves by `by`.
    pub const fn moved(by: [f32; 2]) -> Self {
        Self {
            across: [1.0, 0.0],
            down: [0.0, 1.0],
            at: by,
            band: None,
        }
    }

    /// Room is put in between two parts of it, or taken out.
    pub const fn banded(band: Band) -> Self {
        Self {
            band: Some(band),
            ..Self::moved([0.0, 0.0])
        }
    }

    /// A canvas of `size` turns a quarter, to the right or to the left.
    pub const fn turned([width, height]: [u32; 2], right: bool) -> Self {
        if right {
            Self {
                across: [0.0, 1.0],
                down: [-1.0, 0.0],
                at: [height as f32, 0.0],
                band: None,
            }
        } else {
            Self {
                across: [0.0, -1.0],
                down: [1.0, 0.0],
                at: [0.0, width as f32],
                band: None,
            }
        }
    }

    /// A canvas of `size` is mirrored across, up and down, or both.
    pub const fn flipped([width, height]: [u32; 2], across: bool, down: bool) -> Self {
        Self {
            across: [if across { -1.0 } else { 1.0 }, 0.0],
            down: [0.0, if down { -1.0 } else { 1.0 }],
            at: [
                if across { width as f32 } else { 0.0 },
                if down { height as f32 } else { 0.0 },
            ],
            band: None,
        }
    }

    /// It becomes `scale` times as wide and high.
    pub const fn scaled(scale: [f32; 2]) -> Self {
        Self {
            across: [scale[0], 0.0],
            down: [0.0, scale[1]],
            at: [0.0, 0.0],
            band: None,
        }
    }

    fn direction(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| self.across[axis] * x + self.down[axis] * y)
    }

    fn point(&self, p: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.direction(p);
        let [x, y] = [x + self.at[0], y + self.at[1]];
        [x, self.band.map_or(y, |band| band.row(y))]
    }

    fn angle(&self, angle: f32) -> f32 {
        if self.across == [1.0, 0.0] && self.down == [0.0, 1.0] {
            return angle;
        }
        let (sin, cos) = angle.sin_cos();
        let [x, y] = self.direction([cos, sin]);
        y.atan2(x)
    }

    fn guide(&self, guide: GuideLine) -> GuideLine {
        let (on, along) = if guide.upright {
            ([guide.at, 0.0], self.down)
        } else {
            ([0.0, guide.at], self.across)
        };
        let upright = along[0].abs() < along[1].abs();
        GuideLine {
            upright,
            at: self.point(on)[usize::from(!upright)],
        }
    }
}

impl Rulers {
    /// The same rulers where `map` puts them.
    pub(super) fn mapped(&self, map: &Map) -> Self {
        let all = |points: &[[f32; 2]]| points.iter().map(|p| map.point(*p)).collect();
        Self {
            linear: self.linear.map(|ends| ends.map(|p| map.point(p))),
            special: self.special.map(|special| match special {
                Special::Parallel(angle) => Special::Parallel(map.angle(angle)),
                Special::Radial(center) => Special::Radial(map.point(center)),
                Special::Concentric(center) => Special::Concentric(map.point(center)),
            }),
            perspective: self.perspective.as_ref().map(|perspective| Perspective {
                points: all(&perspective.points),
            }),
            symmetry: self
                .symmetry
                .map(|(center, angle)| (map.point(center), map.angle(angle))),
            paths: self
                .paths
                .iter()
                .map(|path| Path {
                    points: all(&path.points),
                    closed: path.closed,
                })
                .collect(),
            guides: self.guides.iter().map(|guide| map.guide(*guide)).collect(),
            linear_scale: self
                .linear_scale
                .map(|step| step * map.across[0].hypot(map.across[1])),
        }
    }
}

/// `edit`, which puts the canvas of `picture` where `map` says, followed
/// by the same for its rulers. `filled` when every layer with pixels
/// covers the canvas after it.
pub(crate) fn follow(
    arena: &Arena,
    picture: EntityId,
    mut edit: Edit,
    map: &Map,
    filled: bool,
) -> Edit {
    let shown = Rulers::of(arena, picture).mapped(map);
    for key in ALL.into_iter().chain(MORE) {
        if let Some(text) = shown.text(key) {
            edit = edit.then(SetProperty::new(picture, key, text));
        }
    }
    // Rulers that move with a layer are kept from where it is now on.
    let linked = arena
        .get_by_id(picture)
        .is_ok_and(|entity| entity.property(ANCHOR).is_some());
    let owner = (linked && !shown.is_empty()).then(|| {
        let id = arena
            .get_by_id(picture)
            .ok()?
            .property(super::LAYER)?
            .as_entity()?;
        let offset = LayerStyle::of(arena.get_by_id(id).ok()?).offset;
        let Some(raster) = crate::doc::raster(arena, id).filter(|raster| raster.bytes().is_some())
        else {
            return Some(offset);
        };
        if filled {
            return Some([0, 0]);
        }
        // The corner of its pixels that is at the top left now.
        let [x, y] = offset.map(|value| value as f32);
        let (w, h) = (raster.width() as f32, raster.height() as f32);
        let [a, b] = [map.point([x, y]), map.point([x + w, y + h])];
        Some([0, 1].map(|axis| a[axis].min(b[axis]).round() as i64))
    });
    if let Some(Some([x, y])) = owner {
        edit = edit.then(SetProperty::new(picture, ANCHOR, format!("{x},{y}")));
    }
    edit
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use sue_core::{Arena, ReversibleTransaction};

    use super::*;
    use crate::doc::{self, NewPicture};
    use crate::rulers::{link_layer_edit, link_shift};

    fn rulers() -> Rulers {
        Rulers {
            linear: Some([[10.0, 20.0], [70.0, 20.0]]),
            special: Some(Special::Parallel(0.0)),
            perspective: Some(Perspective {
                points: vec![[0.0, 30.0], [100.0, 30.0]],
            }),
            symmetry: Some(([50.0, 30.0], FRAC_PI_2)),
            paths: vec![Path {
                points: vec![[1.0, 2.0], [30.0, 40.0]],
                closed: true,
            }],
            guides: vec![
                GuideLine {
                    upright: false,
                    at: 12.0,
                },
                GuideLine {
                    upright: true,
                    at: 25.0,
                },
            ],
            linear_scale: Some(10.0),
        }
    }

    /// A canvas of 100 by 60 with [`rulers`] and one layer.
    fn canvas() -> (Arena, EntityId, EntityId) {
        let mut arena = Arena::new();
        let spec = NewPicture {
            width: 100,
            height: 60,
            ..NewPicture::default()
        };
        let (mut edit, picture) = doc::create(&spec).unwrap();
        edit.apply(&mut arena).unwrap();
        let layer = doc::layers(&arena, picture).last().unwrap().id;
        for key in ALL.into_iter().chain(MORE) {
            SetProperty::new(picture, key, rulers().text(key).unwrap())
                .apply(&mut arena)
                .unwrap();
        }
        (arena, picture, layer)
    }

    fn close(a: &Rulers, b: &Rulers) -> bool {
        let numbers = |rulers: &Rulers| -> Vec<f32> {
            let mut out: Vec<f32> = rulers.linear.iter().flatten().flatten().copied().collect();
            out.extend(rulers.perspective.iter().flat_map(|p| &p.points).flatten());
            out.extend(rulers.paths.iter().flat_map(|p| &p.points).flatten());
            out.extend(rulers.guides.iter().map(|guide| guide.at));
            if let Some((center, angle)) = rulers.symmetry {
                out.extend([center[0], center[1], angle.cos(), angle.sin()]);
            }
            if let Some(Special::Parallel(angle)) = rulers.special {
                out.extend([angle.cos(), angle.sin()]);
            }
            out
        };
        let (a, b) = (numbers(a), numbers(b));
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn rulers_go_along_when_the_canvas_changes() {
        let (mut arena, picture, _) = canvas();
        // Room on the left and above.
        let mut edit = doc::resize_canvas(&arena, picture, [130, 90], [20, 5]).unwrap();
        edit.apply(&mut arena).unwrap();
        let now = Rulers::of(&arena, picture);
        assert_eq!(now.linear, Some([[30.0, 25.0], [90.0, 25.0]]));
        assert_eq!(now.guides[0].at, 17.0);
        assert_eq!(now.guides[1].at, 45.0);
        edit.revert(&mut arena).unwrap();
        assert_eq!(Rulers::of(&arena, picture), rulers());

        // Twice as large.
        let mut edit = doc::resample(&arena, picture, [200, 120], 72.0).unwrap();
        edit.apply(&mut arena).unwrap();
        let now = Rulers::of(&arena, picture);
        assert_eq!(now.linear, Some([[20.0, 40.0], [140.0, 40.0]]));
        assert_eq!(now.linear_scale, Some(20.0));
        edit.revert(&mut arena).unwrap();

        // A quarter to the right: what was level stands upright.
        let turn = |arena: &mut Arena, right| {
            doc::rotate_canvas(arena, picture, right)
                .unwrap()
                .apply(arena)
                .unwrap();
        };
        turn(&mut arena, true);
        let now = Rulers::of(&arena, picture);
        assert_eq!(now.linear, Some([[40.0, 10.0], [40.0, 70.0]]));
        assert_eq!(
            now.guides[0],
            GuideLine {
                upright: true,
                at: 48.0
            }
        );
        assert!(matches!(now.special, Some(Special::Parallel(a)) if (a - FRAC_PI_2).abs() < 1e-5));
        turn(&mut arena, false);
        assert!(close(&Rulers::of(&arena, picture), &rulers()));

        // Mirrored across, and back.
        for wanted in [[90.0, 30.0], [10.0, 70.0]] {
            doc::flip_canvas(&arena, picture, true, false, "Flip")
                .unwrap()
                .apply(&mut arena)
                .unwrap();
            let now = Rulers::of(&arena, picture).linear.unwrap();
            assert_eq!([now[0][0], now[1][0]], wanted);
        }
    }

    #[test]
    fn rulers_linked_to_a_moved_layer_stay_with_the_picture() {
        let (mut arena, picture, layer) = canvas();
        link_layer_edit(&arena, picture, true, Some(layer), "Link")
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        for (key, by) in [("layer.x", 7_i64), ("layer.y", 3)] {
            SetProperty::new(layer, key, by).apply(&mut arena).unwrap();
        }
        let line = |arena: &Arena| Rulers::of(arena, picture).linear.unwrap()[0];
        assert_eq!(line(&arena), [17.0, 23.0]);
        doc::resize_canvas(&arena, picture, [120, 80], [10, 10])
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(line(&arena), [27.0, 33.0]);
        assert_eq!(link_shift(&arena, picture), [0.0, 0.0]);
        // They still go with their layer.
        SetProperty::new(layer, "layer.x", 5_i64)
            .apply(&mut arena)
            .unwrap();
        assert_eq!(line(&arena), [32.0, 33.0]);
        doc::rotate_canvas(&arena, picture, true)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(line(&arena), [47.0, 32.0]);
        assert_eq!(link_shift(&arena, picture), [0.0, 0.0]);
    }
}
