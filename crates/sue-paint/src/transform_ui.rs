//! Sue Paint's transforms, as in Clip Studio Paint: Scale/Rotate (Ctrl+T),
//! Free Transform (Ctrl+Shift+T), Scale, Rotate, Skew, Distort,
//! Perspective and Mesh Transformation. The selected part of the current
//! layer (or all of it, or every layer of the current folder and of the
//! layers picked with it) goes in a box with handles:
//!
//! - a corner scales (keeping the shape unless Shift, or unless Keep
//!   aspect ratio is off), or in the modes that free the corners goes
//!   its own way; Ctrl on a corner distorts in any mode;
//! - an edge stretches, inside moves, outside turns around the rotation
//!   centre (Shift turns in steps of 15 degrees);
//! - the rotation centre is a handle of its own, and the bar puts it on
//!   any of the box's corners, edges or its middle;
//! - Mesh Transformation lays a lattice of a chosen number of points each
//!   way, each dragged on its own.
//!
//! The bar above the canvas holds what Clip Studio Paint keeps in the
//! Transform's Tool Property (the mode, the rotation centre, Keep aspect
//! ratio, Keep original image, the scale, angle and position as numbers)
//! with Reset, Cancel and OK. Enter keeps it as one undo step for every
//! layer it changed, Esc puts everything back.
//!
//! While a handle is dragged nothing is resampled: the layers show what
//! stays of them, and each piece is uploaded once as a texture and drawn
//! through the box as a mesh, so a drag frame costs a few vertices. Let
//! go, the pieces are laid in for real, redoing only the pixels they
//! covered or cover now.

use std::borrow::Cow;

use egui::{Id, Key, Modifiers, Pos2, Rect, Ui, Vec2, pos2};
use sue_core::{Depth, EntityId, RasterTile2D};
use sue_wm::icons::Icon;
use sue_wm::ui::{Elevation, Radius, Space, Tip};
use sue_wm::{AppletContext, ArenaEdit, Theme};

use crate::doc;
use crate::launchers::{Button, Slot};
use crate::studio::{Gesture, SuePaint};
use crate::transform::{self, Lattice, Mode, Quad};
use crate::view::View;

mod vector;

pub(crate) mod compact;
mod extend;
mod touch;

/// What a press in the transform box grabbed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    /// A corner, 0 top left, then clockwise.
    Corner(usize),
    /// An edge: 0 top, 1 right, 2 bottom, 3 left.
    Edge(usize),
    /// The inside: moves it.
    Move,
    /// Outside the box: turns it around the rotation centre.
    Rotate,
    /// The rotation centre itself.
    Pivot,
    /// A point of Mesh Transformation's lattice, by its place in it.
    Point(usize),
}

/// Where the rotation centre sits: one of the box's nine points, or
/// wherever it was dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pivot {
    #[default]
    Middle,
    /// A point of the box: `(u, v)` in halves, 0 to 2 each way.
    Point(u8, u8),
    /// Dragged, in picture pixels.
    Free,
}

impl Pivot {
    /// The choices the bar lists, in reading order, then Free.
    pub(crate) const LIST: [Self; 10] = [
        Self::Point(0, 0),
        Self::Point(1, 0),
        Self::Point(2, 0),
        Self::Point(0, 1),
        Self::Middle,
        Self::Point(2, 1),
        Self::Point(0, 2),
        Self::Point(1, 2),
        Self::Point(2, 2),
        Self::Free,
    ];

    pub(crate) fn label(self) -> String {
        match self {
            Self::Middle | Self::Point(1, 1) => tr!("pivot-middle"),
            Self::Point(0, 0) => tr!("pivot-top-left"),
            Self::Point(1, 0) => tr!("pivot-top"),
            Self::Point(2, 0) => tr!("pivot-top-right"),
            Self::Point(0, 1) => tr!("pivot-left"),
            Self::Point(2, 1) => tr!("pivot-right"),
            Self::Point(0, 2) => tr!("pivot-bottom-left"),
            Self::Point(1, 2) => tr!("pivot-bottom"),
            Self::Point(..) => tr!("pivot-bottom-right"),
            Self::Free => tr!("pivot-free"),
        }
    }

    /// Where it is on `quad`, or `None` for a dragged one.
    fn on(self, quad: &Quad) -> Option<[f32; 2]> {
        match self {
            Self::Middle => Some(transform::middle(quad)),
            Self::Point(u, v) => Some(transform::on_quad(
                quad,
                [f32::from(u) / 2.0, f32::from(v) / 2.0],
            )),
            Self::Free => None,
        }
    }
}

/// What transforms keep from one use to the next (the Transform's Tool
/// Property in Clip Studio Paint), and Puppet warp's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TransformPrefs {
    /// A corner keeps the box's shape (Shift does the other).
    pub keep_aspect: bool,
    /// What is transformed stays where it was too (Keep original image).
    pub keep_original: bool,
    /// Mesh Transformation's points across and down.
    pub mesh: [usize; 2],
    /// Where a new transform puts its rotation centre.
    pub pivot: Pivot,
    /// How the moved pixels are sampled (Interpolation method).
    pub interpolation: transform::Interpolation,
    /// Puppet warp's settings.
    pub puppet: crate::warp::PuppetSettings,
}

impl Default for TransformPrefs {
    fn default() -> Self {
        Self {
            keep_aspect: true,
            keep_original: false,
            mesh: [4, 4],
            pivot: Pivot::Middle,
            interpolation: transform::Interpolation::Smooth,
            // A mesh square of 16 pixels: as fine as a bend needs, and
            // coarse enough to see the drawing through its lines.
            puppet: crate::warp::PuppetSettings {
                spacing: 16,
                ..crate::warp::PuppetSettings::default()
            },
        }
    }
}

/// One layer being transformed.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub layer: EntityId,
    pub size: [u32; 2],
    pub before: RasterTile2D,
    pub rest: Vec<u8>,
    pub piece: Vec<u8>,
    /// `rest` and `piece` of a layer of 16 bits a channel. The preview
    /// shows 8; what is kept comes from these.
    pub deep: Option<(Vec<u16>, Vec<u16>)>,
    /// The piece's rectangle in the layer's pixels.
    pub rect: [u32; 4],
    pub offset: [i64; 2],
}

impl Part {
    /// The piece's rectangle in picture pixels.
    fn picture_rect(&self) -> [f32; 4] {
        let [ox, oy] = self.offset.map(|value| value as f32);
        let [x0, y0, x1, y1] = self.rect.map(|value| value as f32);
        [x0 + ox, y0 + oy, x1 + ox, y1 + oy]
    }

    fn piece_size(&self) -> [u32; 2] {
        [self.rect[2] - self.rect[0], self.rect[3] - self.rect[1]]
    }

    /// The layer without the piece, or with it when the original stays.
    fn base(&self, keep_original: bool) -> &[u8] {
        if keep_original {
            self.before.bytes().unwrap_or_default()
        } else {
            &self.rest
        }
    }

    /// [`Self::base`] and the piece at 16 bits, for a layer that has them.
    fn at_depth(&self, keep_original: bool) -> Option<(Cow<'_, [u16]>, &[u16])> {
        let (rest, piece) = self.deep.as_ref()?;
        let base = if keep_original {
            u16::read(&self.before)?
        } else {
            Cow::Borrowed(rest.as_slice())
        };
        Some((base, piece))
    }
}

/// What a transform's preview shows: the box, the lattice's points,
/// whether the original stays under it and how the pixels are sampled.
pub(crate) type Shown = (Quad, Option<Vec<[f32; 2]>>, bool, transform::Interpolation);

/// A transform in progress.
#[derive(Clone, Debug)]
pub(crate) struct TransformSession {
    /// Every layer it changes; the first is the current one.
    pub parts: Vec<Part>,
    /// A vector session keeps the original editable paths and a shared
    /// cache. No raster pieces are cut out of the layer.
    vector: Option<Box<vector::Editing>>,
    /// The box as it began, in picture pixels: around every piece.
    pub rect: [f32; 4],
    pub mode: Mode,
    /// Every corner its own (a mode that frees them, or Ctrl on one).
    pub free: bool,
    /// Scale/Rotate: the middle, the scale each way and the turn.
    pub center: [f32; 2],
    pub scale: [f32; 2],
    pub angle: f32,
    /// The corners when they are free, in picture pixels.
    pub corners: Quad,
    /// The rotation centre and where it is when dragged.
    pub pivot: Pivot,
    pub pivot_at: [f32; 2],
    /// Mesh Transformation's lattice, in picture pixels.
    pub mesh: Option<Lattice>,
    /// What the preview last showed.
    pub shown: Option<Shown>,
    /// The selection was transformed, so it moves along.
    pub selected: bool,
    /// Tool Property's OK (`true`) or Cancel (`false`) was pressed: the
    /// canvas ends the transform on its next frame.
    pub asked: Option<bool>,
    /// While the box is dragged the layers hold only what stays of them
    /// (Keep original image as this says) and the pieces are a ghost
    /// drawn over the canvas; `shown` is then `None`.
    pub bare: Option<bool>,
    /// The pieces as textures for that ghost, made once.
    pub ghost: Option<Ghost>,
}

/// The pieces of a transform as textures, `lod` times halved, sampled
/// nearest or smoothly: what is drawn through the box while it is
/// dragged, so a drag costs a few vertices a frame and no pixel work.
#[derive(Clone)]
pub(crate) struct Ghost {
    lod: u32,
    nearest: bool,
    /// Each piece's texture and its size there (a clear pixel all round
    /// it besides).
    textures: Vec<(egui::TextureHandle, [usize; 2])>,
}

impl Ghost {
    /// The source image of a pinned layer, uploaded only when the view
    /// crosses a resolution level. Transparent borders let partial grid
    /// cells extend outside the image without smearing their last pixel.
    pub(crate) fn pinned(
        cached: &mut Option<Self>,
        ctx: &egui::Context,
        (source, [w, h]): (&[u8], [u32; 2]),
        nearest: bool,
        screen: &dyn Fn([f32; 2]) -> Pos2,
        faces: &[(crate::warp::Triangle, crate::warp::Triangle)],
    ) -> egui::Mesh {
        let scale = (screen([1., 0.]) - screen([0., 0.])).length() * ctx.pixels_per_point();
        let mut lod = lod_for_scale(scale, 4);
        let limit = ctx.input(|i| i.max_texture_side).clamp(64, 4096) as u32 - 2;
        while lod < 12 && w.max(h).div_ceil(1 << lod) > limit {
            lod += 1;
        }
        if cached
            .as_ref()
            .is_none_or(|g| g.lod != lod || g.nearest != nearest)
        {
            let (inner, rgba) = ghost_pixels(source, w, h, lod);
            let image =
                egui::ColorImage::from_rgba_unmultiplied([inner[0] + 2, inner[1] + 2], &rgba);
            let filter = if nearest {
                egui::TextureOptions::NEAREST
            } else {
                egui::TextureOptions::LINEAR
            };
            *cached = Some(Self {
                lod,
                nearest,
                textures: vec![(ctx.load_texture("sue-pinned-art", image, filter), inner)],
            });
        }
        let Some((texture, inner)) = cached.as_ref().and_then(|g| g.textures.first()) else {
            return egui::Mesh::default();
        };
        let [tw, th] = inner.map(|side| side as f32);
        let mut mesh = egui::Mesh::with_texture(texture.id());
        mesh.vertices.reserve(faces.len() * 3);
        mesh.indices.reserve(faces.len() * 3);
        for (from, to) in faces {
            for i in 0..3 {
                let [u, v] = from[i];
                mesh.indices.push(mesh.vertices.len() as u32);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: screen(to[i]),
                    uv: pos2(
                        (u * tw / w.max(1) as f32 + 1.) / (tw + 2.),
                        (v * th / h.max(1) as f32 + 1.) / (th + 2.),
                    ),
                    color: egui::Color32::WHITE,
                });
            }
        }
        mesh
    }
}

