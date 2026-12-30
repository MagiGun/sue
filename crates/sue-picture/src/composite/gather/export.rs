//! Keep the last camera rasters while flattening an immutable snapshot.

use super::{
    Arena, Cow, EntityId, FrameView, Layer, PixelFormat, RasterTile2D, RenderOptions, Source,
    picture,
};
use crate::composite::{
    scene::CameraRasters,
    view::{composite_each, render_layers},
};
use crate::nodes::Renderer;

// Enough for one UHD 8K camera. An oversized frame still renders in full.
const RETAINED_BYTES: usize = 128 * 1024 * 1024;

impl FrameView {
    /// Retain camera rasters across strips of an animatic transition.
    /// The caller supplies a nonempty rectangle inside the canvas.
    pub(crate) fn export_region_renderer(
        arena: &Arena,
        picture: EntityId,
        options: RenderOptions,
    ) -> impl FnMut(&Self, [u32; 4]) -> Vec<u8> + '_ {
        let mut gather = frames(arena, picture, options, RETAINED_BYTES);
        let mut nodes = Renderer::new(arena, picture, options);
        move |view, rect| match &view.graph {
            Some(_) => nodes.draw(view, rect),
            None => render_layers(gather(view), rect),
        }
    }

    /// Flatten successive views of a single picture, including arbitrary
    /// seeks, at the picture's depth. The borrow keeps the source document fixed for the lifetime
    /// of this export. Dropping the renderer releases its camera rasters.
    pub fn export_renderer(
        arena: &Arena,
        picture: EntityId,
        options: RenderOptions,
    ) -> impl FnMut(&Self) -> Option<RasterTile2D> + '_ {
        let size = arena.get_by_id(picture).ok().and_then(picture::size);
        let deep = crate::depth::is_deep(arena, picture);
        let mut gather = frames(arena, picture, options, RETAINED_BYTES);
        let mut nodes = Renderer::new(arena, picture, options);
        move |view| {
            let [w, h] = size?;
            let rect = [0, 0, w, h];
            if view.graph.is_some() {
                return nodes.flatten(view);
            }
            if deep {
                let pixels: Vec<u16> = render_layers(gather(view), rect);
                RasterTile2D::from_samples16(w, h, PixelFormat::Rgba8, &pixels).ok()
            } else {
                let pixels = render_layers(gather(view), rect);
                RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels).ok()
            }
        }
    }
}

type Gather<'a> = Box<dyn FnMut(&FrameView) -> Vec<Layer<'a>> + 'a>;

/// The whole picture, or one layer or folder of it by itself, at one frame
/// after another, any part of it as straight RGBA of 0 to 1.
pub(crate) struct Floats<'a> {
    gather: Gather<'a>,
    seen: Option<FrameView>,
    layers: Vec<Layer<'a>>,
}

impl<'a> Floats<'a> {
    pub(crate) fn new(arena: &'a Arena, picture: EntityId, options: RenderOptions) -> Self {
        let mut gather = frames(arena, picture, options, RETAINED_BYTES);
        Self {
            gather: Box::new(move |view| {
                let layers = gather(view);
                match view.alone {
                    Some(id) => super::alone(arena, layers, id),
                    None => layers,
                }
            }),
            seen: None,
            layers: Vec::new(),
        }
    }

    /// Goes to the frame `view` shows, by itself what it says is alone.
    pub(crate) fn show(&mut self, view: FrameView) {
        if self.seen.as_ref() != Some(&view) {
            self.layers = Vec::new();
            self.layers = (self.gather)(&view);
            self.seen = Some(view);
        }
    }

    pub(crate) fn part(&mut self, rect: [u32; 4]) -> Vec<f32> {
        composite_each(&mut self.layers, rect, |color| {
            color.map(|value| value.clamp(0.0, 1.0))
        })
    }
}

