//! The pieces of a transform while they are dragged: each uploaded once
//! as a texture, no finer than the screen shows it, and drawn through the
//! box or the lattice as a mesh.

use egui::{Color32, Pos2, pos2};
use sue_core::Depth;

use super::TransformSession;
use crate::transform::{self, PieceWork, Quad, Source};

/// The textures of a transform hold no more texels than this together.
const MOST: u64 = 16 << 20;

/// Pixels read along each side of a texel at most: more look no better.
const SAMPLES: u32 = 4;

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
        let limit = ctx.input(|i| i.max_texture_side).clamp(64, 4096) as u32 - 2;
        let lod = level(scale, [[w, h]], limit);
        if cached
            .as_ref()
            .is_none_or(|g| g.lod != lod || g.nearest != nearest)
        {
            let image = reduced(&Source::new(source, [w, h]), lod);
            *cached = Some(Self {
                lod,
                nearest,
                textures: vec![upload(ctx, "sue-pinned-art", image, nearest)],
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
                    color: Color32::WHITE,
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

/// How often pieces of these sizes are halved for a view that shows
/// `scale` screen pixels a picture pixel, on a GPU whose textures have
/// sides of up to `limit`.
fn level<const N: usize>(scale: f32, sizes: [[u32; 2]; N], limit: u32) -> u32 {
    level_of(scale, &sizes, limit)
}

fn level_of(scale: f32, sizes: &[[u32; 2]], limit: u32) -> u32 {
    let fits = |lod: u32| {
        let sides = |size: &[u32; 2]| size.map(|side| u64::from(side.div_ceil(1 << lod)));
        sizes
            .iter()
            .map(sides)
            .all(|[w, h]| w.max(h) <= u64::from(limit))
            && sizes.iter().map(sides).map(|[w, h]| w * h).sum::<u64>() <= MOST
    };
    let mut lod = lod_for_scale(scale, 6);
    while lod < 12 && !fits(lod) {
        lod += 1;
    }
    lod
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

fn upload(
    ctx: &egui::Context,
    name: &str,
    (inner, image): ([usize; 2], egui::ColorImage),
    nearest: bool,
) -> (egui::TextureHandle, [usize; 2]) {
    let filter = if nearest {
        egui::TextureOptions::NEAREST
    } else {
        egui::TextureOptions::LINEAR
    };
    (ctx.load_texture(name, image, filter), inner)
}

/// [`reduced`] of a piece of either depth.
struct Reduced(u32);

impl PieceWork<([usize; 2], egui::ColorImage)> for Reduced {
    fn run<S: Depth>(self, piece: Source<'_, S>) -> ([usize; 2], egui::ColorImage) {
        reduced(&piece, self.0)
    }
}

/// A piece's texture: the piece reduced to `1 / 2^lod` along each side
/// with a clear texel framing it. Each reduced texel's color is weighted
/// by alpha, so transparent pixels do not tint it, and its alpha is the
/// plain average. Answers the inner size and the framed picture.
fn reduced<S: Depth>(piece: &Source<'_, S>, lod: u32) -> ([usize; 2], egui::ColorImage) {
    let [width, height] = piece.size();
    let block = 1_u32 << lod;
    let inner = [width, height].map(|side| side.div_ceil(block).max(1) as usize);
    let framed = inner.map(|side| side + 2);
    let mut texels = vec![Color32::TRANSPARENT; framed[0] * framed[1]];
    if width == 0 || height == 0 {
        return (inner, egui::ColorImage::new(framed, texels));
    }
    let color = |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a);
    let step = (block / SAMPLES).max(1);
    let samples =
        |from: u32, end: u32| (from + step / 2..end.min(from + block)).step_by(step as usize);
    let row = |y: usize, texels: &mut [Color32]| {
        let from = y as u32 * block;
        if lod == 0 {
            for (texel, pixel) in texels.iter_mut().zip(piece.row(from, [0, width])) {
                *texel = color(pixel.map(S::byte));
            }
            return;
        }
        // Alpha-weighted red, green and blue, the alpha and how many
        // pixels were read, for each texel of the row.
        let mut sums = vec![[0.0_f32; 5]; inner[0]];
        for y in samples(from, height) {
            let line = piece.row(y, [0, width]);
            for (sum, x) in sums.iter_mut().zip((0..width).step_by(block as usize)) {
                for x in samples(x, width) {
                    let pixel = line[x as usize];
                    let weight = pixel[3].level();
                    for (total, value) in sum.iter_mut().zip(&pixel[..3]) {
                        *total += value.level() * weight;
                    }
                    sum[3] += weight;
                    sum[4] += 1.0;
                }
            }
        }
        for (texel, [r, g, b, alpha, count]) in texels.iter_mut().zip(sums) {
            if alpha > 0.0 {
                let rgb = [r, g, b].map(|v| (v / alpha).round() as u8);
                *texel = color([rgb[0], rgb[1], rgb[2], (alpha / count).round() as u8]);
            }
        }
    };
    let rows = 1 + (1 << 14) / framed[0];
    let body = &mut texels[framed[0]..framed[0] * (inner[1] + 1)];
    sue_core::pixels::in_bands(body, rows * framed[0], |band, texels| {
        for (y, line) in texels.chunks_mut(framed[0]).enumerate() {
            row(band * rows + y, &mut line[1..=inner[0]]);
        }
    });
    (inner, egui::ColorImage::new(framed, texels))
}

impl TransformSession {
    /// Draws the pieces through the box, or through the lattice: made
    /// into textures the first time, and again when the view shows them
    /// larger or smaller.
    pub(super) fn draw_ghost(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        nearest: bool,
        to_screen: &dyn Fn([f32; 2]) -> Pos2,
    ) {
        let one_pixel = to_screen([1.0, 0.0]) - to_screen([0.0, 0.0]);
        let scale = one_pixel.length() * ctx.pixels_per_point();
        // Two texels go to the clear border round each texture.
        let limit = ctx.input(|input| input.max_texture_side).max(64) as u32 - 2;
        let sizes: Vec<[u32; 2]> = self.parts.iter().map(super::Part::piece_size).collect();
        let lod = level_of(scale, &sizes, limit);
        let made = |ghost: &Ghost| ghost.lod == lod && ghost.nearest == nearest;
        if !self.ghost.as_ref().is_some_and(made) {
            let textures = self.parts.iter().enumerate().map(|(index, part)| {
                let image = part.carried.with_piece(Reduced(lod));
                let image = image.unwrap_or((
                    [1, 1],
                    egui::ColorImage::filled([3, 3], Color32::TRANSPARENT),
                ));
                upload(
                    ctx,
                    &format!("sue-paint-transform-ghost-{index}"),
                    image,
                    nearest,
                )
            });
            self.ghost = Some(Ghost {
                lod,
                nearest,
                textures: textures.collect(),
            });
        }
        let Some(ghost) = &self.ghost else {
            return;
        };
        let quad = self.quad();
        for (index, (texture, inner)) in ghost.textures.iter().enumerate().take(self.parts.len()) {
            let mesh = self.ghost_mesh(index, texture.id(), *inner, &quad, to_screen);
            painter.add(egui::Shape::mesh(mesh));
        }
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
                color: Color32::WHITE,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texel_is_the_mean_of_what_it_covers() {
        // Red, clear green, half blue and black, then a lone white column.
        let piece: Vec<u8> = [
            [255, 0, 0, 255],
            [0, 255, 0, 0],
            [255, 255, 255, 255],
            [0, 0, 255, 128],
            [0, 0, 0, 255],
            [255, 255, 255, 255],
        ]
        .concat();
        let piece = Source::new(&piece, [3, 2]);
        let (inner, image) = reduced(&piece, 1);
        assert_eq!((inner, image.size), ([2, 1], [4, 3]));
        assert_eq!(
            image.pixels[5],
            Color32::from_rgba_unmultiplied(102, 0, 51, 160)
        );
        assert_eq!(image.pixels[6], Color32::WHITE);
        assert_eq!(image.pixels[7], Color32::TRANSPARENT);
        let (inner, image) = reduced(&piece, 0);
        assert_eq!((inner, image.size), ([3, 2], [5, 4]));
        assert_eq!(image.pixels[6], Color32::RED);
        assert_eq!(image.pixels[13], Color32::WHITE);
    }

    #[test]
    fn a_huge_piece_makes_a_small_texture() {
        // Seen whole, close up, and on a GPU of small textures.
        let size = [[15_095, 16_517]];
        assert_eq!(level(0.06, size, 16_384), 4);
        assert_eq!(level(1.0, size, 16_384), 2);
        assert_eq!(level(1.0, size, 2_048), 4);
        assert_eq!(level(1.0, [[4_000, 4_000]], 16_384), 0);
        assert_eq!(level(f32::NAN, [[40, 40]], 16_384), 0);
    }
}
