//! Tones of the same settings in one layer. Clip Studio Paint's Simple
//! Tone Settings can draw more of a tone the picture has into the layer
//! that holds it. Here two layers of tone become one only while the
//! picture keeps every pixel; otherwise they stay apart.

use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{Arena, Depth, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction};
use sue_model::picture::{self, LayerKind, LayerStyle};

use super::{Edit, delete, folder_of, is_folder, layers, mask_of, raster_to_edit};
use crate::composite::{RenderOptions, render};
use crate::effects::Effects;

/// How many layers of the same tone are tried before a new one stays by
/// itself: each try composites the area twice.
const TRIES: usize = 4;

/// The layer nearest to `tone` that holds the same tone, and the edit of
/// its pixels that draws `tone` into it, after which `tone` can go and
/// the picture looks as it did. `None` when there is no such layer. A
/// hidden layer between the two keeps them apart: it would show the
/// difference later.
#[must_use]
pub fn same_tone(
    arena: &Arena,
    picture: EntityId,
    tone: EntityId,
) -> Option<(EntityId, RasterEdit)> {
    let stack = layers(arena, picture);
    let at = stack.iter().position(|info| info.id == tone)?;
    let folder = folder_of(arena, tone);
    let reach = |range: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
        range
            .take_while(|index| {
                stack[*index].style.visible && folder_of(arena, stack[*index].id) == folder
            })
            .collect()
    };
    let below = reach(&mut (0..at).rev());
    let above = reach(&mut (at + 1..stack.len()));
    let mut near: Vec<usize> = below.into_iter().chain(above).collect();
    near.sort_by_key(|index| index.abs_diff(at));
    near.into_iter()
        .filter(|index| !stack[*index].locked && stack[*index].kind == LayerKind::Raster)
        .map(|index| stack[index].id)
        .filter(|id| alike(arena, picture, tone, *id))
        .take(TRIES)
        .find_map(|id| Some((id, tone_into(arena, picture, tone, id)?)))
}

/// Whether two layers are tones of the same settings, as strong at their
/// strongest, laid over the picture the same way, without masks.
fn alike(arena: &Arena, picture: EntityId, one: EntityId, other: EntityId) -> bool {
    let dpi = arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(picture::DPI))
        .and_then(sue_core::Value::as_f64)
        .unwrap_or(72.0);
    let read = |id: EntityId| {
        let entity = arena.get_by_id(id).ok()?;
        let effects = Effects::of(entity, dpi);
        let style = LayerStyle {
            offset: [0, 0],
            ..LayerStyle::of(entity)
        };
        let plain = !is_folder(arena, id)
            && crate::anim::cel_folder(arena, id).is_none()
            && !crate::anim::motion::keyframes_on(entity)
            && mask_of(arena, id).is_none()
            && !effects.needs_area()
            && super::picked::standalone_pixels(arena, id).is_ok();
        (plain && style.visible && effects.tone.is_some()).then_some((
            effects,
            style,
            entity.class().to_owned(),
        ))
    };
    read(one).is_some_and(|one| read(other) == Some(one))
        && strongest(arena, one).is_some_and(|alpha| strongest(arena, other) == Some(alpha))
}

/// The highest opacity of any pixel of `layer`, as a 16-bit sample
/// whatever its depth.
fn strongest(arena: &Arena, layer: EntityId) -> Option<u16> {
    fn most<S: Depth>(raster: &RasterTile2D) -> Option<S> {
        let samples = S::read(raster)?;
        samples
            .iter()
            .skip(3)
            .step_by(4)
            .copied()
            .max_by(|a, b| a.raw().cmp(&b.raw()))
    }
    let raster = super::raster(arena, layer)?;
    if raster.format() != PixelFormat::Rgba8 {
        return None;
    }
    if raster.is_deep() {
        most::<u16>(raster)
    } else {
        most::<u8>(raster).map(u16::of_byte)
    }
}

/// The edit that draws the pixels of `upper` into `lower`, two layers of
/// the same tone. `None` when the picture without `upper` would then
/// look different anywhere.
pub(super) fn tone_into(
    arena: &Arena,
    picture: EntityId,
    upper: EntityId,
    lower: EntityId,
) -> Option<RasterEdit> {
    if !alike(arena, picture, upper, lower) {
        return None;
    }
    let at = |id| {
        let entity = arena.get_by_id(id).ok()?;
        Some(LayerStyle::of(entity).offset)
    };
    let (from, to) = (at(upper)?, at(lower)?);
    let top = super::raster(arena, upper)?;
    let under = raster_to_edit(arena, lower)?;
    let shift = [from[0] - to[0], from[1] - to[1]];
    let patch = if under.is_deep() {
        united::<u16>(top, &under, shift)
    } else {
        united::<u8>(top, &under, shift)
    }?;
    // Every pixel of the two together, on the canvas.
    let [width, height] = super::size_of(arena, picture).ok()?;
    let on = |value: i64, most: u32| value.clamp(0, i64::from(most)) as u32;
    let (left, up) = (i64::from(patch.x) + to[0], i64::from(patch.y) + to[1]);
    let rect = [
        on(left, width),
        on(up, height),
        on(left + i64::from(patch.width), width),
        on(up + i64::from(patch.height), height),
    ];
    let edit = RasterEdit::new(lower, tr!("combine-tones"), vec![patch]);
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return Some(edit);
    }
    let mut after = arena.clone();
    let mut change = Edit::new("").then(edit.clone()).then(delete(upper));
    change.apply(&mut after).ok()?;
    let options = RenderOptions {
        paper: true,
        drafts: true,
    };
    (render(arena, picture, rect, options) == render(&after, picture, rect, options))
        .then_some(edit)
}