impl std::fmt::Debug for Ghost {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Texture handles say nothing useful, so only their count shows.
        write!(
            out,
            "Ghost {{ lod: {}, nearest: {}, textures: {} }}",
            self.lod,
            self.nearest,
            self.textures.len()
        )
    }
}

impl TransformSession {
    /// The Object tool and both sizes of transform controls share this setting.
    pub(crate) fn vector_width(&mut self) -> Option<&mut bool> {
        self.vector.as_mut().map(|edit| &mut edit.thicken)
    }

    fn box_size(&self) -> [f32; 2] {
        [self.rect[2] - self.rect[0], self.rect[3] - self.rect[1]]
    }

    /// The box as it stands, in picture pixels.
    pub(crate) fn quad(&self) -> Quad {
        if self.free {
            self.corners
        } else {
            let [w, h] = self.box_size();
            transform::rotated(self.center, w, h, self.scale, self.angle)
        }
    }

    /// The rotation centre now, in picture pixels.
    pub(crate) fn pivot_point(&self) -> [f32; 2] {
        self.pivot.on(&self.quad()).unwrap_or(self.pivot_at)
    }

    /// On a thin stroke the default pivot occupies the entire interior
    /// hit band. Keep the middle available for moving the ink. A pivot
    /// deliberately placed by the artist stays draggable.
    fn middle_moves_ink(&self, corners: &[Pos2], reach: f32) -> bool {
        self.mode == Mode::ScaleRotate
            && self.pivot == Pivot::Middle
            && corners[0]
                .distance(corners[1])
                .min(corners[0].distance(corners[3]))
                <= 2.0 * reach
    }

    /// Mirrors the box: left to right when `horizontal`, else top to
    /// bottom, across its own middle.
    pub(crate) fn flip(&mut self, horizontal: bool) {
        if self.free {
            let middle = transform::middle(&self.corners);
            let axis = usize::from(!horizontal);
            for corner in &mut self.corners {
                corner[axis] = 2.0 * middle[axis] - corner[axis];
            }
        } else if horizontal {
            self.scale[0] = -self.scale[0];
        } else {
            self.scale[1] = -self.scale[1];
        }
    }

    /// Turns the box a quarter around the rotation centre, clockwise
    /// when `clockwise`.
    pub(crate) fn quarter_turn(&mut self, clockwise: bool) {
        let quarter = if clockwise {
            std::f32::consts::FRAC_PI_2
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        let pivot = self.pivot_point();
        self.turn_about(pivot, quarter, self.center, self.angle, self.quad());
    }

    /// Turned by `by` around `pivot` from how it was (`center`, `angle`,
    /// `quad`).
    fn turn_about(&mut self, pivot: [f32; 2], by: f32, center: [f32; 2], angle: f32, quad: Quad) {
        if self.free {
            self.corners = transform::turned(&quad, pivot, by);
        } else {
            let (sin, cos) = by.sin_cos();
            let (dx, dy) = (center[0] - pivot[0], center[1] - pivot[1]);
            self.center = [
                pivot[0] + dx * cos - dy * sin,
                pivot[1] + dx * sin + dy * cos,
            ];
            self.angle = angle + by;
        }
    }

    /// Back to where it started.
    pub(crate) fn reset(&mut self) {
        let [x0, y0, x1, y1] = self.rect;
        self.center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        self.scale = [1.0, 1.0];
        self.angle = 0.0;
        self.corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        self.free = self.mode.frees_corners();
        if let Some(mesh) = &mut self.mesh {
            mesh.to.clone_from(&mesh.from);
        }
    }

    /// The lattice's points where they are now, if it is a mesh.
    fn points(&self) -> Option<Vec<[f32; 2]>> {
        self.mesh.as_ref().map(|mesh| mesh.to.clone())
    }

    /// Part `index` as the box puts it, at the depth of its layer.
    fn rendered(
        &self,
        index: usize,
        keep_original: bool,
        interpolation: transform::Interpolation,
    ) -> Option<RasterTile2D> {
        let part = &self.parts[index];
        match part.at_depth(keep_original) {
            Some((base, piece)) => {
                extend::layer_of(part.size, self.render(index, &base, piece, interpolation))
            }
            None => extend::layer_of(
                part.size,
                self.render(index, part.base(keep_original), &part.piece, interpolation),
            ),
        }
    }

    /// The pixels of part `index` as the box puts them: its `piece` over
    /// `base`, sampled as `interpolation` says.
    fn render<S: Depth>(
        &self,
        index: usize,
        base: &[S],
        piece: &[S],
        interpolation: transform::Interpolation,
    ) -> Vec<S> {
        let part = &self.parts[index];
        let [w, h] = part.size;
        if let Some(mesh) = &self.mesh {
            let bent = part.mesh_pixels(piece, mesh, extend::Frame::new(part.size));
            return over(base, &bent);
        }
        let local = self.local_quad(index, &self.quad());
        transform::place_with(base, w, h, piece, part.piece_size(), &local, interpolation)
    }
}

impl TransformSession {
    /// A picture point as a fraction of the starting box: `[0, 0]` at its
    /// top left, `[1, 1]` at its bottom right.
    fn box_unit(&self, point: [f32; 2]) -> [f32; 2] {
        let extent = self.box_size().map(|side| side.max(1.0));
        [
            (point[0] - self.rect[0]) / extent[0],
            (point[1] - self.rect[1]) / extent[1],
        ]
    }

    /// Where part `index`'s piece lands for the box `quad`, in its
    /// layer's pixels.
    fn local_quad(&self, index: usize, quad: &Quad) -> Quad {
        let part = &self.parts[index];
        let [left, top, right, bottom] = part.picture_rect();
        let shift = part.offset.map(|value| value as f32);
        [[left, top], [right, top], [right, bottom], [left, bottom]].map(|corner| {
            let placed = transform::on_quad(quad, self.box_unit(corner));
            [placed[0] - shift[0], placed[1] - shift[1]]
        })
    }

    /// Brings part `index`'s layer `bytes` from what they show now to
    /// `target` (`None`: only what stays of the layer, Keep original
    /// image as `keep` says). Only the pixels the piece covered or will
    /// cover are redone, unless the lattice bends it or what stays of
    /// the layer changed. The rectangle redone, in the layer's pixels.
    fn show(
        &self,
        index: usize,
        target: Option<&Shown>,
        keep: bool,
        bytes: &mut [u8],
    ) -> Option<[u32; 4]> {
        let part = &self.parts[index];
        let layer = part.size;
        let kept_before = self
            .bare
            .or_else(|| self.shown.as_ref().map(|shown| shown.2));
        if self.mesh.is_some() || kept_before != Some(keep) {
            // A full redraw: the bend or the base under the piece changed.
            if let Some(&(_, _, keep_now, sampling)) = target {
                bytes.copy_from_slice(&self.render(
                    index,
                    part.base(keep_now),
                    &part.piece,
                    sampling,
                ));
            } else {
                bytes.copy_from_slice(part.base(keep));
            }
            return Some([0, 0, layer[0], layer[1]]);
        }
        let footprint = |shown: &Shown| transform::reach(&self.local_quad(index, &shown.0), layer);
        let dirty = rect_union(
            self.shown.as_ref().and_then(footprint),
            target.and_then(footprint),
        )?;
        restore_rect(bytes, part.base(keep), layer[0], dirty);
        if let Some((quad, _, _, sampling)) = target {
            let placed = self.local_quad(index, quad);
            transform::place_into(
                bytes,
                layer,
                &part.piece,
                part.piece_size(),
                &placed,
                *sampling,
                dirty,
            );
        }
        Some(dirty)
    }

    /// The detail level for ghost textures: what the zoom calls for, made
    /// coarser while any piece would still exceed the GPU's texture size.
    fn ghost_lod(&self, ctx: &egui::Context, to_screen: &dyn Fn([f32; 2]) -> Pos2) -> u32 {
        let one_pixel = to_screen([1.0, 0.0]) - to_screen([0.0, 0.0]);
        let device_scale = one_pixel.length() * ctx.pixels_per_point();
        // Two texels go to the clear border round each texture.
        let limit = ctx.input(|input| input.max_texture_side).max(64) as u32 - 2;
        let longest = self
            .parts
            .iter()
            .map(|part| part.piece_size().into_iter().max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let mut lod = lod_for_scale(device_scale, 4);
        while lod < 12 && longest.div_ceil(1 << lod) > limit {
            lod += 1;
        }
        lod
    }

    /// Makes the ghost textures again unless they already match `lod`
    /// and the sampling.
    fn refresh_ghost(&mut self, ctx: &egui::Context, lod: u32, nearest: bool) {
        if let Some(ghost) = &self.ghost
            && ghost.lod == lod
            && ghost.nearest == nearest
        {
            return;
        }
        use egui::TextureOptions as Sampling;
        let filter = if nearest {
            Sampling::NEAREST
        } else {
            Sampling::LINEAR
        };
        let mut textures = Vec::with_capacity(self.parts.len());
        for (index, part) in self.parts.iter().enumerate() {
            let [width, height] = part.piece_size();
            let (inner, rgba) = ghost_pixels(&part.piece, width, height, lod);
            let padded = [inner[0] + 2, inner[1] + 2];
            let image = egui::ColorImage::from_rgba_unmultiplied(padded, &rgba);
            let name = format!("sue-paint-transform-ghost-{index}");
            textures.push((ctx.load_texture(name, image, filter), inner));
        }
        self.ghost = Some(Ghost {
            lod,
            nearest,
            textures,
        });
    }

    /// The textured mesh that draws part `index`'s ghost through the box
    /// `quad` (or through the lattice when there is one), on screen.
    fn ghost_mesh(
        &self,
        index: usize,
        texture: egui::TextureId,
        inner: [usize; 2],
        quad: &Quad,
        to_screen: &dyn Fn([f32; 2]) -> Pos2,
    ) -> egui::Mesh {
        let part = &self.parts[index];
        let [left, top, right, bottom] = part.picture_rect();
        let span = [(right - left).max(1.0), (bottom - top).max(1.0)];
        // Texture coordinates for a fraction of the piece, inside the
        // one texel border.
        let texel = |fraction: [f32; 2]| {
            let [tw, th] = inner.map(|side| side as f32);
            pos2(
                (fraction[0] * tw + 1.0) / (tw + 2.0),
                (fraction[1] * th + 1.0) / (th + 2.0),
            )
        };
        let mut mesh = egui::Mesh::with_texture(texture);
        let mut add = |screen_at: Pos2, fraction: [f32; 2]| {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: screen_at,
                uv: texel(fraction),
                color: egui::Color32::WHITE,
            });
        };
        let (across, down) = match &self.mesh {
            Some(lattice) => {
                for (start, now) in lattice.from.iter().zip(&lattice.to) {
                    let fraction = [(start[0] - left) / span[0], (start[1] - top) / span[1]];
                    add(to_screen(*now), fraction);
                }
                (lattice.columns as u32, lattice.rows as u32)
            }
            None => {
                // Two triangles cannot follow a perspective quad, so free
                // corners get a 16 by 16 grid of cells.
                let cells: u32 = if self.free { 16 } else { 1 };
                let step = 1.0 / cells as f32;
                for row in 0..=cells {
                    for column in 0..=cells {
                        let fraction = [column as f32 * step, row as f32 * step];
                        let picture = [left + span[0] * fraction[0], top + span[1] * fraction[1]];
                        let placed = transform::on_quad(quad, self.box_unit(picture));
                        add(to_screen(placed), fraction);
                    }
                }
                (cells + 1, cells + 1)
            }
        };
        grid_triangles(across, down, &mut mesh.indices);
        mesh
    }
}

/// The smallest rectangle covering both, or whichever exists.
fn rect_union(a: Option<[u32; 4]>, b: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, b) => a.or(b),
    }
}

