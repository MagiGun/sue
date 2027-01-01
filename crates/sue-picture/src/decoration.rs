//! The Decoration tool, as in Clip Studio Paint: brushes that lay shapes
//! along the stroke instead of a line. Stars, hearts and snow scatter
//! about it; a chain, a lace or stitches run along it, turning with it.
//!
//! Decorations are ordinary brush tips of Sue's one brush engine: a picture
//! shape (registered with [`crate::brush::register_shape`], so every brush
//! may use it) stamped with the tip's spacing, scatter, size and turn
//! jitter, and turning with the line. The shapes are drawn here from their
//! geometry, so they are Sue's own and crisp at any size.

mod building;
mod drawing;
mod dry;
mod fibers;
mod graphite;
mod scenery;
mod texture;

use std::f32::consts::{PI, TAU};

use crate::brush::TipShape;
use crate::brush::legacy::register_shapes_later;

/// How many samples a shape has across.
const SIDE: u32 = 64;

/// Whether a point, in a shape's square (-1 to 1 each way, the line
/// running along x), is inside the shape.
type Inside = fn(f32, f32) -> bool;

/// Every decoration shape: its name and its inside.
const SHAPES: [(&str, Inside); 16] = [
    ("Star", star),
    ("Heart", heart),
    ("Sparkle", sparkle),
    ("Snowflake", snowflake),
    ("Flower", flower),
    ("Leaf", leaf),
    ("Bubble", bubble),
    ("Chain link", chain_link),
    ("Scallop", scallop),
    ("Stitch", stitch),
    ("Dot", dot),
    ("Rope", rope),
    ("Rickrack", rickrack),
    ("Film strip", film_strip),
    ("Checkered band", checkered_band),
    ("Stitched ribbon", stitched_ribbon),
];

/// A shape's coverage of each sample: the share of 4 by 4 points inside.
fn coverage(inside: Inside, samples: u32) -> Vec<f32> {
    let side = samples as usize;
    let mut cover = vec![0.0; side * side];
    for y in 0..side {
        for x in 0..side {
            let mut hits = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = ((x as f32 + (sx as f32 + 0.5) / 4.0) / samples as f32) * 2.0 - 1.0;
                    let v = ((y as f32 + (sy as f32 + 0.5) / 4.0) / samples as f32) * 2.0 - 1.0;
                    if inside(u, v) {
                        hits += 1;
                    }
                }
            }
            cover[y * side + x] = hits as f32 / 16.0;
        }
    }
    cover
}

/// Decoration shape `name`, drawn from its `inside`.
fn drawn(name: &str, inside: Inside, side: u32) -> TipShape {
    TipShape {
        name: name.to_owned(),
        side,
        long: 1,
        cover: coverage(inside, side),
        colors: None,
        opaque_rgba: None,
    }
}

/// The contact `name` of one of Sue's own drawing tools.
fn contact(name: &str) -> TipShape {
    if name == sue_brush::presets::GRAPHITE {
        return graphite::tip();
    }
    dry::tip(name)
        .or_else(|| fibers::tip(name))
        .expect("a contact Sue has")
}