/// The pixels of `top` put into `under` where they are the stronger, its
/// corner at `shift`: a patch of the part `top` covers. `None` when that
/// reaches past `under`, which would cut it off.
fn united<S: Depth>(
    top: &RasterTile2D,
    under: &RasterTile2D,
    shift: [i64; 2],
) -> Option<RasterPatch> {
    let (wide, stride) = (top.width() as usize, under.width() as usize);
    let above = S::read(top)?;
    let mut below = S::read(under)?.into_owned();
    let mut bounds: Option<[u32; 4]> = None;
    for (index, pixel) in above.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] == S::ZERO {
            continue;
        }
        let x = u32::try_from((index % wide) as i64 + shift[0]).ok()?;
        let y = u32::try_from((index / wide) as i64 + shift[1]).ok()?;
        if x >= under.width() || y >= under.height() {
            return None;
        }
        let at = (y as usize * stride + x as usize) * 4;
        if pixel[3] > below[at + 3] {
            below[at..at + 4].copy_from_slice(pixel);
        }
        bounds = Some(match bounds {
            Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(x + 1), d.max(y + 1)],
            None => [x, y, x + 1, y + 1],
        });
    }
    let [x0, y0, x1, y1] = bounds?;
    let after = S::raster(under.width(), under.height(), under.format(), below).ok()?;
    RasterPatch::between(under, &after, [x0, y0, x1 - x0, y1 - y0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{self, NewPicture};
    use crate::effects;
    use sue_core::txn::SetProperty;
    use sue_core::{UndoStack, Value};

    const SIDE: u32 = 64;

    /// A canvas with a gray drawing under everything, and a way to lay
    /// tones on it.
    struct Page {
        arena: Arena,
        picture: EntityId,
    }

    impl Page {
        fn new() -> Self {
            Self::of_depth(false)
        }

        fn of_depth(deep: bool) -> Self {
            let spec = NewPicture {
                width: SIDE,
                height: SIDE,
                dpi: 300.0,
                deep,
                ..NewPicture::default()
            };
            let mut arena = Arena::new();
            let (mut edit, picture) = doc::create(&spec).unwrap();
            edit.apply(&mut arena).unwrap();
            Self { arena, picture }
        }

        /// A tone of `density` over the pixels `[x0, y0, x1, y1]`, `soft`
        /// at its left edge.
        fn tone(&mut self, density: u8, [x0, y0, x1, y1]: [u32; 4], soft: bool) -> EntityId {
            let mut pixels = vec![0_u8; (SIDE * SIDE * 4) as usize];
            for y in y0..y1 {
                for x in x0..x1 {
                    let alpha = if soft && x == x0 {
                        density / 2
                    } else {
                        density
                    };
                    pixels[((y * SIDE + x) * 4 + 3) as usize] = alpha;
                }
            }
            let raster = RasterTile2D::from_bytes(SIDE, SIDE, PixelFormat::Rgba8, pixels).unwrap();
            let (mut spawn, id) =
                doc::add_layer_pixels(&self.arena, self.picture, None, "Tone".to_owned(), raster)
                    .unwrap();
            spawn.apply(&mut self.arena).unwrap();
            for (key, value) in [
                (effects::TONE, Value::from(true)),
                (effects::TONE_SOURCE, Value::from(1_i64)),
                (effects::TONE_LINES, Value::from(30.0)),
            ] {
                self.set(id, key, value);
            }
            id
        }

        fn set(&mut self, id: EntityId, key: &str, value: Value) {
            SetProperty::new(id, key, value)
                .apply(&mut self.arena)
                .unwrap();
        }

        fn look(&self) -> Vec<u8> {
            let options = RenderOptions {
                paper: true,
                drafts: true,
            };
            render(&self.arena, self.picture, [0, 0, SIDE, SIDE], options)
        }
    }

    #[test]
    fn tones_apart_on_the_page_become_one_layer_and_come_back() {
        let mut page = Page::new();
        let first = page.tone(102, [4, 4, 30, 30], true);
        let second = page.tone(102, [30, 10, 60, 60], false);
        let before = page.look();
        assert!(before.iter().any(|value| *value < 100), "dots are drawn");
        let count = layers(&page.arena, page.picture).len();
        let (into, edit) = same_tone(&page.arena, page.picture, second).unwrap();
        assert_eq!(into, first);
        let mut history = UndoStack::new();
        let whole = Edit::new("one").then(edit).then(delete(second));
        history.apply(&mut page.arena, whole).unwrap();
        assert_eq!(layers(&page.arena, page.picture).len(), count - 1);
        assert_eq!(page.look(), before, "every pixel as it was");
        history.undo(&mut page.arena).unwrap();
        assert_eq!(layers(&page.arena, page.picture).len(), count);
        assert_eq!(page.look(), before);
    }

    #[test]
    fn tones_join_at_16_bits_and_keep_their_samples() {
        let mut page = Page::of_depth(true);
        let first = page.tone(102, [4, 4, 30, 30], false);
        let second = page.tone(102, [30, 10, 60, 60], false);
        // Every pixel of a tone a little stronger than its byte says.
        let finer = |page: &mut Page, id: EntityId, by: u16| {
            let tile = doc::raster_mut(&mut page.arena, id).unwrap();
            let mut samples = tile.samples16().unwrap();
            for alpha in samples.iter_mut().skip(3).step_by(4) {
                if *alpha > 0 {
                    *alpha += by;
                }
            }
            *tile = tile.with_samples16(&samples).unwrap();
            assert!(tile.is_deep());
        };
        finer(&mut page, first, 40);
        assert!(
            same_tone(&page.arena, page.picture, second).is_none(),
            "less than one level of 8 bits apart is another strength"
        );
        finer(&mut page, second, 40);
        let before = page.look();
        let (into, edit) = same_tone(&page.arena, page.picture, second).unwrap();
        assert_eq!(into, first);
        let mut whole = Edit::new("one").then(edit).then(delete(second));
        whole.apply(&mut page.arena).unwrap();
        assert_eq!(page.look(), before, "every pixel as it was");
        let samples = doc::raster(&page.arena, first)
            .unwrap()
            .samples16()
            .unwrap();
        let alpha = |x: u32, y: u32| samples[((y * SIDE + x) * 4 + 3) as usize];
        assert_eq!([alpha(10, 10), alpha(50, 50)], [102 * 257 + 40; 2]);
        assert_eq!(alpha(2, 2), 0);
    }

    #[test]
    fn a_look_that_would_change_keeps_tones_apart() {
        let area = [4, 4, 40, 40];
        // Over each other, the edges of the dots add up.
        let mut page = Page::new();
        page.tone(102, area, false);
        let second = page.tone(102, [20, 20, 60, 60], false);
        assert!(same_tone(&page.arena, page.picture, second).is_none());

        // Each of these is another tone, or lies otherwise.
        type Change = (&'static str, Value);
        let changes: [Change; 7] = [
            (effects::TONE_LINES, Value::from(45.0)),
            (effects::TONE_ANGLE, Value::from(10.0)),
            (effects::TONE_SHAPE, Value::from(2_i64)),
            (effects::TONE_DOT_X, Value::from(3.0)),
            (picture::OPACITY, Value::from(0.5)),
            (picture::BLEND, Value::from("multiply")),
            (picture::VISIBLE, Value::from(false)),
        ];
        for (key, value) in changes {
            let mut page = Page::new();
            let first = page.tone(102, area, false);
            let second = page.tone(102, [44, 4, 60, 40], false);
            assert!(same_tone(&page.arena, page.picture, second).is_some());
            page.set(first, key, value);
            assert!(
                same_tone(&page.arena, page.picture, second).is_none(),
                "{key}"
            );
        }
        // Another density.
        let mut page = Page::new();
        page.tone(102, area, false);
        let second = page.tone(153, [44, 4, 60, 40], false);
        assert!(same_tone(&page.arena, page.picture, second).is_none());
    }

    #[test]
    fn what_lies_between_two_tones_decides() {
        let mut page = Page::new();
        let first = page.tone(102, [4, 4, 30, 30], false);
        // White over a part of the second's place, between the two.
        let white = vec![255_u8; (SIDE * SIDE * 4) as usize];
        let raster = RasterTile2D::from_bytes(SIDE, SIDE, PixelFormat::Rgba8, white).unwrap();
        let cover = page.arena.clone();
        let (mut spawn, white) =
            doc::add_layer_pixels(&cover, page.picture, None, "White".to_owned(), raster).unwrap();
        spawn.apply(&mut page.arena).unwrap();
        let second = page.tone(102, [40, 4, 60, 30], false);
        assert!(same_tone(&page.arena, page.picture, second).is_none());
        // Hidden, it changes nothing now and would later.
        page.set(white, picture::VISIBLE, Value::from(false));
        assert!(same_tone(&page.arena, page.picture, second).is_none());
        delete(white).apply(&mut page.arena).unwrap();
        assert_eq!(
            same_tone(&page.arena, page.picture, second).map(|(id, _)| id),
            Some(first)
        );
    }
}