fn frames<'a>(
    arena: &'a Arena,
    picture: EntityId,
    options: RenderOptions,
    limit: usize,
) -> impl FnMut(&FrameView) -> Vec<Layer<'a>> + 'a {
    let mut cameras = CameraRasters::exact();
    move |view| {
        let layers = cameras.gather(arena, picture, options, Some(view), None);
        if remaining(&layers, limit).is_none() {
            // The current stack holds shared handles through composition.
            cameras = CameraRasters::exact();
        }
        layers
    }
}

// Gather borrows all source rasters from the snapshot. Only the live
// cameras substitute an owned tile, shared with CameraRasters.
fn remaining(layers: &[Layer<'_>], limit: usize) -> Option<usize> {
    layers
        .iter()
        .try_fold(limit, |left, layer| match &layer.source {
            Source::Group(children) => remaining(children, left),
            Source::Raster {
                raster: Cow::Owned(tile),
                ..
            } => left.checked_sub(tile.bytes()?.len()),
            _ => Some(left),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        doc,
        three::{self, View3D, world},
    };
    use sue_core::{Entity, ReversibleTransaction};

    fn pixels<'a>(layers: &'a [Layer<'_>], id: EntityId) -> Option<&'a [u8]> {
        layers.iter().find_map(|layer| match &layer.source {
            Source::Group(children) => pixels(children, id),
            Source::Raster {
                raster: Cow::Owned(tile),
                ..
            } if layer.id == Some(id) => tile.bytes(),
            _ => None,
        })
    }

    #[test]
    fn overlay_changes_reuse_both_cameras_and_only_a_changed_shot_is_replaced() {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: 64,
            height: 48,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, world) = world::create(&arena, picture, None).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, plane) = world::add_plane(&arena, picture, world).unwrap();
        make.apply(&mut arena).unwrap();
        doc::raster_mut(&mut arena, plane)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .fill(255);
        let (mut make, folder) = doc::new_folder(&arena, picture, Some(world), true);
        make.apply(&mut arena).unwrap();
        doc::set(folder, picture::BLEND, "normal")
            .apply(&mut arena)
            .unwrap();
        let cube = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
        let (mut make, model) = three::new_layer(&arena, picture, None, "Cube", cube).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, overlay) = doc::add_raster_layer(
            &arena,
            picture,
            None,
            "Overlay".to_owned(),
            Some([0, 64, 128, 70]),
        )
        .unwrap();
        make.apply(&mut arena).unwrap();
        let mut gather = frames(&arena, picture, RenderOptions::default(), RETAINED_BYTES);
        let mut view = FrameView::default();
        view.views_3d.push((
            model,
            View3D {
                yaw: -50.,
                ..View3D::default()
            },
        ));
        let first = gather(&view);
        view.opacities.push((overlay, 0.5));
        let second = gather(&view);
        // Keep both stacks alive. Identical allocations are proof of
        // actual raster reuse, even for visually identical renders.
        for id in [world, model] {
            assert!(std::ptr::eq(
                pixels(&first, id).unwrap(),
                pixels(&second, id).unwrap()
            ));
        }
        view.views_3d.push((
            world,
            View3D {
                yaw: -12.,
                ..world::home()
            },
        ));
        let third = gather(&view);
        assert!(!std::ptr::eq(
            pixels(&second, world).unwrap(),
            pixels(&third, world).unwrap()
        ));
        assert!(std::ptr::eq(
            pixels(&second, model).unwrap(),
            pixels(&third, model).unwrap()
        ));
        view.views_3d[0].1.pitch = -18.;
        let fourth = gather(&view);
        assert!(std::ptr::eq(
            pixels(&third, world).unwrap(),
            pixels(&fourth, world).unwrap()
        ));
        assert!(!std::ptr::eq(
            pixels(&third, model).unwrap(),
            pixels(&fourth, model).unwrap()
        ));

        // A one-camera budget must count both, including the nested shot.
        let mut small = frames(&arena, picture, RenderOptions::default(), 64 * 48 * 4);
        let left = small(&view);
        let right = small(&view);
        for id in [world, model] {
            let (a, b) = (pixels(&left, id).unwrap(), pixels(&right, id).unwrap());
            assert!(!std::ptr::eq(a, b) && a == b);
        }
    }
}
