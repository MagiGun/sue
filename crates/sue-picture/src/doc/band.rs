//! Room put in or taken out between two parts of a picture (Change Canvas
//! Height at a line): what lies below the line moves, and what lies on it
//! stays in one piece where it is something, as words and balloons are.

use sue_core::txn::{ReplaceComponent, SetExtension, SetProperty};
use sue_core::{Arena, Depth, EntityId, PixelFormat, RasterTile2D, Value};
use sue_model::picture;

use super::convert::{banded, covered, live_moved, mask_resized, shifted};
use super::source::{middle_of_words, source_carried};
use super::{Edit, MAX_SIDE, comic, layers, raster, size_of};
use crate::manga::draw::{Balloons, Cover, Drawing, Frames};
use crate::manga::{self, BalloonStyle};
use crate::review::{Canvas, follow_canvas};
use crate::rulers::canvas::{Map, follow};
use crate::vector::transform::{geometry, ink_bounds, rebase};
use crate::vector::{self, Line};

/// Rows put into a picture, or taken out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    /// The row it starts at.
    pub at: u32,
    /// How many rows are put in there, or taken out from there on when
    /// less than 0.
    pub by: i64,
}

impl Band {
    /// Where a point at `y` goes. What is taken out ends on the line.
    pub(crate) fn row(self, y: f32) -> f32 {
        let at = self.at as f32;
        if y < at {
            y
        } else {
            (y + self.by as f32).max(at)
        }
    }

    /// Where row `y` goes; `None` when it is taken out.
    pub(super) fn index(self, y: i64) -> Option<i64> {
        let at = i64::from(self.at);
        if y < at {
            Some(y)
        } else {
            Some(y + self.by).filter(|y| *y >= at)
        }
    }

    /// How far something goes that stays in one piece, its middle at `y`.
    pub(crate) fn whole(self, y: f32) -> i64 {
        (self.row(y) - y).round() as i64
    }

    /// `true` when `[top, bottom]` does not stay as tall as it is.
    fn cuts(self, top: f32, bottom: f32) -> bool {
        let tall = self.row(bottom) - self.row(top);
        (tall - (bottom - top)).abs() > 0.5
    }
}

