//! Draw the live 3D layers in a frame before ordinary layer composition.
//! A retained raster keeps its tile revisions, so a held camera costs no
//! redraw or GPU upload even while a different layer moves.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use sue_core::{Arena, EntityId, PixelFormat, REF, RasterTile2D};

use super::gather::{Layer, Source, gather_stack};
use super::{FrameView, RenderOptions};
use crate::three::{self, View3D};

#[cfg(test)]
mod tests;

/// A model and its painted textures can change independently of the
/// layer. Watch the same sources for canvas changes and raster reuse.
pub(super) fn sources(arena: &Arena, layer: EntityId, mut visit: impl FnMut(EntityId, u64)) {
    let Some(model) = three::model_of(arena, layer) else {
        return;
    };
    visit(model, super::preview::source_revision(arena, model));
    for id in arena.relations().targets(model, REF) {
        if let Ok(texture) = arena.get_by_id(id)
            && texture.class() == three::paint::CLASS
        {
            visit(id, texture.revision());
        }
    }
}

#[derive(Debug)]
struct Kept {
    camera: View3D,
    source: u64,
    frame: Option<Box<FrameView>>,
    pixels: RasterTile2D,
}

/// Only the most recent visible frame, never a raster per keyframe.
#[derive(Debug, Default)]
pub(super) struct CameraRasters(HashMap<EntityId, Kept>);

impl CameraRasters {
    pub(super) fn gather<'a>(
        &mut self,
        arena: &'a Arena,
        picture: EntityId,
        options: RenderOptions,
        view: Option<&FrameView>,
    ) -> Vec<Layer<'a>> {
        let mut layers = gather_stack(arena, picture, options, view);
        let mut previous = std::mem::take(self);
        self.apply(
            arena,
            picture,
            view,
            options.drafts,
            &mut layers,
            &mut previous,
        );
        layers
    }

    fn apply(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        view: Option<&FrameView>,
        drafts: bool,
        layers: &mut [Layer<'_>],
        previous: &mut Self,
    ) {
        for layer in layers {
            if !layer.style.visible {
                continue;
            }
            if let Source::Group(members) = &mut layer.source {
                self.apply(arena, picture, view, drafts, members, previous);
                continue;
            }
            let (Some(id), Source::Raster { raster, .. }) = (layer.id, &mut layer.source) else {
                continue;
            };
            let world = three::world::is_world(arena, id);
            let keyed = view.and_then(|v| v.view_3d(id));
            if !world && keyed.is_none() {
                continue;
            }
            let Ok(entity) = arena.get_by_id(id) else {
                continue;
            };
            let camera = keyed.unwrap_or_else(|| View3D::of(entity));
            if entity.class() != three::CLASS
                || (!world && camera == View3D::of(entity) && raster.format() == PixelFormat::Rgba8)
            {
                continue;
            }
            let size = [raster.width(), raster.height()];
            let mut stamp = DefaultHasher::new();
            size.hash(&mut stamp);
            raster.tile_revisions().hash(&mut stamp);
            sources(arena, id, |id, revision| (id, revision).hash(&mut stamp));
            if world {
                entity.revision().hash(&mut stamp);
                drafts.hash(&mut stamp);
                for member in three::world::members(arena, picture, id) {
                    member.hash(&mut stamp);
                    // The guide omits the working plane. Painting new pixels
                    // on it must not force another 3D scene render.
                    if view.is_some_and(|v| v.world_guide && v.world_edit == Some(member))
                        && let Ok(plane) = arena.get_by_id(member)
                    {
                        for (_, n) in three::Placement::of(plane).values() {
                            n.to_bits().hash(&mut stamp);
                        }
                        continue;
                    }
                    for related in std::iter::once(member)
                        .chain(crate::doc::mask_of(arena, member))
                        .chain(crate::doc::folders_around(arena, member))
                    {
                        super::preview::source_revision(arena, related).hash(&mut stamp);
                    }
                    if let Some(art) = crate::doc::raster(arena, member) {
                        art.tile_revisions().hash(&mut stamp);
                    }
                    sources(arena, member, |id, revision| {
                        (id, revision).hash(&mut stamp)
                    });
                }
            }
            let source = stamp.finish();
            let kept = previous.0.remove(&id).filter(|old| {
                old.camera == camera
                    && old.source == source
                    && (!world || old.frame.as_deref() == view)
            });
            let current = if let Some(kept) = kept {
                kept
            } else if let Some(pixels) = if world {
                three::world::render(arena, picture, id, &camera, size, view, drafts)
            } else {
                draw(arena, id, &camera, size)
            } {
                Kept {
                    camera,
                    source,
                    pixels,
                    frame: view.filter(|_| world).map(|v| Box::new(v.clone())),
                }
            } else {
                // Missing model data still leaves the layer's saved image.
                continue;
            };
            // RasterTile2D shares the pixel buffer and keeps its revisions.
            *raster = Cow::Owned(current.pixels.clone());
            self.0.insert(id, current);
        }
    }
}

fn draw(arena: &Arena, layer: EntityId, view: &View3D, size: [u32; 2]) -> Option<RasterTile2D> {
    let buffers = three::buffers_of(arena, layer, view, size)?;
    if view.shrink <= 1 {
        return three::draw(&buffers, view);
    }
    // Interactive previews may request a reduced grid. Expand it before
    // the layer's masks, effects and 2D transforms read canvas pixels.
    let preview = three::Quick::draw(&buffers, view, size)?;
    let mut raster = RasterTile2D::new(size[0], size[1], PixelFormat::Rgba8).ok()?;
    let _ = preview.put(raster.bytes_mut()?, Some([0; 4]));
    Some(raster)
}
