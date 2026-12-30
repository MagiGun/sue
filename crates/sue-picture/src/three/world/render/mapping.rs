//! Picking and editing use the same camera, motion and sampling rules
//! as a rendered shot. Coordinates are always full-size picture pixels.

use super::{
    Arena, EntityId, FrameView, Layer, LayerStyle, PixelFormat, SampleMap, Shot, Source, View3D,
    doc, picture, plane, three,
};

/// A visible member under the pointer, in camera depth order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    /// The source layer.
    pub id: EntityId,
    /// Distance along the camera's forward axis.
    pub depth: f32,
    /// No colored source was hit. This is the nearest drawing sheet
    /// containing the point, so an empty one can receive its first mark.
    pub blank: bool,
}

pub(super) fn inside([x, y]: [f32; 2], [w, h]: [u32; 2]) -> bool {
    x >= 0. && y >= 0. && x < w as f32 && y < h as f32
}

impl Source<'_> {
    fn sheet(&self) -> Option<(&plane::Projection, [u32; 2])> {
        match self {
            Self::Plane(tile, plane) => Some((plane, [tile.width(), tile.height()])),
            Self::Artwork(art, plane) => Some((plane, art.size)),
            Self::Model(_) => None,
        }
    }
}

/// The nearest contributing source at a full-size canvas point. A hole
/// in a drawing reveals the model or drawing behind it. Ties follow the
/// layer stack. A blank sheet is returned only when nothing shows.
#[must_use]
pub fn pick(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
    point: [f32; 2],
    frame: Option<&FrameView>,
    drafts: bool,
) -> Option<Pick> {
    let size = picture::size(arena.get_by_id(picture).ok()?)?;
    let shot = Shot::new(arena, picture, world, view, size, frame, drafts)?;
    if !inside(point, size) {
        return None;
    }
    let camera = Layer::new(arena, world, frame, &[], drafts, 72.)?;
    let (local, opacity) = camera.locate(point);
    if opacity <= 0. || !inside(local, size) {
        return None;
    }
    let at = local.map(|n| n / shot.view.shrink as f32);
    let mut visible: Option<Pick> = None;
    let mut blank: Option<Pick> = None;
    shot.passes(None, Some(at), true, |pass| {
        let id = pass.id;
        if let Some(hit) = pass.at(at, &shot.view) {
            let depth = hit.depth;
            if visible.is_none_or(|old| depth.total_cmp(&old.depth).is_lt()) {
                visible = Some(Pick {
                    id,
                    depth,
                    blank: false,
                });
            }
        } else if visible.is_none()
            && let Some((plane, size)) = pass.source.sheet()
            && let Some((uv, depth)) = plane.project(at)
            && blank.is_none_or(|old| depth < old.depth)
        {
            let (p, opacity) = pass.layer.locate(uv);
            if opacity > 0. && inside(p, size) {
                blank = Some(Pick {
                    id,
                    depth,
                    blank: true,
                });
            }
        }
    })?;
    visible.or(blank)
}

#[derive(Clone, Debug)]
pub(super) struct LayerMap {
    offset: [f32; 2],
    motion: Option<SampleMap>,
    affine: [f32; 6],
    pins: bool,
}