/// The edit that puts `band` into `picture` or takes it out, on every
/// layer: Change Canvas Height at a line.
///
/// # Errors
/// If the new height is out of range.
pub fn change_height(arena: &Arena, picture: EntityId, band: Band) -> Result<Edit, String> {
    let old = size_of(arena, picture)?;
    let height = i64::from(old[1]) + band.by;
    if !(1..=i64::from(MAX_SIDE)).contains(&height) {
        return Err(tr!("canvas-must-1-pixels-side", MAX_SIDE = MAX_SIDE));
    }
    let size = [old[0], height as u32];
    // Under the last row there is nothing to take out.
    let band = Band {
        at: band.at.min(old[1]).min(size[1]),
        ..band
    };
    let label = tr!("change-canvas-height");
    let mut edit = Edit::new(label.clone()).then(SetProperty::new(
        picture,
        picture::HEIGHT,
        i64::from(size[1]),
    ));
    let all = layers(arena, picture);
    // Words go where their balloon goes.
    let balloons: Vec<Group> = all
        .iter()
        .flat_map(|info| balloon_groups(arena, info.id, info.style.offset, band))
        .collect();
    // The masks of frame folders, drawn after every mask has moved.
    let mut covers = Vec::new();
    for info in &all {
        let Ok(entity) = arena.get_by_id(info.id) else {
            continue;
        };
        edit = live_banded(arena, info.id, edit, band);
        let tile = raster(arena, info.id)
            .filter(|tile| tile.format() == PixelFormat::Rgba8 && tile.bytes().is_some());
        let placed = if tile.is_some() {
            [0, 0]
        } else {
            info.style.offset
        };
        edit = mask_resized(arena, info.id, edit, [0, 0], placed, |mask, at| {
            banded(&covered(mask.is_deep(), mask, at, old)?, size, [0, 0], band)
        })?;
        let Some(tile) = tile else { continue };
        let at = info.style.offset;
        let from = at.map(|value| value as f32);
        // Words and effect lines go whole.
        let whole = middle_of(entity).map(|[x, y]| {
            let [x, y] = [x + from[0], y + from[1]];
            let own = balloons.iter().find(|group| group.holds([x, y]));
            own.map_or_else(|| band.whole(y), |group| group.by)
        });
        let mut pixels = match whole {
            Some(by) => shifted(tile, size, [at[0], at[1] + by]),
            None => banded(tile, size, at, band),
        }
        .ok_or(tr!("layer-not-8-bit"))?;
        if let Some(by) = whole {
            edit = source_carried(
                arena,
                info.id,
                edit,
                [from[0], from[1] + by as f32],
                [1.0, 1.0],
            );
        } else if vector::is_vector(arena, info.id) {
            let drawn;
            (edit, drawn) = lines_banded(arena, info.id, edit, at, band, &pixels);
            pixels = drawn.unwrap_or(pixels);
        } else if entity.class() == manga::BALLOON {
            let drawn;
            (edit, drawn) = balloons_banded(arena, info.id, edit, at, band, size);
            pixels = match drawn {
                Some(drawn) => drawn?,
                None => pixels,
            };
        } else if entity.class() == manga::FRAME {
            let mut panels = comic::panels(arena, info.id).unwrap_or_default();
            for [x, y] in panels.iter_mut().flatten() {
                (*x, *y) = (*x + from[0], band.row(*y + from[1]));
            }
            let mask = comic::cover_of(arena, info.id);
            let frames = Frames {
                panels: &panels,
                styles: &manga::style::read(entity, panels.len()),
                paper: mask.is_none().then(|| comic::paper(arena, picture)),
            };
            let deep = tile.is_deep();
            if let Some(mask) = mask {
                pixels = comic::drawn(&frames, size, PixelFormat::Rgba8, deep)?;
                let cover = comic::drawn(&Cover(frames), size, PixelFormat::Gray8, deep)?;
                covers.push((mask, cover));
            } else if let Some(area) = ink_area(tile, at, band, size) {
                let inside = Inside { frames, area };
                pixels = comic::drawn(&inside, size, PixelFormat::Rgba8, deep)?;
            }
            let text = manga::encode_panels(&panels);
            edit = edit.then(SetProperty::new(info.id, manga::PANELS, text));
        }
        edit = edit.then(ReplaceComponent::new(info.id, pixels, label.clone()));
        if at != [0, 0] {
            edit = edit
                .then(SetProperty::new(info.id, picture::X, 0_i64))
                .then(SetProperty::new(info.id, picture::Y, 0_i64));
        }
    }
    for (mask, cover) in covers {
        edit = edit.then(ReplaceComponent::new(mask, cover, label.clone()));
    }
    edit = follow(arena, picture, edit, &Map::banded(band), true);
    Ok(follow_canvas(
        arena,
        picture,
        edit,
        Canvas::Banded { size, band },
    ))
}

/// The middle of what `entity` shows, if it is words or effect lines, in
/// the layer's own pixels.
fn middle_of(entity: &sue_core::Entity) -> Option<[f32; 2]> {
    let lines = entity
        .property(manga::EFFECT_SPEC)
        .and_then(Value::as_str)
        .and_then(manga::EffectLines::decode);
    match lines {
        Some(lines) => Some([0, 1].map(|axis| (lines.a[axis] + lines.b[axis]) / 2.0)),
        None => middle_of_words(entity),
    }
}