/// Copies the rectangle `rect` of `base` over `bytes`, both RGBA8 rows
/// `width` pixels long.
fn restore_rect(bytes: &mut [u8], base: &[u8], width: u32, rect: [u32; 4]) {
    let stride = width as usize * 4;
    let columns = rect[0] as usize * 4..rect[2] as usize * 4;
    let rows = bytes
        .chunks_exact_mut(stride)
        .zip(base.chunks_exact(stride))
        .skip(rect[1] as usize)
        .take(rect[3].saturating_sub(rect[1]) as usize);
    for (into, from) in rows {
        into[columns.clone()].copy_from_slice(&from[columns.clone()]);
    }
}

/// Two triangles for every cell of a grid of `across` by `down` vertices
/// laid out row by row.
fn grid_triangles(across: u32, down: u32, indices: &mut Vec<u32>) {
    for row in 1..down {
        for column in 1..across {
            let bottom_right = row * across + column;
            let bottom_left = bottom_right - 1;
            let top_right = bottom_right - across;
            let top_left = top_right - 1;
            indices.extend([
                top_left,
                top_right,
                bottom_right,
                top_left,
                bottom_right,
                bottom_left,
            ]);
        }
    }
}

/// How many times a piece may be halved for a view showing `scale` screen
/// pixels per picture pixel before it would look coarser than the screen,
/// at most `most`. Each halving is allowed while the halved piece would
/// still have at least one texel per screen pixel.
fn lod_for_scale(scale: f32, most: u32) -> u32 {
    if scale.is_nan() || scale <= 0.0 {
        return 0;
    }
    let mut lod = 0;
    let mut texel = scale;
    while lod < most && texel * 2.0 <= 1.0 {
        texel *= 2.0;
        lod += 1;
    }
    lod
}

/// A ghost's texture: `piece` (straight RGBA8, `width` by `height`)
/// reduced to `1 / 2^lod` along each side with a clear texel framing it.
/// Each reduced texel's color is weighted by alpha, so transparent pixels
/// do not tint it, and its alpha is the plain average. Answers the inner
/// size and the framed pixels.
fn ghost_pixels(piece: &[u8], width: u32, height: u32, lod: u32) -> ([usize; 2], Vec<u8>) {
    let block = 1_u32 << lod;
    let inner = [
        width.div_ceil(block).max(1) as usize,
        height.div_ceil(block).max(1) as usize,
    ];
    let framed_width = inner[0] + 2;
    let mut texture = vec![0_u8; framed_width * (inner[1] + 2) * 4];
    if width == 0 || height == 0 {
        return (inner, texture);
    }
    let texel_at = |column: usize, row: usize| ((row + 1) * framed_width + column + 1) * 4;
    let source_rows = piece.chunks_exact(width as usize * 4).take(height as usize);
    if lod == 0 {
        for (row, line) in source_rows.enumerate() {
            let start = texel_at(0, row);
            texture[start..start + line.len()].copy_from_slice(line);
        }
        return (inner, texture);
    }
    // Per reduced texel: alpha-weighted red, green, blue, the alpha total
    // and how many source pixels fell in it. One pass over the source.
    let mut sums = vec![[0.0_f32; 5]; inner[0] * inner[1]];
    for (y, line) in source_rows.enumerate() {
        let first = (y >> lod) * inner[0];
        for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            let sum = &mut sums[first + (x >> lod)];
            let weight = f32::from(pixel[3]);
            for (total, value) in sum.iter_mut().zip(&pixel[..3]) {
                *total += f32::from(*value) * weight;
            }
            sum[3] += weight;
            sum[4] += 1.0;
        }
    }
    let to_byte = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    for (cell, sum) in sums.iter().enumerate() {
        if sum[3] <= 0.0 {
            continue;
        }
        let at = texel_at(cell % inner[0], cell / inner[0]);
        for channel in 0..3 {
            texture[at + channel] = to_byte(sum[channel] / sum[3]);
        }
        texture[at + 3] = to_byte(sum[3] / sum[4]);
    }
    (inner, texture)
}

/// `top` (straight RGBA) laid over `under`, the same size.
fn over<S: Depth>(under: &[S], top: &[S]) -> Vec<S> {
    let mut out = under.to_vec();
    over_into(&mut out, top);
    out
}

fn over_into<S: Depth>(out: &mut [S], top: &[S]) {
    for (pixel, source) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(top.as_chunks::<4>().0)
    {
        let a = source[3].unit();
        if a <= 0.0 {
            continue;
        }
        let below = pixel[3].unit();
        let alpha = a + below * (1.0 - a);
        for channel in 0..3 {
            let mixed = source[channel].level() * a + pixel[channel].level() * below * (1.0 - a);
            pixel[channel] = S::round(mixed / alpha);
        }
        pixel[3] = S::round(alpha * 255.0);
    }
}