fn solve([a, b, c, d]: [f32; 4], [x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let p = [(x * d - y * b) / det, (y * a - x * c) / det];
    p.iter().all(|n| n.is_finite()).then_some(p)
}

impl LayerMap {
    pub(super) fn new(arena: &Arena, id: EntityId, frame: Option<&FrameView>) -> Option<Self> {
        Some(Self {
            offset: LayerStyle::of(arena.get_by_id(id).ok()?)
                .offset
                .map(|n| n as f32),
            motion: frame.and_then(|f| f.sample_map(arena, id)),
            affine: frame
                .and_then(|f| f.warp(arena, id))
                .unwrap_or([1., 0., 0., 1., 0., 0.]),
            pins: frame.is_some_and(|f| f.pins.iter().any(|(target, _)| *target == id)),
        })
    }

    pub(super) fn at(&self, point: [f32; 2]) -> [f32; 2] {
        self.motion.as_ref().map_or(point, |m| m.at(point))
    }

    pub(super) fn local(&self, point: [f32; 2]) -> [f32; 2] {
        [point[0] - self.offset[0], point[1] - self.offset[1]]
    }

    pub(super) fn picture(&self, point: [f32; 2]) -> [f32; 2] {
        [point[0] + self.offset[0], point[1] + self.offset[1]]
    }

    pub(super) fn forward(&self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let [a, b, c, d, tx, ty] = self.affine;
        let mut p = solve([a, b, c, d], [x - tx, y - ty])?;
        if !self.pins {
            return Some(p);
        }
        // Pins are stored as an inverse grid. Solve against that same
        // grid for overlays. A fold with no reliable inverse is omitted.
        for _ in 0..12 {
            let [u, v] = self.at(p);
            if (x - u).abs().max((y - v).abs()) < 0.005 {
                return Some(p);
            }
            let [a, c] = self.at([p[0] + 0.25, p[1]]);
            let [b, d] = self.at([p[0], p[1] + 0.25]);
            let [dx, dy] = solve([a - u, b - u, c - v, d - v], [x - u, y - v])?;
            p = [p[0] + dx * 0.25, p[1] + dy * 0.25];
        }
        None
    }
}

/// A stable map between the visible canvas and the original drawing.
/// No source pixels are held. A stroke may keep this across frames.
#[derive(Clone, Debug)]
pub struct Drawing {
    plane: plane::Projection,
    world: LayerMap,
    source: LayerMap,
    canvas: [u32; 2],
    size: [u32; 2],
    shrink: f32,
}

/// Resolve the member's live placement, camera-facing mode and keyed
/// motion for this frame. Models have no two-dimensional drawing map.
#[must_use]
pub fn drawing(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    view: &View3D,
    frame: Option<&FrameView>,
) -> Option<Drawing> {
    if super::super::owner(arena, id) != Some(world) || three::is_3d(arena, id) {
        return None;
    }
    let id = super::super::edit_source(arena, id);
    let picture = picture::picture_of(arena, world)?;
    // An unfiltered still can expose several palette rows. Resolve the
    // same single drawing as the shot before offering a paint target.
    let member = super::super::member(arena, id);
    if crate::anim::is_animation_folder(arena, member)
        && super::super::exposed(arena, picture, member, frame) != Some(id)
    {
        return None;
    }
    let canvas = picture::size(arena.get_by_id(picture).ok()?)?;
    let shot = Shot::new(arena, picture, world, view, canvas, frame, true)?;
    // Skip off-clip exposures and invisible groups just as the renderer
    // does. A geometric hit must never paint a hidden source.
    let outside = doc::folders_around(arena, world);
    Layer::new(arena, world, frame, &[], true, 72.)?;
    Layer::new(arena, id, frame, &outside, true, 72.)?;
    let (source, size) = if super::super::is_live_plane(arena, id) {
        // Local edits, offsets and keys are already visible in the artwork
        // on this canvas. The guide maps that complete sheet to the shot.
        (
            LayerMap {
                offset: [0.; 2],
                motion: None,
                affine: [1., 0., 0., 1., 0., 0.],
                pins: false,
            },
            canvas,
        )
    } else {
        let local = shot.local_frame(&outside);
        let tile = doc::raster(arena, id).filter(|r| r.format() == PixelFormat::Rgba8)?;
        (
            LayerMap::new(arena, id, local.as_ref().or(frame))?,
            [tile.width(), tile.height()],
        )
    };
    Some(Drawing {
        plane: shot.plane(id)?,
        world: LayerMap::new(arena, world, frame)?,
        source,
        canvas,
        size,
        shrink: shot.view.shrink as f32,
    })
}

impl Drawing {
    /// Original picture position including the source layer's offset.
    /// Reject rays outside the sheet or through the camera horizon.
    #[must_use]
    pub fn to_plane(&self, point: [f32; 2]) -> Option<[f32; 2]> {
        if !inside(point, self.canvas) {
            return None;
        }
        let p = self.world.local(self.world.at(point));
        if !inside(p, self.canvas) {
            return None;
        }
        let (uv, _) = self.plane.project(p.map(|n| n / self.shrink))?;
        if !uv.iter().all(|v| v.is_finite()) {
            return None;
        }
        let source = self.source.at(uv);
        inside(self.source.local(source), self.size).then_some(source)
    }

    /// Canvas position of a drawing point including the layer's offset.
    /// Unclipped so a partly offscreen outline can be drawn.
    #[must_use]
    pub fn to_canvas(&self, point: [f32; 2]) -> Option<[f32; 2]> {
        let p = self.plane.screen(self.source.forward(point)?)?;
        self.world
            .forward(self.world.picture(p.map(|n| n * self.shrink)))
    }

    /// The projected drawing's four corners, clockwise from its top left
    /// in the source. A reversed sheet reverses their order on screen.
    #[must_use]
    pub fn corners(&self) -> Option<[[f32; 2]; 4]> {
        let [w, h] = self.size.map(|n| n as f32);
        let at = |p| self.to_canvas(self.source.picture(p));
        Some([at([0., 0.])?, at([w, 0.])?, at([w, h])?, at([0., h])?])
    }

    // Local layer motion before the perspective projection, so framing
    // also works for a layer currently behind or outside the lens.
    pub(in crate::three::world) fn sheet(&self) -> Option<[[f32; 2]; 4]> {
        let [w, h] = self.size.map(|n| n as f32);
        let at = |p| self.source.forward(self.source.picture(p));
        Some([at([0., 0.])?, at([w, 0.])?, at([w, h])?, at([0., h])?])
    }

    /// Project the center of the source raster.
    #[must_use]
    pub fn center(&self) -> Option<[f32; 2]> {
        self.to_canvas(self.source.picture(self.size.map(|n| n as f32 * 0.5)))
    }
}