/// `edit` followed by moving a gradient's ends, or an image material as
/// one piece.
fn live_banded(arena: &Arena, layer: EntityId, mut edit: Edit, band: Band) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let number = |key: &str| entity.property(key).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    match entity.class() {
        super::GRADIENT_LAYER => {
            for key in [super::GRADIENT_FROM_Y, super::GRADIENT_TO_Y] {
                edit = edit.then(SetProperty::new(
                    layer,
                    key,
                    f64::from(band.row(number(key))),
                ));
            }
            edit
        }
        super::MATERIAL_LAYER => {
            let by = band.whole(number(super::MATERIAL_Y)) as f32;
            live_moved(arena, layer, edit, [0.0, by], [1.0, 1.0])
        }
        _ => edit,
    }
}

/// `edit` followed by the lines of vector layer `layer`, which sits at
/// `offset`. A line off the band goes as it is, one across it is
/// stretched or shortened, one inside what is taken out goes with it. The
/// pixels are drawn anew where a line changed its shape.
fn lines_banded(
    arena: &Arena,
    layer: EntityId,
    edit: Edit,
    offset: [i64; 2],
    band: Band,
    like: &RasterTile2D,
) -> (Edit, Option<RasterTile2D>) {
    let kept = vector::geometry(arena, layer);
    let mut lines = vector::lines(&kept);
    let (mut gone, mut bent) = (Vec::new(), false);
    for index in 0..lines.len() {
        rebase(&mut lines[index..=index], offset.map(|value| -value));
        let Some([_, top, _, bottom]) = ink_bounds(&lines, &[index]) else {
            continue;
        };
        if !band.cuts(top, bottom) {
            let by = band.whole(top);
            rebase(&mut lines[index..=index], [0, -by]);
        } else if band.row(top) == band.row(bottom) {
            gone.push(index);
        } else {
            bent = true;
            for sample in &mut lines[index].samples {
                sample.at[1] = band.row(sample.at[1]);
            }
        }
    }
    let carried = if gone.is_empty() {
        geometry(&kept, &lines, &[]).unwrap_or_else(|| vector::to_geometry(&lines))
    } else {
        let mut index = 0;
        lines.retain(|_| {
            index += 1;
            !gone.contains(&(index - 1))
        });
        vector::to_geometry(&lines)
    };
    // A line whose brush is not known here keeps its pixels.
    let known = |line: &Line| line.engine.as_ref().is_none_or(|own| own.brush.is_some());
    let drawn = (bent && lines.iter().all(known))
        .then(|| vector::render_like(&lines, like))
        .flatten();
    (edit.then(SetExtension::set(layer, carried)), drawn)
}

/// Balloons and tails that touch, and how far they go down together.
struct Group {
    /// Their box, `[x0, y0, x1, y1]`.
    area: [f32; 4],
    /// Which shapes of the layer they are.
    shapes: Vec<usize>,
    by: i64,
}

impl Group {
    fn holds(&self, [x, y]: [f32; 2]) -> bool {
        let [x0, y0, x1, y1] = self.area;
        (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
    }
}

/// The shapes of balloon layer `layer`, which sits at `offset`, in the
/// picture's pixels.
fn balloon_shapes(arena: &Arena, layer: EntityId, offset: [i64; 2]) -> Vec<manga::Shape> {
    let Ok(entity) = arena.get_by_id(layer) else {
        return Vec::new();
    };
    let text = entity.property(manga::SHAPES).and_then(Value::as_str);
    let by = offset.map(|value| value as f32);
    let shapes = manga::decode_shapes(text.unwrap_or_default());
    shapes.iter().map(|shape| shape.moved(by)).collect()
}

/// The groups of touching shapes on `layer`, if it holds balloons.
fn balloon_groups(arena: &Arena, layer: EntityId, offset: [i64; 2], band: Band) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (index, shape) in balloon_shapes(arena, layer, offset).iter().enumerate() {
        let mut one = Group {
            area: shape.bounds(),
            shapes: vec![index],
            by: 0,
        };
        // It joins every group it touches into one.
        while let Some(near) = groups.iter().position(|group| {
            let (a, b) = (group.area, one.area);
            a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
        }) {
            let group = groups.swap_remove(near);
            let (a, b) = (group.area, one.area);
            one.area = [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ];
            one.shapes.extend(group.shapes);
        }
        groups.push(one);
    }
    for group in &mut groups {
        group.by = band.whole((group.area[1] + group.area[3]) / 2.0);
    }
    groups
}