/// `v` turned by `angle` radians.
fn turn([x, y]: [f32; 2], angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

/// The mode a transform command starts in, by its name.
#[must_use]
pub(crate) fn mode_of(command: &str) -> Mode {
    match command {
        "edit.transform.scale_only" => Mode::Scale,
        "edit.transform.rotate" => Mode::Rotate,
        "edit.transform.free" => Mode::Free,
        "edit.transform.distort" => Mode::Distort,
        "edit.transform.skew" => Mode::Skew,
        "edit.transform.perspective" => Mode::Perspective,
        _ => Mode::ScaleRotate,
    }
}

impl SuePaint {
    /// The layers a transform changes: the current layer, or the raster
    /// layers of the current folder, and those of the layers picked with
    /// it (Ctrl+click in the Layer palette). A layer that cannot be drawn
    /// on (locked, hidden, text) is left as it is. Vector paths need
    /// their own session, so never silently omit them from a group.
    fn transform_targets(&self, cx: &AppletContext<'_>) -> Result<Vec<doc::LayerInfo>, String> {
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            return Err(tr!("pick-layer-draw-first"));
        };
        let current = self.layer_info(arena).ok_or(tr!("pick-layer-draw-first"))?;
        let mut ids = vec![current.id];
        if let Some(doc) = self.doc() {
            for id in &doc.picked {
                if !ids.contains(id) {
                    ids.push(*id);
                }
            }
        }
        let mut wanted = Vec::new();
        for id in ids {
            if doc::is_folder(arena, id) {
                wanted.extend(doc::members(arena, picture, id));
            } else {
                wanted.push(id);
            }
        }
        if wanted.len() == 1 && wanted[0] == current.id {
            // One layer: say why it cannot be, as a stroke would.
            return self.drawable(arena).map(|info| vec![info]);
        }
        if wanted.iter().any(|&id| crate::vector::is_vector(arena, id)) {
            return Err(tr!("transform-vector-single"));
        }
        let layers = doc::layers(arena, picture);
        let found: Vec<doc::LayerInfo> = layers
            .into_iter()
            .filter(|info| wanted.contains(&info.id))
            .filter(|info| {
                info.kind == sue_model::picture::LayerKind::Raster
                    && !info.locked
                    && info.style.visible
                    && !crate::vector::is_vector(arena, info.id)
                    && doc::raster(arena, info.id)
                        .is_some_and(|raster| raster.format() == sue_core::PixelFormat::Rgba8)
            })
            .collect();
        if found.is_empty() {
            return Err(tr!("nothing-to-transform-here"));
        }
        // The current layer first, the rest in stacking order.
        let mut ordered: Vec<doc::LayerInfo> = Vec::with_capacity(found.len());
        let (first, others): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|info| info.id == current.id);
        ordered.extend(first);
        ordered.extend(others);
        Ok(ordered)
    }

    /// Starts a transform in `mode`, or Mesh Transformation with `mesh`.
    pub(crate) fn start_transform_in(
        &mut self,
        cx: &mut AppletContext<'_>,
        mode: Mode,
        mesh: bool,
    ) {
        if self.transform.is_some() || self.warp.is_some() {
            return;
        }
        let targets = match self.transform_targets(cx) {
            Ok(targets) => targets,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let mut vector = None;
        let selection = self.doc().and_then(|doc| doc.selection.as_ref());
        let mut parts = Vec::new();
        for info in targets {
            if crate::vector::is_vector(&cx.world.arena, info.id) {
                if mesh {
                    cx.fail(tr!("transform-vector-mesh"));
                    return;
                }
                match vector::Editing::begin(self, &cx.world.arena, &info) {
                    Ok(edit) => {
                        if edit.by_selection {
                            cx.notify(tr!("transform-vector-selection"));
                        }
                        vector = Some(Box::new(edit));
                    }
                    Err(why) => {
                        cx.fail(why);
                        return;
                    }
                }
                continue;
            }
            let Some(before) = doc::held(&cx.world.arena, info.id) else {
                continue;
            };
            let size = [before.width(), before.height()];
            let shifted = selection.map(|selection| selection.shifted(info.style.offset));
            let (width, height, shifted) = (size[0], size[1], shifted.as_ref());
            // Opacity too faint for 8 bits is part of a deep piece, so its
            // rectangle can be larger: the preview is cut the same way.
            let lifted = if before.is_deep() {
                before
                    .samples16()
                    .and_then(|samples| transform::lift(&samples, width, height, shifted))
                    .map(|(rect, piece, rest)| {
                        let rounded = |samples: &[u16]| samples.iter().map(|v| v.byte()).collect();
                        (rect, rounded(&piece), rounded(&rest), Some((rest, piece)))
                    })
            } else {
                before
                    .bytes()
                    .and_then(|bytes| transform::lift(bytes, width, height, shifted))
                    .map(|(rect, piece, rest)| (rect, piece, rest, None))
            };
            let Some((rect, piece, rest, deep)) = lifted else {
                continue;
            };
            parts.push(Part {
                layer: info.id,
                size,
                before,
                rest,
                piece,
                deep,
                rect,
                offset: info.style.offset,
            });
        }
        if parts.is_empty() && vector.is_none() {
            cx.notify(tr!("nothing-to-transform-here"));
            return;
        }
        let mut rect = vector
            .as_ref()
            .map_or([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |edit| edit.rect());
        for part in &parts {
            let [x0, y0, x1, y1] = part.picture_rect();
            rect = [
                rect[0].min(x0),
                rect[1].min(y0),
                rect[2].max(x1),
                rect[3].max(y1),
            ];
        }
        let [columns, rows] = self.transform_prefs.mesh;
        let mut session = TransformSession {
            parts,
            selected: selection.is_some() && vector.is_none(),
            vector,
            rect,
            mode,
            free: mode.frees_corners(),
            center: [0.0; 2],
            scale: [1.0, 1.0],
            angle: 0.0,
            corners: [[0.0; 2]; 4],
            pivot: self.transform_prefs.pivot,
            pivot_at: [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
            mesh: mesh.then(|| Lattice::over(rect, columns, rows)),
            shown: None,
            asked: None,
            bare: None,
            ghost: None,
        };
        if session.pivot == Pivot::Free {
            session.pivot = Pivot::Middle;
        }
        session.reset();
        // Every way of sampling shows an untouched box as it was.
        let interpolation = self.transform_prefs.interpolation;
        session.shown = Some((session.quad(), session.points(), false, interpolation));
        self.transform = Some(session);
    }

    /// Shows the layers with the pieces where the box puts them. While a
    /// handle is dragged the layers show only what stays of them, once,
    /// and the pieces are a ghost (see [`Self::transform_ghost`]); let
    /// go, the pieces are laid in for real. Only the pixels a piece
    /// covered or covers are redone, and only they are composited again.
    pub(crate) fn transform_preview(&mut self, cx: &mut AppletContext<'_>) {
        let keep = self.transform_prefs.keep_original;
        let interpolation = self.transform_prefs.interpolation;
        let dragging = matches!(
            self.gesture,
            Some(Gesture::Transform { handle, .. }) if handle != Handle::Pivot
        );
        let Some(session) = self.transform.as_mut() else {
            return;
        };
        if session.vector.is_some() {
            if session.preview_lines(cx, dragging, keep)
                && let Some(doc) = self.docs.get_mut(self.active)
            {
                doc.compositor
                    .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
            }
            return;
        }
        // An off-edge transformation cannot be shown by writing into
        // the old buffer. Keep the textured mesh visible until Apply.
        let dragging = dragging || session.exceeds_layer();
        let target = (!dragging).then(|| (session.quad(), session.points(), keep, interpolation));
        if dragging && session.bare == Some(keep) {
            return;
        }
        if target.is_some() && session.bare.is_none() && session.shown == target {
            return;
        }
        // What changed, in picture pixels.
        let mut dirty: Option<[i64; 4]> = None;
        for index in 0..session.parts.len() {
            let part = &session.parts[index];
            let Some(bytes) = doc::raster_mut(&mut cx.world.arena, part.layer)
                .and_then(RasterTile2D::bytes_mut)
                .filter(|bytes| bytes.len() == part.rest.len())
            else {
                continue;
            };
            if let Some([x0, y0, x1, y1]) = session.show(index, target.as_ref(), keep, bytes) {
                let [ox, oy] = part.offset;
                let rect = [
                    i64::from(x0) + ox,
                    i64::from(y0) + oy,
                    i64::from(x1) + ox,
                    i64::from(y1) + oy,
                ];
                dirty = Some(dirty.map_or(rect, |d| {
                    [
                        d[0].min(rect[0]),
                        d[1].min(rect[1]),
                        d[2].max(rect[2]),
                        d[3].max(rect[3]),
                    ]
                }));
            }
        }
        session.bare = dragging.then_some(keep);
        session.shown = target;
        if let Some(dirty) = dirty
            && let Some(doc) = self.docs.get_mut(self.active)
        {
            let rect = dirty.map(|value| value.clamp(0, i64::from(u32::MAX)) as u32);
            if rect[0] < rect[2] && rect[1] < rect[3] {
                doc.compositor.refresh(&cx.world.arena, rect);
            }
        }
    }

    /// The ghost of the pieces while the box is dragged: each piece's
    /// texture (made once, at the detail the zoom shows) drawn through
    /// the box, or through the lattice, as a mesh. It is drawn over the
    /// canvas, so a layer above the transformed ones is covered by it
    /// until the handle is let go.
    fn transform_ghost(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        to_screen: &dyn Fn([f32; 2]) -> Pos2,
    ) {
        let nearest = self.transform_prefs.interpolation == transform::Interpolation::Nearest;
        let Some(session) = self.transform.as_mut() else {
            return;
        };
        if session.bare.is_none() {
            return;
        }
        if session.vector.is_some() {
            session.line_ghost(ui, painter, to_screen);
            return;
        }
        let lod = session.ghost_lod(ui.ctx(), to_screen);
        session.refresh_ghost(ui.ctx(), lod, nearest);
        let Some(ghost) = &session.ghost else {
            return;
        };
        let box_quad = session.quad();
        for (index, (texture, inner)) in ghost.textures.iter().enumerate().take(session.parts.len())
        {
            let mesh = session.ghost_mesh(index, texture.id(), *inner, &box_quad, to_screen);
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    /// Ends the transform: keeps it as one undo step for every layer it
    /// changed (the selection moves with it), or puts the layers back.
    pub(crate) fn finish_transform(&mut self, cx: &mut AppletContext<'_>, keep: bool) {
        let Some(session) = self.transform.take() else {
            return;
        };
        self.gesture = None;
        if session.vector.is_some() {
            self.finish_lines_transform(cx, session, keep);
            return;
        }
        let keep_original = self.transform_prefs.keep_original;
        let interpolation = self.transform_prefs.interpolation;
        let label = if session.mesh.is_some() {
            tr!("mesh-transformation")
        } else {
            self.transform_label(session.free)
        };
        let quad = session.quad();
        let frames = (0..session.parts.len())
            .map(|i| session.destination(i, &quad))
            .collect::<Result<Vec<_>, _>>();
        if keep && frames.is_err() {
            cx.fail(tr!("transform-limit"));
        }
        if !keep || frames.is_err() {
            for part in &session.parts {
                if let Some(raster) = doc::raster_mut(&mut cx.world.arena, part.layer) {
                    *raster = part.before.clone();
                }
            }
            if let Some(doc) = self.docs.get_mut(self.active) {
                doc.compositor
                    .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
            }
            return;
        }
        let Ok(frames) = frames else { return };
        crate::launchers::one_step(cx, label.clone(), |cx| {
            for (index, frame) in frames.into_iter().enumerate() {
                // Past the layer's edges (the canvas's, for most layers):
                // the layer grows to keep all of it, as Clip Studio Paint
                // keeps what is moved off the canvas, so moving it back
                // brings it back.
                if session.commit_extended(cx, index, frame, (keep_original, interpolation), &label)
                {
                    continue;
                }
                let part = &session.parts[index];
                let Some(after) = session.rendered(index, keep_original, interpolation) else {
                    continue;
                };
                if let Some(raster) = doc::raster_mut(&mut cx.world.arena, part.layer) {
                    *raster = after.clone();
                }
                if let Some(patch) = crate::depth::patch(&part.before, &after) {
                    cx.record(ArenaEdit(sue_core::txn::RasterEdit::new(
                        part.layer,
                        label.clone(),
                        vec![patch],
                    )));
                }
            }
        });
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
        if session.selected
            && session.mesh.is_none()
            && let Some(doc) = self.doc_mut()
            && let Some(old) = doc.selection.as_ref()
        {
            let [width, height] = old.size();
            let mut moved = crate::select::Selection::new(width, height);
            moved.polygon(&quad, crate::select::Op::Replace);
            doc.set_selection(Some(moved));
        }
    }

    /// What a press at `pos` (on screen) on the transform under way
    /// grabs: the rotation centre, a lattice point, a handle, the inside
    /// or the outside. `None` while nothing is transformed.
    pub(crate) fn transform_handle_at(
        &self,
        pos: Pos2,
        view: View,
        viewport: Rect,
        size: [u32; 2],
    ) -> Option<Handle> {
        let session = self.transform.as_ref()?;
        let reach = self.grab_reach;
        let quad = session.quad();
        let screen = |p: [f32; 2]| view.to_screen(viewport, size, pos2(p[0], p[1]));
        // A handle grabs within reach, and only when the press is nearer
        // it than the box's middle: a box smaller than the reach on screen
        // still moves from its middle.
        let middle = screen(transform::middle(&quad));
        let near = |p: [f32; 2]| {
            let away = screen(p).distance(pos);
            away <= reach && away < middle.distance(pos)
        };
        let p = view.to_picture(viewport, size, pos);
        let at = [p.x, p.y];
        let pivot = session.pivot_point();
        let handle = if let Some(mesh) = &session.mesh {
            // The middle of an odd lattice is a real handle. Pick the
            // closest point when several are within a finger's reach.
            mesh.to
                .iter()
                .enumerate()
                .map(|(index, point)| (index, screen(*point).distance(pos)))
                .filter(|(_, distance)| *distance <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(Handle::Move, |(index, _)| Handle::Point(index))
        } else if matches!(session.mode, Mode::ScaleRotate | Mode::Rotate | Mode::Free)
            && stalk_of(&quad.map(screen), crate::canvas::marks::STALK)
                .1
                .distance(pos)
                <= reach.min(crate::canvas::marks::STALK * 0.6)
        {
            Handle::Rotate
        } else if session.mode != Mode::Rotate && (0..4).any(|corner| near(quad[corner])) {
            Handle::Corner((0..4).find(|&corner| near(quad[corner])).unwrap_or(0))
        } else if screen(pivot).distance(pos) <= reach / 2.0 && !session.mode.frees_corners() {
            if session.middle_moves_ink(&quad.map(screen), reach) {
                Handle::Move
            } else {
                Handle::Pivot
            }
        } else if let Some(edge) = (0..4).find(|&edge| {
            let (a, b) = (quad[edge], quad[(edge + 1) % 4]);
            session.mode != Mode::Rotate && near([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
        }) {
            Handle::Edge(edge)
        } else if (crate::manga::signed_distance(&quad, at) <= 0.0 && session.mode != Mode::Rotate)
            || (session.mode.frees_corners() && session.mode != Mode::Free)
        {
            Handle::Move
        } else {
            Handle::Rotate
        };
        Some(handle)
    }

    /// A press while transforming: grabs the rotation centre, a lattice
    /// point, a handle, the inside or the outside.
    pub(crate) fn transform_press(
        &mut self,
        pos: Pos2,
        view: View,
        viewport: Rect,
        size: [u32; 2],
    ) {
        let Some(handle) = self.transform_handle_at(pos, view, viewport, size) else {
            return;
        };
        let Some(session) = self.transform.as_ref() else {
            return;
        };
        let quad = session.quad();
        let p = view.to_picture(viewport, size, pos);
        let at = [p.x, p.y];
        let pivot = session.pivot_point();
        let grab = match handle {
            Handle::Pivot => pivot,
            Handle::Point(index) => session.mesh.as_ref().map_or(at, |mesh| mesh.to[index]),
            _ => pivot,
        };
        self.gesture = Some(Gesture::Transform {
            handle,
            free: session.free,
            pivot: session.pivot,
            pivot_at: session.pivot_at,
            start: at,
            quad,
            center: session.center,
            scale: session.scale,
            angle: session.angle,
            grab,
            points: session.points().unwrap_or_default(),
        });
    }

    /// A drag while transforming, to `p` in picture pixels.
    pub(crate) fn transform_drag(&mut self, p: [f32; 2], modifiers: Modifiers) {
        let Some(Gesture::Transform {
            handle,
            start,
            quad,
            center,
            scale,
            angle,
            grab,
            ref points,
            ..
        }) = self.gesture
        else {
            return;
        };
        let points = points.clone();
        let keep_aspect = self.transform_prefs.keep_aspect;
        let Some(session) = self.transform.as_mut() else {
            return;
        };
        let [w, h] = session.box_size();
        let delta = [p[0] - start[0], p[1] - start[1]];
        let step = if modifiers.shift {
            15_f32.to_radians()
        } else {
            0.0
        };
        match handle {
            Handle::Pivot => {
                session.pivot = Pivot::Free;
                session.pivot_at = [grab[0] + delta[0], grab[1] + delta[1]];
                return;
            }
            Handle::Point(index) => {
                if let Some(mesh) = session.mesh.as_mut()
                    && let Some(point) = mesh.to.get_mut(index)
                {
                    *point = [grab[0] + delta[0], grab[1] + delta[1]];
                }
                return;
            }
            Handle::Move if session.mesh.is_some() => {
                if let Some(mesh) = session.mesh.as_mut() {
                    for (point, was) in mesh.to.iter_mut().zip(&points) {
                        *point = [was[0] + delta[0], was[1] + delta[1]];
                    }
                }
                return;
            }
            Handle::Rotate => {
                let by = transform::drag_angle(grab, start, p, step);
                session.turn_about(grab, by, center, angle, quad);
                return;
            }
            _ => {}
        }
        // Ctrl on a corner distorts, whatever the mode.
        if let Handle::Corner(i) = handle
            && modifiers.command
            && !session.free
        {
            session.free = true;
            session.corners = quad;
            session.corners[i] = p;
            return;
        }
        if session.free {
            let mut corners = quad;
            match handle {
                Handle::Corner(i) if modifiers.command => corners[i] = p,
                Handle::Corner(i) => {
                    let pivot = transform::middle(&quad);
                    corners =
                        transform::drag_corner(&quad, session.mode, i, p, pivot, modifiers.shift);
                }
                Handle::Edge(i) => {
                    for corner in [i, (i + 1) % 4] {
                        corners[corner] = [quad[corner][0] + delta[0], quad[corner][1] + delta[1]];
                    }
                }
                _ => corners = quad.map(|[x, y]| [x + delta[0], y + delta[1]]),
            }
            session.corners = corners;
            // A dragged rotation centre goes along when the box moves
            // whole (after Ctrl on a corner freed it), as it does before.
            if session.pivot == Pivot::Free && handle == Handle::Move {
                session.pivot_at = [grab[0] + delta[0], grab[1] + delta[1]];
            }
            return;
        }
        match handle {
            Handle::Move => {
                session.center = [center[0] + delta[0], center[1] + delta[1]];
                if session.pivot == Pivot::Free {
                    session.pivot_at = [grab[0] + delta[0], grab[1] + delta[1]];
                }
            }
            Handle::Corner(i) if session.mode == Mode::Rotate => {
                let by = transform::drag_angle(grab, quad[i], p, step);
                session.turn_about(grab, by, center, angle, quad);
            }
            Handle::Corner(i) => {
                let fixed = quad[(i + 2) % 4];
                let local = turn([p[0] - fixed[0], p[1] - fixed[1]], -angle);
                let (mut sx, mut sy) = (local[0].abs() / w.max(1.0), local[1].abs() / h.max(1.0));
                // Keep aspect ratio, unless Shift says otherwise (or
                // Shift keeps it when the setting is off).
                if keep_aspect != modifiers.shift {
                    let both = sx.max(sy);
                    (sx, sy) = (both, both);
                }
                let half = [
                    local[0].signum() * w * sx / 2.0,
                    local[1].signum() * h * sy / 2.0,
                ];
                let shift = turn(half, angle);
                session.scale = [sx.max(0.01), sy.max(0.01)];
                session.center = [fixed[0] + shift[0], fixed[1] + shift[1]];
            }
            Handle::Edge(i) => {
                let (a, b) = (quad[(i + 2) % 4], quad[(i + 3) % 4]);
                let fixed = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let local = turn([p[0] - fixed[0], p[1] - fixed[1]], -angle);
                let mut next = scale;
                let half = if i % 2 == 0 {
                    next[1] = (local[1].abs() / h.max(1.0)).max(0.01);
                    [0.0, local[1].signum() * h * next[1] / 2.0]
                } else {
                    next[0] = (local[0].abs() / w.max(1.0)).max(0.01);
                    [local[0].signum() * w * next[0] / 2.0, 0.0]
                };
                let shift = turn(half, angle);
                session.scale = next;
                session.center = [fixed[0] + shift[0], fixed[1] + shift[1]];
            }
            Handle::Rotate | Handle::Pivot | Handle::Point(_) => {}
        }
    }

    /// The box, its handles, the rotation centre or the lattice, and the
    /// bar (the Transform's settings, Reset, Cancel, OK; Enter keeps, Esc
    /// puts the layers back), and the Transform launcher under the box.
    pub(crate) fn transform_ui(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let Some(session) = self.transform.as_ref() else {
            return;
        };
        let screen = |p: [f32; 2]| view.to_screen(viewport, size, pos2(p[0], p[1]));
        let painter = ui.painter().with_clip_rect(viewport);
        let ghosting = session.bare.is_some();
        self.transform_ghost(ui, &painter, &screen);
        let Some(session) = self.transform.as_ref() else {
            return;
        };
        let quad = session.quad();
        let corners: Vec<Pos2> = quad.iter().map(|p| screen(*p)).collect();
        // The handle dragged, or else the one under the pointer.
        let held = match (&self.gesture, self.hovered) {
            (Some(Gesture::Transform { handle, .. }), _) => Some(*handle),
            (None, Some(Hovered::Transform(handle))) => Some(handle),
            _ => None,
        };
        if let Some(mesh) = &session.mesh {
            let at = |column: usize, row: usize| screen(mesh.to[row * mesh.columns + column]);
            for row in 0..mesh.rows {
                let line: Vec<Pos2> = (0..mesh.columns).map(|column| at(column, row)).collect();
                crate::canvas::marks::guide(&painter, line, false, theme);
            }
            for column in 0..mesh.columns {
                let line: Vec<Pos2> = (0..mesh.rows).map(|row| at(column, row)).collect();
                crate::canvas::marks::guide(&painter, line, false, theme);
            }
            for (index, point) in mesh.to.iter().enumerate() {
                crate::launchers::note_mark(
                    ui.ctx(),
                    &format!("transform.point.{index}"),
                    screen(*point),
                );
                crate::canvas::marks::dot(
                    &painter,
                    screen(*point),
                    held == Some(Handle::Point(index)),
                    theme,
                );
            }
        } else {
            crate::canvas::marks::guide(&painter, corners.clone(), true, theme);
            if matches!(session.mode, Mode::ScaleRotate | Mode::Rotate | Mode::Free) {
                let (from, at) = stalk_of(&quad.map(screen), crate::canvas::marks::STALK);
                if viewport.contains(at) {
                    crate::canvas::marks::stalk(
                        &painter,
                        from,
                        at,
                        held == Some(Handle::Rotate),
                        theme,
                    );
                    crate::launchers::note_mark(ui.ctx(), "transform.rotate", at);
                }
            }
            let rotate_only = session.mode == Mode::Rotate;
            for (index, at) in corners.iter().enumerate() {
                if !rotate_only {
                    crate::canvas::marks::handle(
                        &painter,
                        *at,
                        held == Some(Handle::Corner(index)),
                        theme,
                    );
                }
            }
            if !rotate_only {
                for edge in 0..4 {
                    let (a, b) = (corners[edge], corners[(edge + 1) % 4]);
                    crate::canvas::marks::handle(
                        &painter,
                        pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
                        held == Some(Handle::Edge(edge)),
                        theme,
                    );
                }
            }
            if !session.mode.frees_corners() && !session.middle_moves_ink(&corners, self.grab_reach)
            {
                crate::canvas::marks::pivot(
                    &painter,
                    screen(session.pivot_point()),
                    held == Some(Handle::Pivot),
                    theme,
                );
            }
        }
        for (corner, at) in corners.iter().enumerate() {
            crate::launchers::note_mark(ui.ctx(), &format!("transform.corner.{corner}"), *at);
        }
        if !session.middle_moves_ink(&corners, self.grab_reach) {
            crate::launchers::note_mark(ui.ctx(), "transform.pivot", screen(session.pivot_point()));
        }
        let modal = self.touch_popup() || self.sheet.is_some();
        let bar_room = if sue_wm::widgets::is_touch(ui.ctx()) {
            viewport
        } else {
            let mut grips = corners.clone();
            if let Some(mesh) = &session.mesh {
                grips.extend(mesh.to.iter().map(|point| screen(*point)));
            } else {
                for edge in 0..4 {
                    grips.push(corners[edge].lerp(corners[(edge + 1) % 4], 0.5));
                }
                grips.push(stalk_of(&quad.map(screen), crate::canvas::marks::STALK).1);
                grips.push(screen(session.pivot_point()));
            }
            let prior = ui
                .ctx()
                .memory(|m| m.area_rect(Id::unique("sue-paint-transform-bar")));
            let height = prior.map_or(68.0, |rect| rect.height()) + 2.0 * theme.space(Space::P4);
            let mut room = viewport;
            if self.transform_launcher && room.height() >= 340.0 && room.width() >= 340.0 {
                room.max.y -= 44.0;
            }
            clear_bar_room(room, &grips, height, self.grab_reach)
        };
        let action = self.transform_bar(ui, bar_room, compact::needed(ui, viewport), cx, theme);
        // The Transform launcher, under the box.
        let mut action = action;
        if self.transform_launcher
            && !sue_wm::widgets::is_touch(ui.ctx())
            && self.gesture.is_none()
            && viewport.height() >= 340.
            && viewport.width() >= 340.
        {
            let slots = [
                Button::own("transform.reset", Icon::Reset, tr!("reset")),
                Button::own(
                    "transform.flip_h",
                    Icon::FlipHorizontal,
                    tr!("flip-horizontal"),
                ),
                Button::own("transform.flip_v", Icon::FlipVertical, tr!("flip-vertical")),
                Button::own(
                    "transform.left",
                    Icon::RotateLeft,
                    tr!("rotate-90-degrees-left"),
                ),
                Button::own(
                    "transform.right",
                    Icon::RotateRight,
                    tr!("rotate-90-degrees-right"),
                ),
                Button::own("transform.cancel", Icon::Cancel, tr!("cancel")),
                Button::own("transform.ok", Icon::Confirm, tr!("ok")),
            ]
            .map(Slot::Button);
            // A lattice is not flipped or turned whole: Reset, Cancel, OK.
            let slots: Vec<Slot> = if self
                .transform
                .as_ref()
                .is_some_and(|session| session.mesh.is_some())
            {
                [&slots[0], &slots[5], &slots[6]]
                    .into_iter()
                    .cloned()
                    .collect()
            } else {
                slots.to_vec()
            };
            let (clicked, _) = crate::launchers::bar(ui, viewport, &corners, &slots, theme);
            if let Some(session) = self.transform.as_mut() {
                match clicked.as_deref() {
                    Some("launcher.transform.reset") => action = Some(BarAction::Reset),
                    Some("launcher.transform.flip_h") => session.flip(true),
                    Some("launcher.transform.flip_v") => session.flip(false),
                    Some("launcher.transform.left") => session.quarter_turn(false),
                    Some("launcher.transform.right") => session.quarter_turn(true),
                    Some("launcher.transform.cancel") => action = Some(BarAction::Cancel),
                    Some(_) => action = Some(BarAction::Ok),
                    None => {}
                }
            }
        }
        let (enter, escape) = ui.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::Escape),
            )
        });
        let typing = modal || ui.ctx().text_edit_focused();
        if enter && !typing {
            action = Some(BarAction::Ok);
        } else if escape && !typing {
            action = Some(BarAction::Cancel);
        }
        // OK or Cancel pressed in Tool Property.
        match self
            .transform
            .as_mut()
            .and_then(|session| session.asked.take())
        {
            Some(true) => action = Some(BarAction::Ok),
            Some(false) => action = Some(BarAction::Cancel),
            None => {}
        }
        match action {
            Some(BarAction::Reset) => {
                if let Some(session) = self.transform.as_mut() {
                    session.reset();
                }
                self.transform_preview(cx);
            }
            Some(BarAction::Cancel) => self.finish_transform(cx, false),
            Some(BarAction::Ok) => self.finish_transform(cx, true),
            None => self.transform_preview(cx),
        }
        // The handle was released this frame: one more frame draws the
        // real pixels where the ghost was.
        let still_ghosting = matches!(&self.transform, Some(session) if session.bare.is_some());
        if ghosting && !still_ghosting {
            let ctx = ui.ctx();
            ctx.request_repaint();
        }
    }

    /// The bar over the canvas while transforming: the Transform's Tool
    /// Property (mode, rotation centre, Keep aspect ratio, Keep original
    /// image, scale, angle and position; for Mesh Transformation its
    /// points across and down) and Reset, Cancel and OK.
    #[expect(clippy::too_many_lines, reason = "one control after another")]
    fn transform_bar(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        compact_bar: bool,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Option<BarAction> {
        let Self {
            transform,
            transform_prefs: prefs,
            ..
        } = self;
        let session = transform.as_mut()?;
        let mut action = None;
        let gap = theme.space(Space::P4);
        // Wide enough for "-2000.0 %", no wider.
        let field_width = sue_wm::ui::Density::Compact.number_box();
        let frame = egui::Frame::new()
            .fill(theme.surface(2))
            .stroke(theme.hairline())
            .corner_radius(theme.corner(Radius::Lg))
            .shadow(theme.elevation(Elevation::Raised))
            .inner_margin(egui::Margin::same(theme.space(Space::P4).round() as i8));
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let small = touch || compact_bar;
        let band = if touch {
            let band = self
                .touch
                .actions
                .as_mut()
                .filter(|b| b.is(crate::launchers::touch::Kind::Transform))?;
            action = compact::docked(ui, theme, band, compact::Editing::Box(session, prefs))
                .and_then(|op| match op {
                    compact::Action::Reset => Some(BarAction::Reset),
                    compact::Action::Apply => Some(BarAction::Ok),
                    compact::Action::Cancel => Some(BarAction::Cancel),
                    compact::Action::Delete => None,
                });
            if !band.details {
                return action;
            }
            Some(band)
        } else {
            None
        };
        let sheet_action = compact::host(
            ui,
            viewport,
            theme,
            Id::unique("sue-paint-transform-bar"),
            frame,
            band,
            |ui| {
                if !touch {
                    ui.set_max_width((viewport.width() - theme.space(Space::P32)).max(90.));
                }
                if small && !touch {
                    let (pressed, expanded) =
                        compact::row(ui, viewport, theme, compact::Editing::Box(session, prefs));
                    action = pressed.and_then(|op| match op {
                        compact::Action::Reset => Some(BarAction::Reset),
                        compact::Action::Apply => Some(BarAction::Ok),
                        compact::Action::Cancel => Some(BarAction::Cancel),
                        compact::Action::Delete => None,
                    });
                    if !expanded {
                        return;
                    }
                }
                let mut fields = |ui: &mut Ui| {
                    if touch {
                        touch::details(ui, theme, session, prefs);
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(gap);
                        if let Some(mesh) = &session.mesh {
                            ui.label(
                                egui::RichText::new(tr!("mesh-transformation"))
                                    .font(theme.text_font(sue_wm::ui::TextRole::Body))
                                    .color(theme.text),
                            );
                            let (mut columns, mut rows) = (mesh.columns as f64, mesh.rows as f64);
                            let across = tr!("mesh-points-across");
                            let down = tr!("mesh-points-down");
                            compact::reserve(ui, theme, &tr!("mesh-across"), field_width + 10.);
                            caption(ui, &tr!("mesh-across"), theme);
                            let a = sue_wm::ui::number_field("sue-paint-mesh-across", &mut columns)
                                .range(2.0..=Lattice::MOST as f64)
                                .width(field_width)
                                .label(&across)
                                .show(ui, theme);
                            sue_wm::ui::tooltip(a.clone(), &Tip::new(&across), theme);
                            compact::reserve(ui, theme, &tr!("mesh-down"), field_width + 10.);
                            caption(ui, &tr!("mesh-down"), theme);
                            let d = sue_wm::ui::number_field("sue-paint-mesh-down", &mut rows)
                                .range(2.0..=Lattice::MOST as f64)
                                .width(field_width)
                                .label(&down)
                                .show(ui, theme);
                            sue_wm::ui::tooltip(d.clone(), &Tip::new(&down), theme);
                            let wanted = [columns as usize, rows as usize];
                            if wanted != [mesh.columns, mesh.rows] {
                                prefs.mesh = wanted;
                                session.mesh =
                                    Some(Lattice::over(session.rect, wanted[0], wanted[1]));
                            }
                        } else {
                            if !small {
                                compact::choose_mode(ui, theme, session, None);
                            }
                            if !session.mode.frees_corners() {
                                let pivots: Vec<String> =
                                    Pivot::LIST.iter().map(|pivot| pivot.label()).collect();
                                let mut at = Pivot::LIST
                                    .iter()
                                    .position(|pivot| {
                                        *pivot == session.pivot
                                            || (session.pivot == Pivot::Point(1, 1)
                                                && *pivot == Pivot::Middle)
                                    })
                                    .unwrap_or(4);
                                let centre = tr!("center-of-rotation");
                                compact::reserve(ui, theme, &centre, 150.);
                                caption(ui, &centre, theme);
                                let moved = sue_wm::ui::dropdown(
                                    "sue-paint-transform-pivot",
                                    &mut at,
                                    &pivots,
                                )
                                .label(&centre)
                                .show(ui, theme);
                                if moved.changed() {
                                    let point = session.pivot_point();
                                    session.pivot = Pivot::LIST[at];
                                    if session.pivot == Pivot::Free {
                                        session.pivot_at = point;
                                    } else {
                                        prefs.pivot = session.pivot;
                                    }
                                }
                                sue_wm::ui::tooltip(
                                    moved,
                                    &Tip::new(&centre).help(&tr!("center-of-rotation-help")),
                                    theme,
                                );
                            }
                            if !session.free {
                                let mut width = f64::from(session.scale[0] * 100.0);
                                let mut height = f64::from(session.scale[1] * 100.0);
                                let mut degrees = f64::from(session.angle.to_degrees());
                                let mut x = f64::from(session.center[0]);
                                let mut y = f64::from(session.center[1]);
                                let names = [
                                    tr!("width-2"),
                                    tr!("height-2"),
                                    tr!("angle"),
                                    tr!("position-x"),
                                    tr!("position-y"),
                                ];
                                let degree = tr!("deg");
                                let mut typed = false;
                                for (index, (value, (suffix, range))) in
                                    [&mut width, &mut height, &mut degrees, &mut x, &mut y]
                                        .into_iter()
                                        .zip([
                                            (" %", -2000.0..=2000.0),
                                            (" %", -2000.0..=2000.0),
                                            (degree.as_str(), -360.0..=360.0),
                                            (" px", -100_000.0..=100_000.0),
                                            (" px", -100_000.0..=100_000.0),
                                        ])
                                        .enumerate()
                                {
                                    // The angle has a small dial between
                                    // its caption and its field; the three
                                    // go to the next row together.
                                    let side = (sue_wm::ui::Density::of(ui).row() - 4.0).max(12.0);
                                    if index == 2 {
                                        let words = ui
                                            .painter()
                                            .layout_no_wrap(
                                                names[index].clone(),
                                                theme.text_font(sue_wm::ui::TextRole::Caption),
                                                theme.text_muted(),
                                            )
                                            .size()
                                            .x;
                                        if ui.available_size_before_wrap().x
                                            < words + side + field_width + 2.0 * gap
                                        {
                                            ui.end_row();
                                        }
                                    }
                                    if index == 2 {
                                        // One line, so the dial stays beside it.
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&names[index])
                                                    .font(
                                                        theme.text_font(
                                                            sue_wm::ui::TextRole::Caption,
                                                        ),
                                                    )
                                                    .color(theme.text_muted()),
                                            )
                                            .extend(),
                                        );
                                    } else {
                                        compact::reserve(
                                            ui,
                                            theme,
                                            &names[index],
                                            field_width + 10.,
                                        );
                                        caption(ui, &names[index], theme);
                                    }
                                    if index == 2 {
                                        let place = ui
                                            .allocate_exact_size(
                                                egui::vec2(side, side),
                                                egui::Sense::hover(),
                                            )
                                            .0;
                                        typed |= sue_wm::ui::angle_dial(
                                            "sue-paint-transform-bar-dial",
                                            value,
                                        )
                                        .id(Id::unique("sue-paint-transform-bar-dial"))
                                        .range(range.clone())
                                        .label(&names[index])
                                        .show_at(ui, place, theme)
                                        .response
                                        .changed();
                                    }
                                    let field = sue_wm::ui::number_field(
                                        ("sue-paint-transform-number", index),
                                        value,
                                    )
                                    .range(range)
                                    .width(field_width)
                                    .decimals(usize::from(index == 2))
                                    .suffix(suffix)
                                    .label(&names[index])
                                    .show(ui, theme);
                                    typed |= field.changed();
                                    sue_wm::ui::tooltip(field, &Tip::new(&names[index]), theme);
                                }
                                if typed {
                                    session.scale =
                                        [(width / 100.0) as f32, (height / 100.0) as f32];
                                    session.angle = (degrees as f32).to_radians();
                                    session.center = [x as f32, y as f32];
                                }
                                let aspect = tr!("keep-aspect-ratio");
                                compact::reserve(ui, theme, &aspect, 56.);
                                let flip = sue_wm::ui::switch(
                                    "sue-paint-transform-aspect",
                                    &aspect,
                                    prefs.keep_aspect,
                                )
                                .show(ui, theme);
                                if flip.clicked() {
                                    prefs.keep_aspect = !prefs.keep_aspect;
                                }
                                sue_wm::ui::tooltip(
                                    flip,
                                    &Tip::new(&aspect).shortcut("Shift"),
                                    theme,
                                );
                            }
                        }
                        let original = tr!("keep-original-image");
                        compact::reserve(ui, theme, &original, 56.);
                        let flip = sue_wm::ui::switch(
                            "sue-paint-transform-original",
                            &original,
                            prefs.keep_original,
                        )
                        .show(ui, theme);
                        if flip.clicked() {
                            prefs.keep_original = !prefs.keep_original;
                        }
                        sue_wm::ui::tooltip(flip, &Tip::new(&original), theme);
                        compact::line_width(ui, theme, session);
                        if small {
                            return;
                        }
                        let reset = tr!("reset");
                        let pressed = sue_wm::ui::button("sue-paint-transform-reset", &reset)
                            .icon(Icon::Reset)
                            .show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Reset);
                        }
                        sue_wm::ui::tooltip(pressed, &Tip::new(&reset), theme);
                        let cancel = tr!("cancel");
                        let pressed = sue_wm::ui::button("sue-paint-transform-cancel", &cancel)
                            .show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Cancel);
                        }
                        sue_wm::ui::tooltip(pressed, &Tip::new(&cancel).shortcut("Esc"), theme);
                        let ok = tr!("ok");
                        let pressed = sue_wm::ui::button("sue-paint-transform-ok", &ok)
                            .primary()
                            .show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Ok);
                        }
                        sue_wm::ui::tooltip(pressed, &Tip::new(&ok).shortcut("Enter"), theme);
                    });
                };
                if small && !touch {
                    compact::details(ui, viewport, theme, fields);
                } else {
                    fields(ui);
                }
            },
        );
        let _ = cx;
        match sheet_action {
            Some(compact::Action::Apply) => Some(BarAction::Ok),
            Some(compact::Action::Cancel) => Some(BarAction::Cancel),
            _ => action,
        }
    }
}

