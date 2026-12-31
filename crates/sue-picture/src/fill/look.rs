//! What a fill looks at, read only where it looks.

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

use super::{Exclude, Refer, ReferLayer, referred};
use crate::composite::{FrameView, Reader, RenderOptions};
use crate::doc;

/// The pixels a fill or a selection by color looks at, as straight RGBA8
/// pixels of the picture.
#[derive(Debug)]
pub struct Look<'a> {
    size: [u32; 2],
    from: From<'a>,
}

#[derive(Debug)]
enum From<'a> {
    /// A layer (or a mask) and where it starts in the picture.
    Layer(&'a RasterTile2D, [i64; 2]),
    /// Layers as they show together.
    Picture(Box<Reader<'a>>),
    /// The whole picture, ready.
    Pixels(Vec<u8>),
}

impl<'a> Look<'a> {
    /// At `raster` alone, which starts at `offset` in a picture of `size`.
    /// A gray one, a mask, reads as white as opaque as it shows. `None`
    /// for one without 8-bit pixels.
    #[must_use]
    pub fn layer(raster: &'a RasterTile2D, offset: [i64; 2], size: [u32; 2]) -> Option<Self> {
        let known = matches!(raster.format(), PixelFormat::Rgba8 | PixelFormat::Gray8);
        (known && raster.bytes().is_some()).then_some(Self {
            size,
            from: From::Layer(raster, offset),
        })
    }

    /// At ready `pixels`, straight RGBA8 rows of a picture of `size`.
    /// `None` when there are not as many.
    #[must_use]
    pub fn pixels(pixels: Vec<u8>, size: [u32; 2]) -> Option<Self> {
        (pixels.len() == size[0] as usize * size[1] as usize * 4).then_some(Self {
            size,
            from: From::Pixels(pixels),
        })
    }

    /// At what a fill refers to in `picture` (see [`super::reference_in`],
    /// which gives the same as one image). `None` when there is no editing
    /// layer to look at.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "reference's setting and the frame"
    )]
    pub fn referring(
        arena: &'a Arena,
        picture: EntityId,
        size: [u32; 2],
        editing: Option<EntityId>,
        picked: &[EntityId],
        refer: Refer,
        exclude: Exclude,
        frame: Option<&FrameView>,
    ) -> Option<Self> {
        if refer == Refer::Editing {
            let layer = editing?;
            return Self::layer(doc::raster(arena, layer)?, offset_of(arena, layer), size);
        }
        let (view, options) = shown(arena, picture, editing, picked, refer, exclude, frame);
        let reader = Reader::new(arena, picture, options, Some(&view));
        Some(Self {
            size,
            from: From::Picture(Box::new(reader)),
        })
    }

    /// The picture's size.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The color of every pixel of `rect` where that is known to be one
    /// without reading them.
    #[must_use]
    pub fn even(&self, rect: [u32; 4]) -> Option<[u8; 4]> {
        match &self.from {
            From::Layer(raster, offset) => {
                let [x0, y0, x1, y1] = on_layer(raster, *offset, rect);
                (x0 >= x1 || y0 >= y1 || raster.is_blank_over([x0, y0, x1, y1])).then(|| {
                    // Nothing on a mask is white that does not show.
                    let inside = rect_area([x0, y0, x1, y1]) == rect_area(rect);
                    let white = raster.format() == PixelFormat::Gray8 && inside;
                    if white { [255, 255, 255, 0] } else { [0; 4] }
                })
            }
            From::Picture(reader) => reader.even(rect),
            From::Pixels(_) => None,
        }
    }

    /// The pixels of `rect`, `[x0, y0, x1, y1]` in the picture, row by row.
    #[must_use]
    pub fn read(&self, rect: [u32; 4]) -> Vec<u8> {
        let [x0, y0, x1, y1] = rect;
        let across = x1.saturating_sub(x0) as usize * 4;
        match &self.from {
            From::Picture(reader) => reader.read(rect),
            From::Pixels(pixels) => (y0..y1)
                .flat_map(|y| {
                    let from = (y as usize * self.size[0] as usize + x0 as usize) * 4;
                    &pixels[from..from + across]
                })
                .copied()
                .collect(),
            From::Layer(raster, offset) => {
                let mut out = vec![0; across * y1.saturating_sub(y0) as usize];
                let held = on_layer(raster, *offset, rect);
                let Some(bytes) = raster.bytes().filter(|_| held[0] < held[2]) else {
                    return out;
                };
                let channels = raster.format().channels();
                let left = (i64::from(held[0]) + offset[0] - i64::from(x0)) as usize * 4;
                for y in held[1]..held[3] {
                    let row = (i64::from(y) + offset[1] - i64::from(y0)) as usize * across;
                    let from = y as usize * raster.width() as usize;
                    let line = &bytes[(from + held[0] as usize) * channels
                        ..(from + held[2] as usize) * channels];
                    let to = &mut out[row + left..];
                    if channels == 4 {
                        to[..line.len()].copy_from_slice(line);
                    } else {
                        for (pixel, value) in to.as_chunks_mut::<4>().0.iter_mut().zip(line) {
                            *pixel = [255, 255, 255, *value];
                        }
                    }
                }
                out
            }
        }
    }

    /// The pixel at `(x, y)`.
    #[must_use]
    pub fn at(&self, [x, y]: [u32; 2]) -> [u8; 4] {
        let pixel = self.read([x, y, x + 1, y + 1]);
        pixel.as_chunks::<4>().0.first().copied().unwrap_or([0; 4])
    }
}

fn rect_area([x0, y0, x1, y1]: [u32; 4]) -> u64 {
    u64::from(x1.saturating_sub(x0)) * u64::from(y1.saturating_sub(y0))
}

/// `rect` of the picture in the pixels of `raster`, held to it.
fn on_layer(raster: &RasterTile2D, offset: [i64; 2], rect: [u32; 4]) -> [u32; 4] {
    let size = [raster.width(), raster.height()];
    [0, 1, 2, 3]
        .map(|i| (i64::from(rect[i]) - offset[i % 2]).clamp(0, i64::from(size[i % 2])) as u32)
}

fn offset_of(arena: &Arena, layer: EntityId) -> [i64; 2] {
    arena
        .get_by_id(layer)
        .map(|entity| sue_model::picture::LayerStyle::of(entity).offset)
        .unwrap_or([0, 0])
}

/// How the picture is shown to a fill that looks at more than the layer
/// it edits: only the layers it refers to.
pub(super) fn shown(
    arena: &Arena,
    picture: EntityId,
    editing: Option<EntityId>,
    picked: &[EntityId],
    refer: Refer,
    exclude: Exclude,
    frame: Option<&FrameView>,
) -> (FrameView, RenderOptions) {
    let layers = ReferLayer::of_picture(arena, picture);
    let keep = referred(&layers, editing, picked, refer, exclude);
    let mut view = frame.cloned().unwrap_or_default();
    view.hidden.extend(
        layers
            .iter()
            .filter(|layer| !layer.folder && !keep.contains(&layer.id))
            .map(|layer| layer.id),
    );
    let options = RenderOptions {
        paper: !exclude.paper,
        drafts: !exclude.drafts,
    };
    (view, options)
}
