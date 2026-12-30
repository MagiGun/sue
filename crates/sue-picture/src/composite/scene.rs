//! Draw the live 3D layers in a frame before ordinary layer composition.
//! A retained raster keeps its tile revisions, so a held camera costs no
//! redraw or GPU upload even while a different layer moves.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use sue_core::{Arena, Entity, EntityId, PixelFormat, REF, RasterTile2D};

use super::gather::{Layer, Source, gather_stack};
use super::{FrameView, LiveStroke, RenderOptions};
use crate::anim::motion::figure::Sample as FigureSample;
use crate::three::{self, View3D};

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod lighting_tests;
#[cfg(test)]
mod live_tests;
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
    figure: Option<Box<FigureSample>>,
    pixels: RasterTile2D,
}

/// Only the most recent visible frame, never a raster per keyframe.
#[derive(Clone, Debug, Default)]
pub(super) struct CameraRasters(
    HashMap<EntityId, Arc<Kept>>,
    super::gather::FxCache,
    /// Corrections reckon with everything a picture of 16 bits a channel
    /// holds ([`Self::exact`]).
    bool,
);

struct Frame<'a> {
    view: Option<&'a FrameView>,
    drafts: bool,
    ink: Option<(EntityId, u64, &'a dyn LiveStroke)>,
}

// Include both child order and the folder tree. Moving a row into a
// neighbor can change its masks without changing the picture's row order.
fn artwork_stamp(
    arena: &Arena,
    rows: &[EntityId],
    stamp: &mut DefaultHasher,
    affected: &mut HashSet<EntityId>,
) {
    let watch = |id: EntityId, stamp: &mut DefaultHasher| {
        (id, super::preview::source_revision(arena, id)).hash(stamp);
        if let Some(tile) = crate::doc::raster(arena, id) {
            tile.tile_revisions().hash(stamp);
        }
    };
    rows.len().hash(stamp);
    for &row in rows {
        affected.insert(row);
        crate::doc::folder_of(arena, row).hash(stamp);
        watch(row, stamp);
        if let Some(mask) = crate::doc::mask_of(arena, row) {
            watch(mask, stamp);
        }
        if let Ok(entity) = arena.get_by_id(row) {
            if entity.class() == crate::doc::MATERIAL_LAYER {
                if let Some(image) = crate::doc::linked::image_id(arena, row) {
                    watch(image, stamp);
                }
            } else if let Some(color) = crate::doc::swatches::link(entity) {
                watch(color, stamp);
            }
        }
    }
}

/// A held camera must stay cheap while other characters and cameras move.
/// Only the masks, members and folders of this shot affect its source pixels.
/// The lens itself is compared separately.
fn shot_frame(view: &FrameView, ids: &HashSet<EntityId>) -> FrameView {
    let include = |id: &EntityId| ids.contains(id);
    let world_edit = view.world_edit.filter(include);
    FrameView {
        hidden: view.hidden.intersection(ids).copied().collect(),
        moves: view
            .moves
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        cameras: view
            .cameras
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        pins: view
            .pins
            .iter()
            .filter(|(id, _)| include(id))
            .cloned()
            .collect(),
        // Hidden actors still move props attached to their joints.
        figures: view
            .figures
            .iter()
            .filter(|(id, _)| include(id))
            .cloned()
            .collect(),
        // The lens of a member is ignored in World Space, but its lighting
        // can change on every project frame during an actor hold.
        views_3d: view
            .views_3d
            .iter()
            .filter(|(id, _)| include(id))
            .map(|&(id, view)| {
                (
                    id,
                    crate::anim::motion::light::apply(view, View3D::default()),
                )
            })
            .collect(),
        opacities: view
            .opacities
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        fill_colors: view
            .fill_colors
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        movies: view
            .movies
            .iter()
            .filter(|movie| include(&movie.layer))
            .cloned()
            .collect(),
        fx: view
            .fx
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        world_placements: view
            .world_placements
            .iter()
            .filter(|(id, _)| include(id))
            .copied()
            .collect(),
        world_place: view.world_place.filter(|(id, _)| include(id)),
        blend_preview: view.blend_preview.filter(|(id, _)| include(id)),
        world_edit,
        world_guide: world_edit.is_some() && view.world_guide,
        world_stage: view.world_stage,
        ..FrameView::default()
    }
}