/// What people read for an interpolation method.
pub(crate) fn interpolation_label(choice: transform::Interpolation) -> String {
    match choice {
        transform::Interpolation::Nearest => tr!("tp-interpolation-nearest"),
        transform::Interpolation::Smooth => tr!("tp-interpolation-smooth"),
        transform::Interpolation::Bicubic => tr!("tp-interpolation-bicubic"),
    }
}

/// A small muted name before the control it names, on a bar.
pub(crate) fn caption(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        egui::RichText::new(text)
            .font(theme.text_font(sue_wm::ui::TextRole::Caption))
            .color(theme.text_muted()),
    );
}

/// What a press on a frame with handles grabbed (the camera's, the light
/// table's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameGrip {
    /// Inside, or anywhere that is not a handle: moves it.
    Inside,
    /// A corner, 0 top left, then clockwise: scales it.
    Corner(usize),
    /// The middle of an edge, 0 top, then clockwise: scales it.
    Edge(usize),
    /// The handle on its stalk, or outside it: turns it.
    Turn,
    /// Its centre of rotation (the light table's): moves that centre.
    Centre,
}

/// Whose frame a [`FrameGrip`] under the pointer belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameOf {
    /// The camera folder's frame (the Object tool).
    Camera,
    /// The box of a layer whose keyframes are on (the Object tool).
    Keyed,
    /// The light table's box (the Light table tool).
    LightTable,
}

