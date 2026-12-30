//! The drawings of notes stay on what they mark when the canvas around
//! them is cut, widened, turned or mirrored.

use sue_core::txn::{ReplaceComponent, SetProperty};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction, Value};
use sue_model::picture;

use super::{Edit, NOTE, SIZE, drawn_on, scale_on, sheet_of};

/// What happens to a canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Canvas {
    /// It becomes `size` large, its old corner lying at `shift`.
    Resized { size: [u32; 2], shift: [i64; 2] },
    /// It turns a quarter, to the right or to the left.
    Turned { right: bool },
    /// It is mirrored across, up and down, or both.
    Flipped { across: bool, down: bool },
}

/// `edit`, which does `what` to the canvas of `picture`, followed by the
/// same for the drawings of its notes.
#[must_use]
pub(crate) fn follow_canvas(
    arena: &Arena,
    picture: EntityId,
    mut edit: Edit,
    what: Canvas,
) -> Edit {
    let Some(old) = arena.get_by_id(picture).ok().and_then(picture::size) else {
        return edit;
    };
    let label = edit.label();
    for note in arena.relations().targets(picture, NOTE) {
        let Some(sheet) = sheet_of(arena, note) else {
            continue;
        };
        let Ok(entity) = arena.get_by_id(sheet) else {
            continue;
        };
        let [x, y] = picture::LayerStyle::of(entity).offset;
        let drawn = drawn_on(entity).unwrap_or(old);
        let (at, size) = match what {
            Canvas::Resized { size, shift } => {
                let scale = scale_on(entity, old);
                let on = |value: f32, axis: usize| (value * scale[axis]).round();
                (
                    [
                        x + on(shift[0] as f32, 0) as i64,
                        y + on(shift[1] as f32, 1) as i64,
                    ],
                    [on(size[0] as f32, 0) as u32, on(size[1] as f32, 1) as u32],
                )
            }
            Canvas::Turned { .. } | Canvas::Flipped { .. } => {
                let Some(raster) = crate::doc::raster(arena, sheet) else {
                    continue;
                };
                let Some(turned) = turned(raster, what) else {
                    continue;
                };
                let (w, h) = (i64::from(raster.width()), i64::from(raster.height()));
                let (wide, high) = (i64::from(drawn[0]), i64::from(drawn[1]));
                edit = edit.then(ReplaceComponent::new(sheet, turned, label.clone()));
                match what {
                    Canvas::Turned { right: true } => ([high - y - h, x], [drawn[1], drawn[0]]),
                    Canvas::Turned { right: false } => ([y, wide - x - w], [drawn[1], drawn[0]]),
                    Canvas::Flipped { across, down } => (
                        [
                            if across { wide - x - w } else { x },
                            if down { high - y - h } else { y },
                        ],
                        drawn,
                    ),
                    Canvas::Resized { .. } => continue,
                }
            }
        };
        edit = edit
            .then(SetProperty::new(sheet, picture::X, at[0]))
            .then(SetProperty::new(sheet, picture::Y, at[1]))
            .then(SetProperty::new(
                sheet,
                SIZE,
                Value::Text(format!("{} {}", size[0].max(1), size[1].max(1))),
            ));
    }
    edit
}

/// The pixels of `raster` turned or mirrored as `what` says.
fn turned(raster: &RasterTile2D, what: Canvas) -> Option<RasterTile2D> {
    let bytes = raster.bytes()?;
    let (w, h) = (raster.width() as usize, raster.height() as usize);
    let (wide, high) = match what {
        Canvas::Turned { .. } => (h, w),
        _ => (w, h),
    };
    let mut out = Vec::with_capacity(bytes.len());
    for y in 0..high {
        for x in 0..wide {
            let (from_x, from_y) = match what {
                Canvas::Turned { right: true } => (y, h - 1 - x),
                Canvas::Turned { right: false } => (w - 1 - y, x),
                Canvas::Flipped { across, down } => (
                    if across { w - 1 - x } else { x },
                    if down { h - 1 - y } else { y },
                ),
                Canvas::Resized { .. } => (x, y),
            };
            let at = (from_y * w + from_x) * 4;
            out.extend_from_slice(bytes.get(at..at + 4)?);
        }
    }
    RasterTile2D::from_bytes(wide as u32, high as u32, PixelFormat::Rgba8, out).ok()
}