impl CameraRasters {
    /// For pixels that leave the screen: nothing is rounded to bytes on
    /// the way in a picture of 16 bits a channel.
    pub(super) fn exact() -> Self {
        Self(HashMap::new(), super::gather::FxCache::default(), true)
    }

    pub(super) fn gather<'a>(
        &mut self,
        arena: &'a Arena,
        picture: EntityId,
        options: RenderOptions,
        view: Option<&FrameView>,
        live: Option<&Arc<dyn LiveStroke>>,
    ) -> Vec<Layer<'a>> {
        let mut layers = gather_stack(arena, picture, options, view, self.2);
        let mut previous = std::mem::take(self);
        self.2 = previous.2;
        let ink = live.and_then(|stroke| {
            let version = stroke.projected_revision()?;
            let world = three::world::owner(arena, stroke.layer())?;
            Some((world, version, stroke.as_ref()))
        });
        self.apply(
            arena,
            picture,
            &Frame {
                view,
                drafts: options.drafts,
                ink,
            },
            &mut layers,
            &mut previous,
        );
        if let Some(view) = view.filter(|v| !v.fx.is_empty()) {
            self.1
                .bake(arena, picture, view, &mut layers, live, &mut previous.1);
        }
        layers
    }

    fn apply(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        frame: &Frame<'_>,
        layers: &mut [Layer<'_>],
        previous: &mut Self,
    ) {
        let Frame { view, drafts, ink } = *frame;
        for layer in layers {
            if !layer.style.visible {
                continue;
            }
            if let Source::Group(members) = &mut layer.source {
                self.apply(arena, picture, frame, members, previous);
                continue;
            }
            let (Some(id), Source::Raster { raster, .. }) = (layer.id, &mut layer.source) else {
                continue;
            };
            let Ok(entity) = arena.get_by_id(id) else {
                continue;
            };
            if entity.class() != three::CLASS {
                continue;
            }
            let world = three::world::is_camera(entity);
            let figure = view.and_then(|v| v.figure(id));
            let keyed = view.and_then(|v| v.view_3d(id));
            let mut camera = if world {
                keyed.unwrap_or_else(|| View3D::of(entity))
            } else if let Some(camera) = isolated_camera(entity, raster.format(), keyed, figure) {
                camera
            } else {
                continue;
            };
            let size = [raster.width(), raster.height()];
            let mut stamp = DefaultHasher::new();
            let painting = ink.filter(|(owner, _, _)| *owner == id);
            if let Some((_, version, _)) = painting {
                // The worker's pixels need not have entered the arena yet.
                version.hash(&mut stamp);
                camera.fast = true;
            }
            size.hash(&mut stamp);
            raster.tile_revisions().hash(&mut stamp);
            sources(arena, id, |id, revision| (id, revision).hash(&mut stamp));
            let mut affected = HashSet::new();
            if world {
                entity.revision().hash(&mut stamp);
                drafts.hash(&mut stamp);
                // The renderer excludes these folders from member masks
                // and motion. Moving the camera or one of its folders
                // changes that boundary without touching either entity.
                crate::doc::folders_around(arena, id).hash(&mut stamp);
                // World planes evaluate their tone grid in source space.
                // A DPI-only edit changes it without touching any member.
                let dpi = arena
                    .get_by_id(picture)
                    .ok()
                    .and_then(|page| page.properties().f64(sue_model::picture::DPI))
                    .unwrap_or(72.);
                dpi.to_bits().hash(&mut stamp);
                let members = three::world::members(arena, picture, id);
                let artwork = three::world::live_layers(arena, picture, &members);
                for parent in members {
                    // An empty exposure still drives any attached children.
                    // Watch its placement and links even with no raster.
                    if let Some((target, link)) = three::world::parent_stamp(arena, parent) {
                        link.hash(&mut stamp);
                        affected.insert(target);
                        if let Ok(layer) = arena.get_by_id(target) {
                            for (_, n) in three::Placement::of(layer).values() {
                                n.to_bits().hash(&mut stamp);
                            }
                        }
                    }
                    let Some(member) = three::world::exposed(arena, picture, parent, view) else {
                        continue;
                    };
                    if parent != member {
                        affected.insert(parent);
                        super::preview::source_revision(arena, parent).hash(&mut stamp);
                    }
                    member.hash(&mut stamp);
                    if view.is_some() {
                        affected.insert(member);
                    }
                    // The guide omits the working plane. Painting new pixels
                    // on it must not force another 3D scene render.
                    if let Some(selected) =
                        view.filter(|v| v.world_guide).and_then(|v| v.world_edit)
                        && three::world::edit_source(arena, selected) == member
                        && let Ok(plane) = arena.get_by_id(member)
                    {
                        affected.insert(selected);
                        three::world::faces_camera(arena, id, member).hash(&mut stamp);
                        for (_, n) in three::Placement::of(plane).values() {
                            n.to_bits().hash(&mut stamp);
                        }
                        continue;
                    }
                    if let Some(rows) = artwork.get(&member) {
                        view.is_some_and(|v| v.palette_colors).hash(&mut stamp);
                        artwork_stamp(arena, rows, &mut stamp, &mut affected);
                    }
                    for related in
                        std::iter::once(member).chain(crate::doc::folders_around(arena, member))
                    {
                        if view.is_some() {
                            affected.insert(related);
                        }
                        (related, super::preview::source_revision(arena, related)).hash(&mut stamp);
                        if let Some(mask) = crate::doc::mask_of(arena, related) {
                            mask.hash(&mut stamp);
                            super::preview::source_revision(arena, mask).hash(&mut stamp);
                        }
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
            let sample = view.filter(|_| world).map(|v| {
                let mut frame = shot_frame(v, &affected);
                if let Some(light) = three::world::lighting::resolved(arena, id, Some(v)) {
                    frame.world_lights.push((id, light));
                }
                frame
            });
            let kept = previous.0.remove(&id).filter(|old| {
                old.camera == camera
                    && old.source == source
                    && old.frame.as_deref() == sample.as_ref()
                    && old.figure.as_deref() == figure
            });
            let current = if let Some(kept) = kept {
                kept
            } else if let Some(pixels) = if world {
                three::world::render::render_live(
                    arena,
                    picture,
                    id,
                    &camera,
                    size,
                    view,
                    drafts,
                    painting.map(|(_, _, live)| live),
                )
            } else {
                draw(arena, id, &camera, size, figure)
            } {
                Arc::new(Kept {
                    camera,
                    source,
                    pixels,
                    frame: sample.map(Box::new),
                    figure: figure.cloned().map(Box::new),
                })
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

/// Canvas and layered exports can both reuse the saved raster for a
/// static model at its base camera. A sampled pose needs a fresh draw
/// even if there are no camera keys.
pub(super) fn isolated_camera(
    layer: &Entity,
    format: PixelFormat,
    keyed: Option<View3D>,
    figure: Option<&FigureSample>,
) -> Option<View3D> {
    if figure.is_some() {
        return Some(keyed.unwrap_or_else(|| View3D::of(layer)));
    }
    keyed.filter(|camera| format != PixelFormat::Rgba8 || *camera != View3D::of(layer))
}

pub(super) fn draw(
    arena: &Arena,
    layer: EntityId,
    view: &View3D,
    size: [u32; 2],
    figure: Option<&FigureSample>,
) -> Option<RasterTile2D> {
    let buffers = three::buffers_at(arena, layer, view, size, figure)?;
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