/// The number of decoration shape `name`. The shapes are registered by
/// name the first time one is asked for, and each is drawn for its first
/// stroke or sample: drawing them all would hold up Sue's start.
#[must_use]
pub fn shape(name: &str) -> u32 {
    if name.starts_with("Sue ") {
        use std::sync::{LazyLock, OnceLock};
        type Contact = (&'static str, OnceLock<u32>);
        static TIPS: LazyLock<Vec<Contact>> = LazyLock::new(|| {
            sue_brush::presets::contacts()
                .map(|name| (name, OnceLock::new()))
                .collect()
        });
        if let Some((known, slot)) = TIPS.iter().find(|(known, _)| *known == name) {
            return *slot.get_or_init(|| {
                if name == sue_brush::presets::GRAPHITE || dry::has(name) || fibers::has(name) {
                    register_shapes_later([(*known, move || contact(known))])[0]
                } else {
                    0
                }
            });
        }
    }
    static IDS: std::sync::OnceLock<Vec<(&'static str, u32)>> = std::sync::OnceLock::new();
    let ids = IDS.get_or_init(|| {
        let mut ids = Vec::new();
        let plain = SHAPES
            .iter()
            .map(|&(name, inside)| (name, move || drawn(name, inside, SIDE)));
        let numbers = register_shapes_later(plain);
        ids.extend(SHAPES.iter().map(|(name, _)| *name).zip(numbers));
        let numbers = register_shapes_later(scenery::tips());
        ids.extend(scenery::tips().map(|(name, _)| name).zip(numbers));
        for tips in [&building::TIPS[..], &texture::TIPS[..]] {
            let later = tips
                .iter()
                .map(|&(name, draw)| (name, move || draw().tip(name)));
            let numbers = register_shapes_later(later);
            ids.extend(tips.iter().map(|(name, _)| *name).zip(numbers));
        }
        ids
    });
    ids.iter()
        .find(|(known, _)| *known == name)
        .map_or(0, |(_, id)| *id)
}

/// Whether `id` is one of the large tips drawn in fine pen lines, which
/// a small sample of a brush has to show as large as it can.
#[must_use]
pub fn fine(id: u32) -> bool {
    let mut tips = building::TIPS.iter().chain(&texture::TIPS);
    id != 0 && tips.any(|(name, _)| shape(name) == id)
}

/// The brush tip for a brush read from a downloaded file (see
/// [`sue_io::brushes`]): its pictures registered as brush tip shapes (and
/// kept as pictures in `folder`, so they come back next time) and its
/// settings in Sue's terms. `None` when none of its pictures can be used.
#[must_use]
pub fn imported_tip(
    brush: &sue_io::brushes::ImportedBrush,
    folder: Option<&std::path::Path>,
) -> Option<crate::brush::Tip> {
    imported_shapes(brush, folder).map(|import| import.tip)
}

/// The registered pictures and tip of a downloaded brush.
pub struct ImportedTip {
    /// The tip including its pressure settings.
    pub tip: crate::brush::Tip,
    /// Shape numbers in dab order.
    pub shapes: Vec<u32>,
    /// Whether the pictures were also stored for the next session.
    pub saved: bool,
}

// A sub tool keeps its display name. Its tip names are also file names
// and keys in the loaded shape registry. Identify the whole sequence so
// replacing a single frame cannot change another brush of the same name.
fn imported_stem(brush: &sue_io::brushes::ImportedBrush) -> String {
    use sha2::{Digest, Sha256};

    let mut hash = Sha256::new();
    for (width, height, pixels) in &brush.tips {
        hash.update(width.to_le_bytes());
        hash.update(height.to_le_bytes());
        hash.update(pixels);
    }
    let suffix: String = hash.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name: String = brush
        .name
        .trim()
        .chars()
        .take(48)
        .map(|c| {
            if r#"\/:*?"<>|;="#.contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    format!("{name} [{suffix}]")
}

fn store_tip(path: &std::path::Path, png: &[u8]) -> bool {
    use sue_platform::fs;

    match fs::write_new(path, png) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == png.len() as u64)
                && fs::read(path).is_ok_and(|stored| stored == png)
        }
        Err(_) => false,
    }
}

/// As [`imported_tip`], with the actual numbers of the registered shapes.
#[must_use]
pub fn imported_shapes(
    brush: &sue_io::brushes::ImportedBrush,
    folder: Option<&std::path::Path>,
) -> Option<ImportedTip> {
    use std::sync::Arc;

    let stem = imported_stem(brush);
    let mut incoming = Vec::with_capacity(brush.tips.len());
    let mut largest = 0;
    for (index, (width, height, pixels)) in brush.tips.iter().enumerate() {
        let name = if brush.tips.len() > 1 {
            format!("{stem} #{}", index + 1)
        } else {
            stem.clone()
        };
        let shape = TipShape::from_imported_rgba(&name, pixels, *width, *height)?;
        incoming.push(Arc::new(shape));
        largest = largest.max(*width.max(height));
    }
    let ids = crate::brush::legacy::install_shapes_after(&incoming, |_| (), || Ok(())).ok()?;
    let mut saved = folder.is_some();
    if let Some(folder) = folder {
        for (shape, (width, height, pixels)) in incoming.iter().zip(&brush.tips) {
            let path = folder.join(format!("{}.png", shape.name));
            saved &= sue_io::encode_png_rgba(*width, *height, pixels)
                .is_ok_and(|png| store_tip(&path, &png));
        }
    }
    let first = *ids.first()?;
    let base = brush
        .preset
        .as_ref()
        .map(|preset| crate::brush::Tip::from_text(&sue_brush::presets::legacy_text(preset)))
        .unwrap_or_default();
    let tip = crate::brush::Tip {
        size: brush.size.unwrap_or(largest as f32).clamp(1.0, 2000.0),
        opacity: brush.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        hardness: brush.hardness.unwrap_or(1.0).clamp(0.0, 1.0),
        spacing: brush.spacing.unwrap_or(0.25),
        shape: first,
        shape_count: ids.len() as u32,
        angle: brush.angle.unwrap_or(0.0),
        follow: brush.follow,
        // The preset's real spray is applied by the paint engine.
        scatter: if brush.preset.is_some() {
            base.scatter
        } else {
            brush.scatter.unwrap_or(0.0)
        },
        ribbon: brush.ribbon,
        keep_colors: brush.keep_colors,
        ..base
    };
    Some(ImportedTip {
        tip,
        shapes: ids,
        saved,
    })
}

/// `true` if `(u, v)` is inside the polygon of `points`.
fn in_polygon(u: f32, v: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let ((xi, yi), (xj, yj)) = (points[i], points[j]);
        if (yi > v) != (yj > v) && u < (xj - xi) * (v - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The points of a star of `tips` tips, `outer` and `inner` radii, the
/// first tip up.
fn star_points(tips: usize, outer: f32, inner: f32) -> Vec<(f32, f32)> {
    (0..tips * 2)
        .map(|at| {
            let angle = -PI / 2.0 + at as f32 * PI / tips as f32;
            let r = if at % 2 == 0 { outer } else { inner };
            (angle.cos() * r, angle.sin() * r)
        })
        .collect()
}

/// How far `(u, v)` is from the segment from `a` to `b`.
fn to_segment(u: f32, v: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((u - a.0) * dx + (v - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (u - a.0 - dx * t).hypot(v - a.1 - dy * t)
}

fn star(u: f32, v: f32) -> bool {
    in_polygon(u, v, &star_points(5, 0.97, 0.4))
}

fn heart(u: f32, v: f32) -> bool {
    let (x, y) = (u * 1.25, -v * 1.25 + 0.2);
    (x * x + y * y - 1.0).powi(3) - x * x * y.powi(3) <= 0.0
}

fn sparkle(u: f32, v: f32) -> bool {
    in_polygon(u, v, &star_points(4, 0.97, 0.16))
}

fn snowflake(u: f32, v: f32) -> bool {
    (0..6).any(|arm| {
        let angle = arm as f32 * TAU / 6.0;
        let (c, s) = (angle.cos(), angle.sin());
        let tip = (c * 0.95, s * 0.95);
        if to_segment(u, v, (0.0, 0.0), tip) < 0.07 {
            return true;
        }
        // Two branches on each arm, spreading out.
        let fork = (c * 0.55, s * 0.55);
        [-0.8_f32, 0.8].iter().any(|turn| {
            let (bc, bs) = ((angle + turn).cos(), (angle + turn).sin());
            to_segment(u, v, fork, (fork.0 + bc * 0.3, fork.1 + bs * 0.3)) < 0.06
        })
    })
}

fn flower(u: f32, v: f32) -> bool {
    let r = u.hypot(v);
    if r < 0.17 {
        // The middle, open.
        return false;
    }
    r < 0.3
        || (0..5).any(|petal| {
            let angle = -PI / 2.0 + petal as f32 * TAU / 5.0;
            (u - angle.cos() * 0.52).hypot(v - angle.sin() * 0.52) < 0.42
        })
}

fn leaf(u: f32, v: f32) -> bool {
    // Two arcs meeting in points at either end, along the line, with a
    // midrib left open.
    let lens = u.hypot(v - 0.62) < 1.0 && u.hypot(v + 0.62) < 1.0;
    lens && !(v.abs() < 0.035 && u.abs() < 0.62)
}

fn bubble(u: f32, v: f32) -> bool {
    let r = u.hypot(v);
    (0.78..0.95).contains(&r) || (u + 0.38).hypot(v + 0.38) < 0.13
}

fn chain_link(u: f32, v: f32) -> bool {
    let outer = (u / 0.95).powi(2) + (v / 0.52).powi(2) <= 1.0;
    let inner = (u / 0.66).powi(2) + (v / 0.24).powi(2) <= 1.0;
    outer && !inner
}

fn scallop(u: f32, v: f32) -> bool {
    // A half ring hanging under the line, a hole in each.
    let r = u.hypot(v + 0.1);
    (v >= -0.1 && (0.62..0.92).contains(&r)) || (u.hypot(v - 0.38) < 0.12)
}

fn stitch(u: f32, v: f32) -> bool {
    u.abs() < 0.9 && v.abs() < 0.16
}

fn dot(u: f32, v: f32) -> bool {
    u.hypot(v) < 0.92
}

// Ribbons: one repeat of a band, laid end to end along the stroke.

fn rope(u: f32, v: f32) -> bool {
    // Strands twisting across the band, a gap between each.
    v.abs() < 0.8 && ((u - v * 0.55) * 1.5 + 4.0).rem_euclid(1.0) < 0.72
}

fn rickrack(u: f32, v: f32) -> bool {
    // A zigzag braid: a ridge down and up once in each repeat.
    let ridge = (u.abs() * 2.0 - 1.0) * 0.55;
    (v - ridge).abs() < 0.2
}

fn film_strip(u: f32, v: f32) -> bool {
    let band = v.abs() < 0.95;
    let hole = v.abs() > 0.7 && v.abs() < 0.88 && u.abs() < 0.3;
    let frame = v.abs() < 0.55 && u.abs() < 0.86;
    band && !hole && !frame
}

fn checkered_band(u: f32, v: f32) -> bool {
    v.abs() < 0.9 && ((u > 0.0) != (v > 0.0))
}

fn stitched_ribbon(u: f32, v: f32) -> bool {
    let rails = (0.72..0.9).contains(&v.abs());
    let stitch = v.abs() < 0.1 && u.abs() < 0.5;
    rails || stitch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_tips_keep_one_pixel_detail_without_upsampling() {
        for side in [7, 129, 300, 800] {
            let bytes: Vec<u8> = (0..side * side)
                .flat_map(|at| [0, 0, 0, if at % 2 == 0 { 0 } else { 255 }])
                .collect();
            let shape = TipShape::from_imported_rgba("Fine", &bytes, side, side).unwrap();
            assert_eq!(shape.side, side.min(320));
            if side <= 320 {
                assert!(
                    shape
                        .cover
                        .iter()
                        .enumerate()
                        .all(|(at, &v)| v == (at % 2) as f32)
                );
            }
            let original = TipShape::from_rgba("Paper", &bytes, side, side).unwrap();
            assert_eq!(original.side, side.min(128));
        }
        assert!(TipShape::from_imported_rgba("Empty", &[], u32::MAX, 2).is_none());
    }

    #[test]
    fn every_shape_is_drawn_and_registered_once() {
        for (name, inside) in SHAPES {
            let cover = coverage(inside, SIDE);
            let filled = cover.iter().filter(|value| **value > 0.5).count();
            assert!(
                filled > 60 && filled < (SIDE * SIDE) as usize * 9 / 10,
                "{name}: {filled}"
            );
            let id = shape(name);
            assert_ne!(id, 0, "{name}");
            assert_eq!(shape(name), id, "{name} keeps its number");
        }
        // A flower is open in the middle, a chain link through its eye.
        assert!(!flower(0.0, 0.0) && flower(0.0, -0.7));
        assert!(!chain_link(0.0, 0.0) && chain_link(0.8, 0.0));
        assert_eq!(shape("nothing"), 0);
    }

    /// A tip has its number before it is drawn; the picture comes with the
    /// first stroke.
    #[test]
    fn every_tip_is_drawn_when_it_is_first_asked_for() {
        let names = SHAPES.iter().map(|(name, _)| *name);
        let names = names
            .chain(scenery::tips().map(|(name, _)| name))
            .chain(sue_brush::presets::contacts());
        for name in names {
            let id = shape(name);
            assert_ne!(id, 0, "{name}");
            let tip = crate::brush::shape(id).unwrap();
            assert_eq!(tip.name, name);
            assert!(tip.cover.iter().any(|cover| *cover > 0.3), "{name}");
        }
    }

    /// Every Decoration sub tool painting a wave on a sheet, in rows.
    fn sampler() -> (Vec<u8>, u32, u32) {
        use crate::brush::{Finish, Stroke};
        let rows = crate::tools::Tool::Decoration.sub_tools().len() as u32;
        let (width, height) = (720_u32, 70 * rows);
        let mut raster =
            sue_core::RasterTile2D::new(width, height, sue_core::PixelFormat::Rgba8).unwrap();
        for (row, sub) in crate::tools::Tool::Decoration
            .sub_tools()
            .iter()
            .enumerate()
        {
            let mut stroke =
                Stroke::new(sue_core::EntityId::new(), sub.tip, [0.0, 0.0, 0.0], false);
            let y = 35.0 + row as f32 * 70.0;
            for step in 0..=120 {
                let x = 40.0 + step as f32 * 5.3;
                let wave = (step as f32 / 120.0 * TAU).sin() * 14.0;
                stroke.to(&mut raster, [x, y + wave], 1.0, None);
            }
            stroke.end(&mut raster, Finish::default(), None);
        }
        (raster.bytes().unwrap().to_vec(), width, height)
    }

    /// Every brush in the files of `SUE_BRUSH_SAMPLES` painting a wave, in
    /// rows, written to `SUE_BRUSH_SHEET` (downloaded brushes are not kept
    /// in the repository).
    #[test]
    fn downloaded_brushes_paint() {
        use crate::brush::{Finish, Stroke};
        let (Ok(folder), Ok(sheet)) = (
            std::env::var("SUE_BRUSH_SAMPLES"),
            std::env::var("SUE_BRUSH_SHEET"),
        ) else {
            return;
        };
        let mut tips = Vec::new();
        let mut entries: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::path);
        for entry in entries {
            let name = entry.path().to_string_lossy().into_owned();
            let bytes = std::fs::read(entry.path()).unwrap();
            for brush in sue_io::brushes::read(&name, &bytes).unwrap_or_default() {
                if let Some(tip) = imported_tip(&brush, None) {
                    tips.push((brush.name, tip));
                }
            }
        }
        assert!(!tips.is_empty());
        let (width, row) = (900_u32, 90_u32);
        let height = row * tips.len() as u32;
        let mut raster =
            sue_core::RasterTile2D::new(width, height, sue_core::PixelFormat::Rgba8).unwrap();
        for (index, (_, tip)) in tips.iter().enumerate() {
            // Each at a size that fits its row, as people would set it.
            let tip = crate::brush::Tip {
                size: tip.size.min(60.0),
                ..*tip
            };
            let mut stroke = Stroke::new(sue_core::EntityId::new(), tip, [0.1, 0.1, 0.5], false);
            let y = row as f32 * (index as f32 + 0.5);
            for step in 0..=160 {
                let x = 60.0 + step as f32 * 5.0;
                let wave = (step as f32 / 160.0 * TAU).sin() * 16.0;
                stroke.to(&mut raster, [x, y + wave], 1.0, None);
            }
            stroke.end(&mut raster, Finish::default(), None);
        }
        let mut white = raster.bytes().unwrap().to_vec();
        for pixel in white.chunks_mut(4) {
            let a = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = (255 - a + u16::from(*channel) * a / 255) as u8;
            }
            pixel[3] = 255;
        }
        let png = sue_io::encode_png_rgba(width, height, &white).unwrap();
        std::fs::write(sheet, png).unwrap();
        for (name, _) in &tips {
            println!("{name}");
        }
    }

    #[test]
    fn each_decoration_paints_along_its_stroke() {
        let (bytes, width, height) = sampler();
        for row in 0..height / 70 {
            let inked = (row * 70..row * 70 + 70)
                .flat_map(|y| (0..width).map(move |x| (y * width + x) as usize * 4 + 3))
                .filter(|at| bytes[*at] > 0)
                .count();
            assert!(inked > 400, "row {row}: {inked}");
        }
        if let Ok(path) = std::env::var("SUE_DECORATION_SAMPLER") {
            let (bytes, width, height) = sampler();
            let mut white = bytes.clone();
            for pixel in white.chunks_mut(4) {
                let a = u16::from(pixel[3]);
                for channel in &mut pixel[..3] {
                    *channel = (255 - a + u16::from(*channel) * a / 255) as u8;
                }
                pixel[3] = 255;
            }
            let png = sue_io::encode_png_rgba(width, height, &white).unwrap();
            std::fs::write(path, png).unwrap();
        }
    }
}

#[test]
fn every_drawing_tool_contact_resolves_once() {
    let mut stamps = std::collections::HashSet::new();
    for name in sue_brush::presets::contacts() {
        let stamp = shape(name);
        assert_ne!(stamp, 0, "{name} was not registered");
        assert_eq!(stamp, shape(name));
        assert!(stamps.insert(stamp), "{name} reuses a stamp");
    }
    assert!(stamps.len() >= 19);
    assert_eq!(shape("Sue missing tip"), 0);
}