/// The handle on the canvas under the pointer while nothing is dragged:
/// what a press there would grab, lit as a dragged handle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hovered {
    /// A handle of the transform box.
    Transform(Handle),
    /// A handle of a frame.
    Frame(FrameOf, FrameGrip),
    /// A puppet warp pin, by its place in the list.
    Pin(usize),
}

/// The cursor over a handle at `at` of a box whose middle is `middle`
/// (both on screen): a corner the diagonal resize along the line to the
/// middle, an edge the resize across it, as the box lies on screen
/// (turned or not).
#[must_use]
pub(crate) fn resize_cursor(middle: Pos2, at: Pos2, corner: bool) -> egui::CursorIcon {
    let out = at - middle;
    if corner {
        // Screen y grows downward: down and right (or up and left) is
        // the north west to south east diagonal.
        if out.x * out.y >= 0.0 {
            egui::CursorIcon::ResizeNwSe
        } else {
            egui::CursorIcon::ResizeNeSw
        }
    } else if out.x.abs() >= out.y.abs() {
        egui::CursorIcon::ResizeHorizontal
    } else {
        egui::CursorIcon::ResizeVertical
    }
}

/// The cursor over what `grip` grabs of `quad` (screen points).
#[must_use]
pub(crate) fn frame_cursor(quad: &[Pos2; 4], grip: FrameGrip) -> egui::CursorIcon {
    let middle = middle_of(quad);
    match grip {
        FrameGrip::Corner(corner) => resize_cursor(middle, quad[corner % 4], true),
        FrameGrip::Edge(edge) => {
            let (a, b) = (quad[edge % 4], quad[(edge + 1) % 4]);
            resize_cursor(middle, pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0), false)
        }
        FrameGrip::Turn => egui::CursorIcon::Grab,
        FrameGrip::Inside | FrameGrip::Centre => egui::CursorIcon::Move,
    }
}

