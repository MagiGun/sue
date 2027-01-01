//! One animation frame's view of the layers: the cels it hides, the ones
//! shown faintly around it, and what its camera folders see.

use std::collections::HashSet;

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture;

use super::gather::{gather_view, prepare};
use super::rows::{
    fold_picked, fold_plain_picked, pick_rows, picks_plain, pixel, rows, visible_picks,
};
use super::{Compositor, RenderOptions};
use crate::depth::Depth;

#[cfg(test)]
mod tests;

/// How an animation frame shows the layers: the cels it hides, and the
/// ones shown faintly around it (onion skin, the light table).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameView {
    /// Cels not on this frame.
    pub hidden: HashSet<EntityId>,
    /// Cels shown anyway.
    pub onion: Vec<Skin>,
    /// Timeline Effects after local composition, sorted by layer or folder.
    pub fx: Vec<(EntityId, crate::anim::motion::fx::Sample)>,
    /// Camera folders and what each canvas point sees through them (an
    /// affine map, `camera::Camera::map`).
    pub cameras: Vec<(EntityId, [f32; 6])>,
    /// The 3D layers with a live camera at this frame. Render the model
    /// through this camera before applying any 2D layer or folder motion.
    pub views_3d: Vec<(EntityId, crate::three::View3D)>,
    /// Joint poses and intrinsic model placements, independent of the
    /// member's transform in World Space.
    pub figures: Vec<(EntityId, crate::anim::motion::figure::Sample)>,
    /// World Space sources at their keyed placements for this frame.
    pub world_placements: Vec<(EntityId, crate::three::Placement)>,
    /// Shared World lighting at project time. A tool preview may append an override.
    pub world_lights: Vec<(EntityId, crate::three::world::lighting::Light)>,
    /// The source being edited face-on in this canvas only.
    pub world_edit: Option<EntityId>,
    /// Project the rest of the scene onto the editing plane as a light guide.
    pub world_guide: bool,
    /// Live object placement. Release commits a single document change.
    pub world_place: Option<(EntityId, crate::three::Placement)>,
    /// Layers and folders moved, turned or scaled by their keyframes at
    /// this frame: what each canvas point sees on them (an affine map, as
    /// for cameras).
    pub moves: Vec<(EntityId, [f32; 6])>,
    /// How much of a World Space picture is drawn. An export takes it apart.
    pub world_stage: crate::three::world::render::passes::Stage,
    /// Raster layers bent in their own coordinates before affine motion.
    pub pins: Vec<(EntityId, super::PinWarp)>,
    /// Layers and folders whose opacity their keyframes set at this frame
    /// (0 to 1), in place of their own.
    pub opacities: Vec<(EntityId, f32)>,
    /// Animated Project Colors sampled at this frame, sorted by fill id.
    /// Held drawings can share a prepared frame while the colors hold too.
    pub fill_colors: Vec<(EntityId, sue_core::Color)>,
    /// The movie layers and the frame of its movie each shows. The canvas
    /// takes the picture there is now ([`crate::movie::resolve`]), an
    /// export waits for the exact one.
    pub movies: Vec<crate::movie::Shown>,
    /// A mode under consideration in the Layer palette. Only the canvas
    /// carries this override, so exports and the layer itself stay intact.
    pub blend_preview: Option<(EntityId, sue_model::BlendMode)>,
    /// Each layer with a palette color shows its drawing in that color,
    /// as its layer color would, the picture itself unchanged (Layer
    /// Settings, Display palette colors on canvas).
    pub palette_colors: bool,
    /// The drawing of the review note being looked at, over everything
    /// ([`crate::review`]). Only the canvas shows it.
    pub review: Option<EntityId>,
    /// The one layer or folder that is drawn by itself. It shows even while
    /// its own eye, or that of a folder around it, is off.
    pub alone: Option<EntityId>,
    /// The picture's node compositor as it stands at this frame. Only what
    /// leaves Sue carries it ([`crate::nodes::finish`]), never the canvas.
    pub graph: Option<std::sync::Arc<crate::nodes::Plan>>,
}