/// `edit` followed by the balloons of `layer`, each group in one piece.
/// They are drawn anew when one of them lies across the band.
fn balloons_banded(
    arena: &Arena,
    layer: EntityId,
    edit: Edit,
    offset: [i64; 2],
    band: Band,
    size: [u32; 2],
) -> (Edit, Option<Result<RasterTile2D, String>>) {
    let mut shapes = balloon_shapes(arena, layer, offset);
    let mut across = false;
    for group in balloon_groups(arena, layer, offset, band) {
        across |= band.cuts(group.area[1], group.area[3]);
        for index in group.shapes {
            shapes[index] = shapes[index].moved([0.0, group.by as f32]);
        }
    }
    let style = arena.get_by_id(layer).map(BalloonStyle::of);
    let drawn = across.then(|| {
        let balloons = Balloons {
            shapes: &shapes,
            line: comic::balloon_line(arena, layer),
            style: style.unwrap_or(BalloonStyle::PLAIN),
        };
        let deep = crate::depth::is_deep(arena, layer);
        comic::drawn(&balloons, size, PixelFormat::Rgba8, deep)
    });
    let text = manga::encode_shapes(&shapes);
    (
        edit.then(SetProperty::new(layer, manga::SHAPES, text)),
        drawn,
    )
}

/// Where on a canvas of `size` the pixels of frame border layer `tile`, at
/// `at`, lie once the band is in: the frames of one page of a spread do
/// not cover the other.
fn ink_area(tile: &RasterTile2D, at: [i64; 2], band: Band, size: [u32; 2]) -> Option<[u32; 4]> {
    let wide = tile.width() as usize;
    let pixels = tile.bytes()?.as_chunks::<4>().0;
    let (mut left, mut top, mut right, mut bottom) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (index, _) in pixels.iter().enumerate().filter(|(_, p)| p[3] > 0) {
        let (x, y) = ((index % wide) as i64 + at[0], (index / wide) as i64 + at[1]);
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x), bottom.max(y));
    }
    if left > right {
        return None;
    }
    let held = |value: i64, most: u32| value.clamp(0, i64::from(most)) as u32;
    Some([
        held(left, size[0]),
        held(band.row(top as f32) as i64, size[1]),
        held(right + 1, size[0]),
        held(band.row(bottom as f32) as i64 + 1, size[1]),
    ])
}

/// Frame borders, clear outside of the pixels `area`.
struct Inside<'a> {
    frames: Frames<'a>,
    area: [u32; 4],
}

impl Drawing for Inside<'_> {
    fn even<S: Depth>(&self, rect: [u32; 4]) -> Option<Vec<S>> {
        let [x0, y0, x1, y1] = self.area;
        if rect[2] <= x0 || rect[0] >= x1 || rect[3] <= y0 || rect[1] >= y1 {
            return Some(vec![S::ZERO; 4]);
        }
        let held = rect[0] >= x0 && rect[1] >= y0 && rect[2] <= x1 && rect[3] <= y1;
        self.frames.even(rect).filter(|_| held)
    }

    fn each<S: Depth>(&self, rect: [u32; 4]) -> Vec<S> {
        let [x0, y0, x1, y1] = self.area;
        let mut pixels = self.frames.each(rect);
        let rows = pixels.chunks_exact_mut((rect[2] - rect[0]) as usize * 4);
        for (y, row) in (rect[1]..).zip(rows) {
            for (x, pixel) in (rect[0]..).zip(row.as_chunks_mut::<4>().0) {
                if !(x0..x1).contains(&x) || !(y0..y1).contains(&y) {
                    *pixel = [S::ZERO; 4];
                }
            }
        }
        pixels
    }
}