/// The cursor over what `handle` grabs of the transform box whose
/// corners are `quad` (screen points).
#[must_use]
pub(crate) fn handle_cursor(quad: &[Pos2; 4], handle: Handle) -> egui::CursorIcon {
    frame_cursor(
        quad,
        match handle {
            Handle::Corner(corner) => FrameGrip::Corner(corner),
            Handle::Edge(edge) => FrameGrip::Edge(edge),
            Handle::Rotate => FrameGrip::Turn,
            Handle::Move | Handle::Pivot | Handle::Point(_) => FrameGrip::Inside,
        },
    )
}

/// The middle of `quad` (screen points).
fn middle_of(quad: &[Pos2; 4]) -> Pos2 {
    pos2(
        quad.iter().map(|at| at.x).sum::<f32>() / 4.0,
        quad.iter().map(|at| at.y).sum::<f32>() / 4.0,
    )
}

/// Where the turning handle of `quad` (screen points) is: from the middle
/// of its top edge, `length` further out from its middle.
#[must_use]
pub(crate) fn stalk_of(quad: &[Pos2; 4], length: f32) -> (Pos2, Pos2) {
    let top = pos2((quad[0].x + quad[1].x) / 2.0, (quad[0].y + quad[1].y) / 2.0);
    let middle = pos2(
        quad.iter().map(|at| at.x).sum::<f32>() / 4.0,
        quad.iter().map(|at| at.y).sum::<f32>() / 4.0,
    );
    let out = (top - middle).normalized();
    let out = if out.x.is_finite() && out.length() > 0.5 {
        out
    } else {
        egui::Vec2::new(0.0, -1.0)
    };
    (top, top + out * length)
}

/// What a press at `pos` grabs of `quad` (screen points), whose turning
/// handle is at `stalk`; a press outside the frame turns it when
/// `outside_turns`, else moves it. A handle grabs within `reach` points
/// (`canvas::marks::grab_reach`).
#[must_use]
pub(crate) fn frame_grip(
    quad: &[Pos2; 4],
    stalk: Pos2,
    pos: Pos2,
    outside_turns: bool,
    reach: f32,
) -> FrameGrip {
    if stalk.distance(pos) <= reach {
        return FrameGrip::Turn;
    }
    // As on the transform box: only nearer the handle than the middle.
    let middle = middle_of(quad).distance(pos);
    let near = |at: Pos2| at.distance(pos) <= reach && at.distance(pos) < middle;
    if let Some(corner) = (0..4).find(|&corner| near(quad[corner])) {
        return FrameGrip::Corner(corner);
    }
    if let Some(edge) = (0..4).find(|&edge| {
        let (a, b) = (quad[edge], quad[(edge + 1) % 4]);
        near(pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0))
    }) {
        return FrameGrip::Edge(edge);
    }
    let points = quad.map(|at| [at.x, at.y]);
    if outside_turns && !crate::camera::inside(&points, [pos.x, pos.y]) {
        FrameGrip::Turn
    } else {
        FrameGrip::Inside
    }
}

/// The point `grip` holds on `quad` (picture pixels) and the point it
/// scales about: the opposite corner or edge, or the middle with Alt.
#[must_use]
pub(crate) fn grip_points(
    quad: &Quad,
    grip: FrameGrip,
    from_middle: bool,
) -> Option<([f32; 2], [f32; 2])> {
    let middle = transform::middle(quad);
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let (held, across) = match grip {
        FrameGrip::Corner(i) => (quad[i % 4], quad[(i + 2) % 4]),
        FrameGrip::Edge(i) => (
            mid(quad[i % 4], quad[(i + 1) % 4]),
            mid(quad[(i + 2) % 4], quad[(i + 3) % 4]),
        ),
        FrameGrip::Inside | FrameGrip::Turn | FrameGrip::Centre => return None,
    };
    Some((held, if from_middle { middle } else { across }))
}