impl FrameView {
    /// Replace one layer's render settings before committing a draft.
    pub fn preview_fx(&mut self, id: EntityId, fx: Option<crate::anim::motion::fx::Sample>) {
        match (self.fx.binary_search_by_key(&id, |pair| pair.0), fx) {
            (Ok(index), Some(fx)) => self.fx[index].1 = fx,
            (Err(index), Some(fx)) => self.fx.insert(index, (id, fx)),
            (Ok(index), None) => {
                self.fx.remove(index);
            }
            (Err(_), None) => {}
        }
    }

    pub(super) fn effects_on(&self, id: EntityId) -> Option<crate::anim::motion::fx::Sample> {
        let at = self.fx.binary_search_by_key(&id, |pair| pair.0).ok()?;
        Some(self.fx[at].1)
    }
}

/// `outer` followed by `inner`: the map that sees through `outer` first,
/// then through `inner` (each `[a, b, c, d, tx, ty]`, a point `(x, y)`
/// seeing `(a x + b y + tx, c x + d y + ty)`).
#[must_use]
pub fn compose(outer: [f32; 6], inner: [f32; 6]) -> [f32; 6] {
    let [a0, a1, a2, a3, a4, a5] = inner;
    let [b0, b1, b2, b3, b4, b5] = outer;
    [
        a0 * b0 + a1 * b2,
        a0 * b1 + a1 * b3,
        a2 * b0 + a3 * b2,
        a2 * b1 + a3 * b3,
        a0 * b4 + a1 * b5 + a4,
        a2 * b4 + a3 * b5 + a5,
    ]
}

impl FrameView {
    /// A gesture appended by the figure tool takes priority over the keys.
    #[must_use]
    pub fn figure(&self, layer: EntityId) -> Option<&crate::anim::motion::figure::Sample> {
        self.figures
            .iter()
            .rev()
            .find(|(id, _)| *id == layer)
            .map(|(_, sample)| sample)
    }

    /// A live placement gesture takes priority over this member's keys.
    /// With neither, draw the source at its saved placement.
    #[must_use]
    pub fn world_placement(&self, id: EntityId) -> Option<crate::three::Placement> {
        self.world_place
            .iter()
            .chain(&self.world_placements)
            .find(|(layer, _)| *layer == id)
            .map(|(_, at)| *at)
    }

    /// The shared light for a World camera, including a preview override.
    #[must_use]
    pub fn world_light(&self, id: EntityId) -> Option<crate::three::world::lighting::Light> {
        self.world_lights
            .iter()
            .rev()
            .find(|(camera, _)| *camera == id)
            .map(|(_, light)| *light)
    }

    /// The camera for a 3D layer, including a preview appended by a tool.
    #[must_use]
    pub fn view_3d(&self, id: EntityId) -> Option<crate::three::View3D> {
        self.views_3d
            .iter()
            .rev()
            .find(|(layer, _)| *layer == id)
            .map(|(_, view)| *view)
    }

    /// The opacity the keyframes give `id` at this frame, if they set one.
    #[must_use]
    pub fn opacity_of(&self, id: EntityId) -> Option<f32> {
        self.opacities
            .iter()
            .find(|(layer, _)| *layer == id)
            .map(|(_, opacity)| *opacity)
    }

    /// What each canvas point sees on layer `id`: through every camera
    /// folder and keyed folder around it, outermost first, then through
    /// its own keyframes. `None` when nothing moves it.
    #[must_use]
    pub fn warp(&self, arena: &Arena, id: EntityId) -> Option<[f32; 6]> {
        if self.cameras.is_empty() && self.moves.is_empty() {
            return None;
        }
        let of = |layer: EntityId| {
            let camera = self
                .cameras
                .iter()
                .find(|(folder, _)| *folder == layer)
                .map(|(_, map)| *map);
            let moved = self
                .moves
                .iter()
                .find(|(moved, _)| *moved == layer)
                .map(|(_, map)| *map);
            match (camera, moved) {
                (Some(camera), Some(moved)) => Some(compose(camera, moved)),
                (camera, moved) => camera.or(moved),
            }
        };
        let mut out: Option<[f32; 6]> = None;
        let mut around = crate::doc::folders_around(arena, id);
        around.reverse();
        around.push(id);
        for layer in around {
            if let Some(map) = of(layer) {
                out = Some(match out {
                    Some(outer) => compose(outer, map),
                    None => map,
                });
            }
        }
        out
    }

    /// The same with every layer in `ids` hidden as well (a tool's own
    /// exclusions, as Fill and Auto Select take them).
    #[must_use]
    pub fn hiding(mut self, ids: impl IntoIterator<Item = EntityId>) -> Self {
        self.hidden.extend(ids);
        self
    }
}

/// A hidden cel shown anyway: in a color, faintly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    /// The cel.
    pub cel: EntityId,
    /// Its skin color (sRGB, 0 to 1).
    pub color: [f32; 3],
    /// How much of its own color gives way to the skin color: 1 for
    /// Monochrome, a half for Half color, 0 for Color.
    pub tint: f32,
    /// How much shows, 0 to 1.
    pub opacity: f32,
    /// What each canvas point sees on the layer, when a light table moved
    /// it.
    pub place: Option<[f32; 6]>,
    /// Shown even while the layer itself is hidden (a file only on the
    /// light table).
    pub force: bool,
}

/// As [`render`](super::render), for one animation frame's `view` of the
/// layers.
#[must_use]
pub fn render_view(
    arena: &Arena,
    picture: EntityId,
    rect: [u32; 4],
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Vec<u8> {
    render_layers(gather_view(arena, picture, options, view), rect)
}

/// What [`FrameView::alone`] names in `view`, by itself over the canvas of
/// `size`, as straight RGBA: laid on plainly, clipped to nothing. Drafts
/// show.
pub(crate) fn alone_pixels(
    arena: &Arena,
    picture: EntityId,
    view: &FrameView,
    [width, height]: [u32; 2],
) -> Vec<u8> {
    let layers = gather_view(arena, picture, RenderOptions::default(), Some(view));
    let layers = match view.alone {
        Some(id) => super::gather::alone(arena, layers, id),
        None => layers,
    };
    render_layers(layers, [0, 0, width, height])
}

/// [`render_view`] with 16 bits a channel, which holds everything a
/// picture of 16 bits does.
#[must_use]
pub fn render_view16(
    arena: &Arena,
    picture: EntityId,
    rect: [u32; 4],
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Vec<u16> {
    render_layers(gather_view(arena, picture, options, view), rect)
}

/// Return the same straight RGBA8 pixels as [`render_view`] in request
/// order, including duplicate points. Return `None` for a missing picture
/// or if any coordinate is outside it. No display checker is added.
///
/// Gather animation, camera, lighting and effect surfaces only once. Edge
/// filters need neighborhood data, so prepare small regions around the
/// sample points instead of allocating a buffer across the whole picture.
#[must_use]
pub fn sample_view(
    arena: &Arena,
    picture: EntityId,
    points: &[[u32; 2]],
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Option<Vec<[u8; 4]>> {
    let [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    if points.iter().any(|&[x, y]| x >= width || y >= height) {
        return None;
    }
    let mut bytes = vec![[0; 4]; points.len()];
    if points.is_empty() {
        return Some(bytes);
    }
    let mut layers = gather_view(arena, picture, options, view);
    // Nearby samples can share expanded filter edges. A pair of points
    // in opposite corners never forces an image-sized edge calculation.
    let block = |i: usize| (points[i][1] / 32, points[i][0] / 32);
    let mut order: Vec<_> = (0..points.len()).collect();
    order.sort_unstable_by_key(|&i| block(i));
    for group in order.chunk_by(|&i, &j| block(i) == block(j)) {
        let mut rect = [width, height, 0, 0];
        for &i in group {
            let [x, y] = points[i];
            rect = [
                rect[0].min(x),
                rect[1].min(y),
                rect[2].max(x + 1),
                rect[3].max(y + 1),
            ];
        }
        prepare(&mut layers, rect);
        for &i in group {
            let [x, y] = points[i];
            bytes[i] = straight_rgba(pixel(&layers, x, y));
        }
    }
    Some(bytes)
}

fn straight_rgba(pixel: [f32; 4]) -> [u8; 4] {
    pixel.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `layers` composited over `rect` as straight RGBA samples of either
/// depth.
pub(super) fn render_layers<S: Depth>(
    mut layers: Vec<super::gather::Layer<'_>>,
    rect: [u32; 4],
) -> Vec<S> {
    composite_each(&mut layers, rect, |color| color.map(S::of_unit))
}

/// `layers` composited over the rectangle, each pixel's straight RGBA (0
/// to 1) made into four values by `finish`.
pub(super) fn composite_each<T: Copy + Default + Send + Sync>(
    layers: &mut [super::gather::Layer<'_>],
    [x0, y0, x1, y1]: [u32; 4],
    finish: impl Fn([f32; 4]) -> [T; 4] + Sync,
) -> Vec<T> {
    let (width, height) = (
        x1.saturating_sub(x0) as usize,
        y1.saturating_sub(y0) as usize,
    );
    let values = width * height * 4;
    if values == 0 {
        return Vec::new();
    }
    // A shot can have hundreds of hidden drawings. Resolve each clipping
    // base once before skipping those drawings, then borrow just the rows
    // in use. Keep the same straight-alpha rounding on both paths.
    let kept = visible_picks(layers);
    if kept.is_empty() {
        return vec![T::default(); values];
    }
    prepare(layers, [x0, y0, x1, y1]);
    let layers = &*layers;
    let plain = picks_plain(layers, &kept);
    let mut out = vec![T::default(); values];
    rows(&mut out, width * 4, y0, width * height, |y, row| {
        let span = (x0..x1).zip(row.as_chunks_mut::<4>().0);
        if plain {
            let sources = pick_rows(layers, &kept, y);
            for (x, slot) in span {
                *slot = finish(fold_plain_picked(layers, &kept, &sources, x));
            }
        } else {
            for (x, slot) in span {
                *slot = finish(fold_picked(layers, &kept, x, y));
            }
        }
    });
    out
}

/// Picture pixel `(x, y)` as the screen shows it: composited as
/// [`render_view`] does, over the transparency checkerboard, opaque (the
/// pixel the CPU compositor's display holds there). `None` outside the
/// picture.
#[must_use]
pub fn shown_pixel(
    arena: &Arena,
    picture: EntityId,
    x: u32,
    y: u32,
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Option<[u8; 4]> {
    let [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    if x >= width || y >= height {
        return None;
    }
    let mut layers = gather_view(arena, picture, options, view);
    prepare(&mut layers, [x, y, x + 1, y + 1]);
    Some(super::rows::shown(pixel(&layers, x, y), x, y))
}

/// Composites the picture (or `only` one of its layers or folders, as it
/// is by itself: no blending, no clipping) as rows of straight RGBA, 0 to
/// 1, given to `each` from the top. See [`crate::depth::float_rows`].
pub(crate) fn float_rows(
    arena: &Arena,
    picture: EntityId,
    only: Option<EntityId>,
    options: RenderOptions,
    view: Option<&FrameView>,
    linear: bool,
    each: &mut dyn FnMut(u32, &[f32]),
) -> Option<[u32; 2]> {
    // Enough rows at a time to keep the cores busy, few enough that a
    // large picture never lies in memory as floats.
    const BAND: u32 = 64;
    let [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    let finish = |color: [f32; 4]| {
        let [r, g, b, a] = color.map(|value| value.clamp(0.0, 1.0));
        if linear {
            let light = |value: f32| sue_core::Transfer::Srgb.decode(f64::from(value)) as f32;
            [light(r), light(g), light(b), a]
        } else {
            [r, g, b, a]
        }
    };
    let mut layers = gather_view(arena, picture, options, view);
    if let Some(only) = only {
        layers = super::gather::alone(arena, layers, only);
    }
    for top in (0..height).step_by(BAND as usize) {
        let bottom = (top + BAND).min(height);
        let band = composite_each(&mut layers, [0, top, width, bottom], finish);
        for (y, row) in (top..bottom).zip(band.chunks_exact(width as usize * 4)) {
            each(y, row);
        }
    }
    Some([width, height])
}

/// As [`flatten`](super::flatten), for one animation frame's `view` of
/// the layers.
#[must_use]
pub fn flatten_view(
    arena: &Arena,
    picture: EntityId,
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Option<RasterTile2D> {
    let [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    let rect = [0, 0, width, height];
    if crate::endless::is_endless(arena, picture) {
        let size = [width, height];
        return crate::endless::view::whole(arena, picture, size, options.paper, &|_| false);
    }
    if let Some(view) = view.filter(|view| view.graph.is_some()) {
        return crate::nodes::Renderer::new(arena, picture, options).flatten(view);
    }
    if crate::depth::is_deep(arena, picture) {
        let pixels = render_view16(arena, picture, rect, options, view);
        return RasterTile2D::from_samples16(width, height, PixelFormat::Rgba8, &pixels).ok();
    }
    let pixels = render_view(arena, picture, rect, options, view);
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).ok()
}

impl Compositor {
    /// Sample a displayed pixel without a GPU readback. Parked screens
    /// lend the current camera projections to a one-pixel composite. The
    /// gather validates the lens, figure, cel and source revisions again
    /// in case input arrived before the next draw. The disposable map
    /// shares all its entries, even a large rig's pose and scene pixels.
    #[must_use]
    pub fn screen_pixel(&self, arena: &Arena, x: u32, y: u32) -> Option<[u8; 4]> {
        if !self.is_parked() && !self.showing_preview() && !self.keeps_window() {
            return self.pixel(x, y);
        }
        let [w, h] = picture::size(arena.get_by_id(self.picture).ok()?)?;
        if x >= w || y >= h {
            return None;
        }
        let mut layers = self.camera_rasters.clone().gather(
            arena,
            self.picture,
            RenderOptions::default(),
            self.view(),
            None,
        );
        prepare(&mut layers, [x, y, x + 1, y + 1]);
        Some(super::rows::shown(pixel(&layers, x, y), x, y))
    }

    /// Whether the last sync already saw these document revisions. A
    /// palette preview may repaint a clean tab without editing the picture.
    #[must_use]
    pub fn same_document(&mut self, arena: &Arena) -> bool {
        self.signature(arena) == self.seen
    }

    /// How the layers show now: the animation frame's view, if one is set.
    #[must_use]
    pub fn view(&self) -> Option<&FrameView> {
        self.view.as_ref()
    }

    /// Shows the layers as animation frame `view` has them (`None`: all
    /// of them); a change is composited on the next [`Self::sync`], and
    /// only where the frame shows something else than the last one (the
    /// cels that come and go, a layer its keyframes move).
    pub fn set_view(&mut self, mut view: Option<FrameView>) {
        // The palette colors stay shown through every frame's view.
        if self.palette_colors {
            view.get_or_insert_with(FrameView::default).palette_colors = true;
        }
        let changed = self.view != view;
        // Kept even when equal: it may bring a movie's picture along.
        self.view = view;
        if changed {
            self.view_changed = true;
            self.focus = None;
        }
    }

    /// Shows each layer's palette color on the canvas (`true`) or not; a
    /// change is composited on the next [`Self::sync`].
    pub fn set_palette_colors(&mut self, on: bool) {
        if self.palette_colors == on {
            return;
        }
        self.palette_colors = on;
        let mut view = self.view.take();
        if let Some(shown) = view.as_mut() {
            shown.palette_colors = false;
        }
        let view = view.filter(|shown| *shown != FrameView::default());
        self.set_view(view);
        // Even when the view stays the same, every layer is drawn again.
        self.seen.clear();
        self.focus = None;
    }

    /// Whether each layer's palette color shows on the canvas.
    #[must_use]
    pub fn palette_colors(&self) -> bool {
        self.palette_colors
    }
}