/// How much a frame scales when the point `held` (picture pixels) is
/// dragged to `to` while `anchor` stays: along the line between them.
#[must_use]
pub(crate) fn scale_ratio(anchor: [f32; 2], held: [f32; 2], to: [f32; 2]) -> f32 {
    let along = [held[0] - anchor[0], held[1] - anchor[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    if length < 1e-6 {
        return 1.0;
    }
    (((to[0] - anchor[0]) * along[0] + (to[1] - anchor[1]) * along[1]) / length).max(0.01)
}

/// A move of `by` kept to the axis it goes along most (Shift).
#[must_use]
pub(crate) fn constrained(by: [f32; 2], shift: bool) -> [f32; 2] {
    if !shift {
        by
    } else if by[0].abs() >= by[1].abs() {
        [by[0], 0.0]
    } else {
        [0.0, by[1]]
    }
}

/// What the transform bar or launcher asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarAction {
    Reset,
    Cancel,
    Ok,
}

/// Place the desktop toolbar where the user can still grab the box.
/// Try the normal top edge first, then the lower edge, then the nearest
/// clear band between handles on a nearly full-screen selection.
fn clear_bar_room(viewport: Rect, points: &[Pos2], height: f32, padding: f32) -> Rect {
    let last = viewport.bottom() - height;
    if last <= viewport.top() {
        return viewport;
    }
    let visible = |p: &Pos2| viewport.contains(*p);
    let clear = |top: f32| {
        points
            .iter()
            .copied()
            .filter(visible)
            .all(|p| p.y <= top - padding || p.y >= top + height + padding)
    };
    if clear(viewport.top()) {
        return viewport;
    }
    let top = if clear(last) {
        last
    } else {
        let mut rows: Vec<_> = points
            .iter()
            .copied()
            .filter(visible)
            .map(|p| p.y)
            .collect();
        rows.sort_by(f32::total_cmp);
        rows.windows(2)
            .find(|pair| pair[1] - pair[0] >= height + 2.0 * padding)
            .map_or(viewport.top(), |pair| pair[0] + padding)
    };
    Rect::from_min_max(pos2(viewport.left(), top), viewport.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_bar_leaves_the_rotation_and_top_resize_handles_clear() {
        let view = Rect::from_min_max(pos2(0., 0.), pos2(640., 480.));
        let mut grips = vec![pos2(200., 14.), pos2(220., 55.)];
        let room = clear_bar_room(view, &grips, 80., 10.);
        assert_eq!(room.top(), 400.);
        grips.push(pos2(250., 465.));
        let room = clear_bar_room(view, &grips, 80., 10.);
        assert!(room.top() >= 65. && room.top() + 80. <= 455.);
        assert_eq!(clear_bar_room(view, &[pos2(100., 250.)], 80., 10.), view);
    }

    fn session(mode: Mode) -> TransformSession {
        let mut session = TransformSession {
            parts: Vec::new(),
            vector: None,
            rect: [10.0, 10.0, 30.0, 20.0],
            mode,
            free: false,
            center: [0.0; 2],
            scale: [1.0, 1.0],
            angle: 0.0,
            corners: [[0.0; 2]; 4],
            pivot: Pivot::Middle,
            pivot_at: [20.0, 15.0],
            mesh: None,
            shown: None,
            selected: false,
            asked: None,
            bare: None,
            ghost: None,
        };
        session.reset();
        session
    }

    fn grab(paint: &mut SuePaint, handle: Handle, start: [f32; 2]) {
        let session = paint.transform.as_ref().unwrap();
        paint.gesture = Some(Gesture::Transform {
            handle,
            free: session.free,
            pivot: session.pivot,
            pivot_at: session.pivot_at,
            start,
            quad: session.quad(),
            center: session.center,
            scale: session.scale,
            angle: session.angle,
            grab: match handle {
                Handle::Point(index) => session.mesh.as_ref().unwrap().to[index],
                _ => session.pivot_point(),
            },
            points: session.points().unwrap_or_default(),
        });
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn handles_scale_stretch_turn_and_bend_the_box() {
        let mut paint = SuePaint {
            transform: Some(session(Mode::ScaleRotate)),
            ..SuePaint::default()
        };
        // The bottom right corner out to twice the size: the top left stays.
        grab(&mut paint, Handle::Corner(2), [30.0, 20.0]);
        paint.transform_drag([50.0, 30.0], Modifiers::NONE);
        let quad = paint.transform.as_ref().unwrap().quad();
        assert!(close(quad[0], [10.0, 10.0]) && close(quad[2], [50.0, 30.0]));
        // With Shift, the aspect is free.
        paint.transform = Some(session(Mode::ScaleRotate));
        grab(&mut paint, Handle::Corner(2), [30.0, 20.0]);
        paint.transform_drag([50.0, 20.0], Modifiers::SHIFT);
        assert_eq!(paint.transform.as_ref().unwrap().scale, [2.0, 1.0]);
        // With Keep aspect ratio off, a plain drag is free and Shift keeps.
        paint.transform_prefs.keep_aspect = false;
        paint.transform = Some(session(Mode::ScaleRotate));
        grab(&mut paint, Handle::Corner(2), [30.0, 20.0]);
        paint.transform_drag([50.0, 20.0], Modifiers::NONE);
        assert_eq!(paint.transform.as_ref().unwrap().scale, [2.0, 1.0]);
        paint.transform_prefs.keep_aspect = true;
        // Outside the box turns it around its middle.
        paint.transform = Some(session(Mode::ScaleRotate));
        grab(&mut paint, Handle::Rotate, [40.0, 15.0]);
        paint.transform_drag([20.0, 35.0], Modifiers::NONE);
        let angle = paint.transform.as_ref().unwrap().angle;
        assert!(
            (angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "{angle}"
        );
        // The launcher's flips mirror the box; a quarter turn turns it.
        let mut flipped = session(Mode::ScaleRotate);
        flipped.flip(true);
        assert!(
            (flipped.quad()[0][0] - 30.0).abs() < 1e-3,
            "the left edge went right"
        );
        flipped.flip(true);
        assert_eq!(flipped.scale, [1.0, 1.0]);
        let mut turned = session(Mode::ScaleRotate);
        turned.quarter_turn(true);
        assert!((turned.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        let mut free = session(Mode::Free);
        free.flip(false);
        assert!(
            (free.corners[0][1] - 20.0).abs() < 1e-3,
            "the top went down"
        );
        // Free Transform moves one corner alone.
        paint.transform = Some(session(Mode::Free));
        grab(&mut paint, Handle::Corner(1), [30.0, 10.0]);
        paint.transform_drag([40.0, 0.0], Modifiers::NONE);
        let quad = paint.transform.as_ref().unwrap().quad();
        assert_eq!(quad[1], [40.0, 0.0]);
        assert_eq!(quad[0], [10.0, 10.0]);
    }

    #[test]
    fn ctrl_on_a_corner_distorts_in_scale_rotate() {
        let mut paint = SuePaint {
            transform: Some(session(Mode::ScaleRotate)),
            ..SuePaint::default()
        };
        grab(&mut paint, Handle::Corner(2), [30.0, 20.0]);
        paint.transform_drag([36.0, 28.0], Modifiers::COMMAND);
        let distorted = paint.transform.as_ref().unwrap();
        assert!(distorted.free, "the corners are free now");
        let quad = distorted.quad();
        assert_eq!(quad[2], [36.0, 28.0]);
        assert_eq!(quad[0], [10.0, 10.0]);
        assert_eq!(quad[1], [30.0, 10.0]);
    }

    #[test]
    fn the_rotation_centre_moves_and_the_box_turns_round_it() {
        let mut paint = SuePaint {
            transform: Some(session(Mode::ScaleRotate)),
            ..SuePaint::default()
        };
        // Its middle at first; dragged onto the top left corner.
        assert_eq!(
            paint.transform.as_ref().unwrap().pivot_point(),
            [20.0, 15.0]
        );
        grab(&mut paint, Handle::Pivot, [20.0, 15.0]);
        paint.transform_drag([10.0, 10.0], Modifiers::NONE);
        let moved = paint.transform.as_ref().unwrap();
        assert_eq!(moved.pivot, Pivot::Free);
        assert_eq!(moved.pivot_point(), [10.0, 10.0]);
        // A quarter turn about it keeps that corner where it is.
        grab(&mut paint, Handle::Rotate, [30.0, 10.0]);
        paint.transform_drag([10.0, 30.0], Modifiers::NONE);
        let quad = paint.transform.as_ref().unwrap().quad();
        assert!(close(quad[0], [10.0, 10.0]), "{quad:?}");
        assert!(close(quad[1], [10.0, 30.0]), "{quad:?}");
        // A named point of the box: the bottom right corner.
        let mut corner = session(Mode::ScaleRotate);
        corner.pivot = Pivot::Point(2, 2);
        assert!(close(corner.pivot_point(), [30.0, 20.0]));
        corner.quarter_turn(true);
        assert!(close(corner.quad()[2], [30.0, 20.0]), "{:?}", corner.quad());
        // Shift turns in steps of 15 degrees.
        paint.transform = Some(session(Mode::ScaleRotate));
        grab(&mut paint, Handle::Rotate, [40.0, 15.0]);
        paint.transform_drag([40.0, 20.0], Modifiers::SHIFT);
        let angle = paint.transform.as_ref().unwrap().angle;
        assert!(
            (angle.to_degrees() - 15.0).abs() < 1e-3,
            "{}",
            angle.to_degrees()
        );
    }

    #[test]
    fn a_dragged_centre_moves_with_a_distorted_box() {
        let mut paint = SuePaint {
            transform: Some(session(Mode::ScaleRotate)),
            ..SuePaint::default()
        };
        grab(&mut paint, Handle::Pivot, [20.0, 15.0]);
        paint.transform_drag([12.0, 12.0], Modifiers::NONE);
        grab(&mut paint, Handle::Corner(2), [30.0, 20.0]);
        paint.transform_drag([36.0, 28.0], Modifiers::COMMAND);
        assert!(paint.transform.as_ref().unwrap().free);
        // Moved whole by (5, 3): the centre goes along.
        grab(&mut paint, Handle::Move, [20.0, 15.0]);
        paint.transform_drag([25.0, 18.0], Modifiers::NONE);
        let moved = paint.transform.as_ref().unwrap();
        assert!(
            close(moved.pivot_point(), [17.0, 15.0]),
            "{:?}",
            moved.pivot_point()
        );
        assert!(close(moved.quad()[0], [15.0, 13.0]), "{:?}", moved.quad());
    }

    #[test]
    fn each_mode_drags_its_corner_its_own_way() {
        let mut paint = SuePaint {
            transform: Some(session(Mode::Skew)),
            ..SuePaint::default()
        };
        // Skew: the top edge slides along itself.
        grab(&mut paint, Handle::Corner(0), [10.0, 10.0]);
        paint.transform_drag([14.0, 13.0], Modifiers::NONE);
        let quad = paint.transform.as_ref().unwrap().quad();
        assert!(
            close(quad[0], [14.0, 10.0]) && close(quad[1], [34.0, 10.0]),
            "{quad:?}"
        );
        // Perspective: the corners of the top edge move apart.
        paint.transform = Some(session(Mode::Perspective));
        grab(&mut paint, Handle::Corner(0), [10.0, 10.0]);
        paint.transform_drag([6.0, 10.0], Modifiers::NONE);
        let quad = paint.transform.as_ref().unwrap().quad();
        assert!(
            close(quad[0], [6.0, 10.0]) && close(quad[1], [34.0, 10.0]),
            "{quad:?}"
        );
        // Rotate: a corner turns the box about its middle.
        paint.transform = Some(session(Mode::Rotate));
        grab(&mut paint, Handle::Corner(1), [30.0, 10.0]);
        paint.transform_drag([30.0, 20.0], Modifiers::NONE);
        assert!(paint.transform.as_ref().unwrap().angle.abs() > 0.1);
        // Mode names come from the commands.
        assert_eq!(mode_of("edit.transform.skew"), Mode::Skew);
        assert_eq!(mode_of("edit.transform.scale"), Mode::ScaleRotate);
    }

    #[test]
    fn a_mesh_of_any_grid_moves_point_by_point() {
        let mut mesh = session(Mode::ScaleRotate);
        mesh.mesh = Some(Lattice::over(mesh.rect, 5, 3));
        let mut paint = SuePaint {
            transform: Some(mesh),
            ..SuePaint::default()
        };
        assert_eq!(
            paint.transform.as_ref().unwrap().points().unwrap().len(),
            15
        );
        grab(&mut paint, Handle::Point(7), [20.0, 15.0]);
        paint.transform_drag([22.0, 19.0], Modifiers::NONE);
        let points = paint.transform.as_ref().unwrap().points().unwrap();
        assert_eq!(points[7], [22.0, 19.0]);
        assert_eq!(points[0], [10.0, 10.0]);
        // Inside, away from the points, moves them all.
        grab(&mut paint, Handle::Move, [12.0, 12.0]);
        paint.transform_drag([13.0, 12.0], Modifiers::NONE);
        let moved = paint.transform.as_ref().unwrap().points().unwrap();
        assert_eq!(moved[0], [11.0, 10.0]);
        paint.transform.as_mut().unwrap().reset();
        assert_eq!(
            paint.transform.as_ref().unwrap().points().unwrap()[7],
            [20.0, 15.0]
        );
    }

    #[test]
    fn frames_are_grabbed_by_their_handles_and_scale_about_the_other_side() {
        let quad = [
            pos2(0.0, 0.0),
            pos2(100.0, 0.0),
            pos2(100.0, 50.0),
            pos2(0.0, 50.0),
        ];
        let (from, stalk) = stalk_of(&quad, 30.0);
        assert_eq!(from, pos2(50.0, 0.0));
        assert!((stalk.y + 30.0).abs() < 1e-3, "up from the top: {stalk:?}");
        assert_eq!(
            frame_grip(&quad, stalk, stalk, false, 12.0),
            FrameGrip::Turn
        );
        assert_eq!(
            frame_grip(&quad, stalk, pos2(99.0, 49.0), false, 12.0),
            FrameGrip::Corner(2)
        );
        assert_eq!(
            frame_grip(&quad, stalk, pos2(100.0, 26.0), false, 12.0),
            FrameGrip::Edge(1)
        );
        assert_eq!(
            frame_grip(&quad, stalk, pos2(30.0, 30.0), true, 12.0),
            FrameGrip::Inside
        );
        assert_eq!(
            frame_grip(&quad, stalk, pos2(300.0, 30.0), true, 12.0),
            FrameGrip::Turn
        );
        assert_eq!(
            frame_grip(&quad, stalk, pos2(300.0, 30.0), false, 12.0),
            FrameGrip::Inside
        );
        let box_: Quad = [[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [0.0, 50.0]];
        let (held, anchor) = grip_points(&box_, FrameGrip::Corner(2), false).unwrap();
        assert_eq!((held, anchor), ([100.0, 50.0], [0.0, 0.0]));
        assert!((scale_ratio(anchor, held, [200.0, 100.0]) - 2.0).abs() < 1e-5);
        let (_, middle) = grip_points(&box_, FrameGrip::Edge(1), true).unwrap();
        assert_eq!(middle, [50.0, 25.0]);
        assert_eq!(constrained([5.0, 2.0], true), [5.0, 0.0]);
        assert_eq!(constrained([1.0, -3.0], true), [0.0, -3.0]);
        assert_eq!(constrained([1.0, -3.0], false), [1.0, -3.0]);
    }

    #[test]
    fn a_handle_reaches_further_on_a_touch_screen() {
        use crate::canvas::marks::grab_reach;
        use sue_wm::ui::Density;
        let quad = [
            pos2(0.0, 0.0),
            pos2(300.0, 0.0),
            pos2(300.0, 200.0),
            pos2(0.0, 200.0),
        ];
        let (_, stalk) = stalk_of(&quad, 30.0);
        let (desk, touch) = (grab_reach(Density::Compact), grab_reach(Density::Touch));
        assert_eq!((desk, touch), (12.0, 22.0));
        // 11 points out from the lower right corner, along its diagonal.
        let near = pos2(300.0, 200.0) + egui::Vec2::splat(11.0 / 2_f32.sqrt());
        assert_eq!(
            frame_grip(&quad, stalk, near, false, desk),
            FrameGrip::Corner(2)
        );
        // 21 points out: a finger takes it, a mouse does not.
        let far = pos2(300.0, 200.0) + egui::Vec2::splat(21.0 / 2_f32.sqrt());
        assert_eq!(
            frame_grip(&quad, stalk, far, false, touch),
            FrameGrip::Corner(2)
        );
        assert_eq!(
            frame_grip(&quad, stalk, far, false, desk),
            FrameGrip::Inside
        );
    }

    #[test]
    fn the_cursor_over_a_handle_says_which_way_it_resizes() {
        use egui::CursorIcon;
        let quad = [
            pos2(0.0, 0.0),
            pos2(100.0, 0.0),
            pos2(100.0, 50.0),
            pos2(0.0, 50.0),
        ];
        let cursor = |grip| frame_cursor(&quad, grip);
        assert_eq!(cursor(FrameGrip::Corner(0)), CursorIcon::ResizeNwSe);
        assert_eq!(cursor(FrameGrip::Corner(2)), CursorIcon::ResizeNwSe);
        assert_eq!(cursor(FrameGrip::Corner(1)), CursorIcon::ResizeNeSw);
        assert_eq!(cursor(FrameGrip::Corner(3)), CursorIcon::ResizeNeSw);
        assert_eq!(cursor(FrameGrip::Edge(0)), CursorIcon::ResizeVertical);
        assert_eq!(cursor(FrameGrip::Edge(1)), CursorIcon::ResizeHorizontal);
        assert_eq!(cursor(FrameGrip::Turn), CursorIcon::Grab);
        assert_eq!(cursor(FrameGrip::Inside), CursorIcon::Move);
        assert_eq!(
            handle_cursor(&quad, Handle::Rotate),
            CursorIcon::Grab,
            "outside the box turns it"
        );
        // A box turned a quarter: its top right corner now lies at the
        // lower right of the screen, and resizes along that diagonal.
        let turned = [
            pos2(100.0, 0.0),
            pos2(100.0, 100.0),
            pos2(0.0, 100.0),
            pos2(0.0, 0.0),
        ];
        assert_eq!(
            frame_cursor(&turned, FrameGrip::Corner(1)),
            CursorIcon::ResizeNwSe
        );
        assert_eq!(
            frame_cursor(&turned, FrameGrip::Edge(0)),
            CursorIcon::ResizeHorizontal
        );
    }

    #[test]
    fn laying_over_mixes_straight_alpha() {
        let under = [0_u8, 0, 255, 255, 0, 0, 0, 0];
        let top = [255_u8, 0, 0, 255, 255, 0, 0, 0];
        assert_eq!(over(&under, &top), [255, 0, 0, 255, 0, 0, 0, 0]);
        let half = [255_u8, 0, 0, 128, 0, 0, 0, 0];
        let mixed = over(&under, &half);
        assert_eq!(mixed[3], 255);
        assert!(mixed[0] > 120 && mixed[2] > 120);
    }
}
