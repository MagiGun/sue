//! What Register Material says of a picture material beyond its file
//! (full guide 00:45:18, FGV-48): how it is pasted (its scaling ratio,
//! tiling, and where its layer goes in the Layer palette) and whether
//! brushes may lay it as their paper texture.
//!
//! They are kept beside the material's PNG as a small text file a person
//! can read and share with it (`<name>.suematerial`, described in
//! `docs/material-files.md`): a first line `sue-material 1`, then one
//! `key<TAB>value` line each. Unknown lines are kept as they are when the
//! file is written again.

use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use sue_core::{PixelFormat, RasterTile2D};
use sue_model::brush::ContentHash;

use crate::vector::BrushPicture;

/// The first line of a material's settings file.
pub(crate) const HEADER: &str = "sue-material 1";
/// The extension of a material's settings file.
pub(crate) const EXTENSION: &str = "suematerial";

/// Where a registered picture is kept, and so which Material palette
/// group lists it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Keep {
    /// With the image materials (`materials/`).
    #[default]
    Images,
    /// With the brush tips (`tips/`).
    BrushTips,
}

impl Keep {
    /// Every place, in the dialog's order.
    pub(crate) const ALL: [Self; 2] = [Self::Images, Self::BrushTips];

    /// What people read.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Images => tr!("material-keep-images"),
            Self::BrushTips => tr!("material-keep-brush-tips"),
        }
    }

    /// The folder of the materials location it stands for.
    pub(crate) const fn dir(self) -> &'static str {
        match self {
            Self::Images => "materials",
            Self::BrushTips => "tips",
        }
    }
}

/// Where a pasted material's layer goes in the Layer palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Order {
    /// Just above the layer being edited.
    #[default]
    AboveCurrent,
    /// At the top of the Layer palette.
    Top,
}

impl Order {
    /// Every place, in the dialog's order.
    pub(crate) const ALL: [Self; 2] = [Self::AboveCurrent, Self::Top];

    /// What people read.
    pub(crate) fn label(self) -> String {
        match self {
            Self::AboveCurrent => tr!("material-order-above-current"),
            Self::Top => tr!("material-order-top"),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::AboveCurrent => "above-current",
            Self::Top => "top",
        }
    }
}

/// How a picture material is pasted, and what else it is used for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MaterialProps {
    /// Its size when pasted, against its own (Scaling ratio).
    pub scale: f32,
    /// It is repeated over the whole canvas (Tiling) instead of placed
    /// once in the middle.
    pub tile: bool,
    /// Where its layer goes.
    pub order: Order,
    /// Brushes may lay it as their paper texture.
    pub paper: bool,
    /// Lines of the file this build does not know, kept as they were.
    pub unknown: Vec<String>,
}

impl Default for MaterialProps {
    fn default() -> Self {
        Self {
            scale: 1.0,
            tile: false,
            order: Order::AboveCurrent,
            paper: false,
            unknown: Vec::new(),
        }
    }
}

impl MaterialProps {
    /// The settings file's text.
    pub(crate) fn to_text(&self) -> String {
        let mut out = vec![
            HEADER.to_owned(),
            format!("scale\t{}", self.scale),
            format!("tile\t{}", u8::from(self.tile)),
            format!("order\t{}", self.order.name()),
            format!("paper\t{}", u8::from(self.paper)),
        ];
        out.extend(self.unknown.iter().cloned());
        out.join("\n") + "\n"
    }

    /// The settings `text` holds; what it does not say is at its default.
    pub(crate) fn from_text(text: &str) -> Self {
        let mut props = Self::default();
        for line in text.lines().map(|line| line.trim_end_matches('\r')) {
            if line.is_empty() || line == HEADER {
                continue;
            }
            match line.split_once('\t') {
                Some(("scale", value)) => {
                    if let Ok(scale) = value.parse::<f32>()
                        && scale.is_finite()
                    {
                        props.scale = scale.clamp(0.01, 10.0);
                    }
                }
                Some(("tile", value)) => props.tile = value == "1",
                Some(("order", "top")) => props.order = Order::Top,
                Some(("order", _)) => props.order = Order::AboveCurrent,
                Some(("paper", value)) => props.paper = value == "1",
                _ => props.unknown.push(line.to_owned()),
            }
        }
        props
    }

    /// The settings file beside the material file `png`.
    pub(crate) fn path_for(png: &Path) -> PathBuf {
        png.with_extension(EXTENSION)
    }

    /// The settings kept beside `png`, if any.
    pub(crate) fn read(png: &Path) -> Option<Self> {
        sue_platform::fs::read(Self::path_for(png))
            .ok()
            .map(|bytes| Self::from_text(&String::from_utf8_lossy(&bytes)))
    }

    /// Keeps the settings beside `png`.
    pub(crate) fn write(&self, png: &Path) -> Result<(), String> {
        sue_platform::write_atomic(&Self::path_for(png), self.to_text().as_bytes())
            .map_err(|error| error.to_string())
    }

    /// `tile` (straight RGBA8, the material at its own size) as the layer
    /// it pastes on a `size` canvas: scaled by its ratio, then repeated
    /// over the canvas or put in its middle (shrunk to fit if it is
    /// still larger).
    pub(crate) fn paste_at(
        &self,
        tile: &RasterTile2D,
        size: [u32; 2],
        at: Option<[f32; 2]>,
    ) -> Option<RasterTile2D> {
        let (w, h) = (tile.width(), tile.height());
        if w == 0
            || h == 0
            || size.contains(&0)
            || !self.scale.is_finite()
            || tile.format() != PixelFormat::Rgba8
        {
            return None;
        }
        let ratio = self.scale.clamp(0.01, 10.);
        if (ratio - 1.).abs() < 1e-4 {
            return if self.tile {
                crate::materials::tiled(tile, size)
            } else {
                crate::materials::placed(tile, size, at)
            };
        }
        // Compute the repeat or the fitted bounds without allocating the
        // oversized repeat. A 2048 square at 1000% must still fit on a phone.
        let bytes = tile.bytes()?;
        let dim = [w, h].map(|v| (v as f64 * f64::from(ratio)).round().max(1.0));
        let fit = if self.tile {
            1.0
        } else {
            (f64::from(size[0]) / dim[0])
                .min(f64::from(size[1]) / dim[1])
                .min(1.0)
        };
        let [nw, nh] = dim.map(|d| ((d * fit).round() as u32).max(1));
        let center = at.unwrap_or(size.map(|x| x as f32 * 0.5));
        if center.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let coord = |n: u32, from: u32, window: u32, c: f32| {
            let offset = if self.tile {
                0
            } else {
                i64::from(n.saturating_sub(window) / 2)
                    + (c.clamp(-(n as f32), 2. * n as f32) - n as f32 * 0.5).round() as i64
            };
            let begin = offset.clamp(0, i64::from(n)) as u32;
            let end = if self.tile {
                n
            } else {
                (offset + i64::from(window)).clamp(0, i64::from(n)) as u32
            };
            let sample = move |v: u32| {
                let v = (i64::from(v) - offset) as u32 % window;
                ((v as f32 + 0.5) * (from as f32 / window as f32) - 0.5)
                    .clamp(0., (from - 1) as f32)
            };
            (begin..end, sample)
        };
        let (xs, px) = coord(size[0], w, nw, center[0]);
        let (ys, py) = coord(size[1], h, nh, center[1]);
        let len = (size[0] as usize)
            .checked_mul(size[1] as usize)?
            .checked_mul(4)?;
        let mut out = vec![0u8; len];
        let get = |x: u32, y: u32, c: usize| {
            f32::from(bytes[((y as usize * w as usize + x as usize) * 4) + c])
        };
        for y in ys {
            let sy = py(y);
            for x in xs.clone() {
                let sx = px(x);
                let (x0, y0) = (sx.floor() as u32, sy.floor() as u32);
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
                // Colors weighed by their alpha, so a clear edge does not
                // darken.
                let mut sum = [0.0_f32; 4];
                for (px, py, weight) in [
                    (x0, y0, (1.0 - fx) * (1.0 - fy)),
                    (x1, y0, fx * (1.0 - fy)),
                    (x0, y1, (1.0 - fx) * fy),
                    (x1, y1, fx * fy),
                ] {
                    let a = get(px, py, 3) * weight;
                    for (c, part) in sum.iter_mut().take(3).enumerate() {
                        *part += get(px, py, c) * a;
                    }
                    sum[3] += a;
                }
                let at = (y as usize * size[0] as usize + x as usize) * 4;
                if sum[3] > 0.0 {
                    for c in 0..3 {
                        out[at + c] = (sum[c] / sum[3]).round().clamp(0.0, 255.0) as u8;
                    }
                }
                out[at + 3] = sum[3].round().clamp(0.0, 255.0) as u8;
            }
        }

        RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, out).ok()
    }
}

/// Pictures shared by brush presets. A second tip is available by hash
/// like a paper, without showing it among the texture choices.
struct Registered {
    name: String,
    hash: ContentHash,
    picture: BrushPicture,
    paper: bool,
    shared: bool,
}

fn papers_lock() -> &'static RwLock<Vec<Registered>> {
    static PAPERS: RwLock<Vec<Registered>> = RwLock::new(Vec::new());
    &PAPERS
}

fn free_name(pictures: &[Registered], name: &str, paper: bool) -> String {
    let mut label = name.to_owned();
    let mut n = 2;
    while pictures.iter().any(|p| p.name == label && p.paper == paper) {
        label = format!("{name} {n}");
        n += 1;
    }
    label
}

fn register(name: &str, picture: BrushPicture, paper: bool) -> ContentHash {
    let hash = picture.hash();
    let mut pictures = papers_lock()
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(at) = pictures
        .iter()
        .position(|p| p.name == name && p.paper == paper)
    {
        if pictures[at].hash == hash {
            return hash;
        }
        // A material can replace another by name, but brushes retain
        // coverage by hash. Keep the shared image under a free label.
        if pictures[at].shared {
            pictures[at].name = free_name(&pictures, name, paper);
        } else {
            pictures.remove(at);
        }
    }
    pictures.push(Registered {
        name: name.to_owned(),
        hash,
        picture,
        paper,
        shared: false,
    });
    hash
}

/// Bring a paper or dual tip in from its PNG, converting once from
/// encoded bytes to the coverage hash a live brush and vector line use.
pub(crate) fn register_brush_picture(name: &str, png: &[u8], paper: bool) -> Option<ContentHash> {
    let tile = sue_io::decode_png(png).ok()?.tile;
    let shape = crate::brush::TipShape::from_imported_rgba(
        name,
        tile.bytes()?,
        tile.width(),
        tile.height(),
    )?;
    let mut picture = BrushPicture::of_shape(&shape)?;
    if paper && tile.width() != tile.height() {
        // Tip padding centers a stamp. Keeping it in a repeating paper
        // would add a blank stripe between every pair of tiles.
        let side = shape.side;
        let long = tile.width().max(tile.height());
        let scaled = |n: u32| {
            ((u64::from(n) * u64::from(side) + u64::from(long / 2)) / u64::from(long)).max(1) as u32
        };
        let (width, height) = (scaled(tile.width()), scaled(tile.height()));
        let (x, y) = ((side - width) / 2, (side - height) / 2);
        let coverage = (y..y + height)
            .flat_map(|row| {
                let at = (row * side + x) as usize;
                picture.coverage[at..at + width as usize].iter().copied()
            })
            .collect();
        picture = BrushPicture {
            width,
            height,
            coverage,
            rgb: None,
        };
    }
    Some(register(name, picture, paper))
}

/// Shared papers and dual stamps already have their engine coverage.
/// Never replace a user's material with the same display name.
pub(crate) fn install_brush_picture(
    name: &str,
    hash: ContentHash,
    picture: &BrushPicture,
    paper: bool,
) {
    let mut pictures = papers_lock()
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = pictures
        .iter_mut()
        .find(|p| p.hash == hash && p.paper == paper)
    {
        entry.shared = true;
        return;
    }
    let label = free_name(&pictures, name, paper);
    pictures.push(Registered {
        name: label,
        hash,
        picture: picture.clone(),
        paper,
        shared: true,
    });
}

/// Brush resources live beside the ordinary materials, separate from
/// the primary tips the palette offers.
pub(crate) fn brush_pictures(folder: &Path, paper: bool) -> PathBuf {
    folder
        .join("brush-pictures")
        .join(if paper { "paper" } else { "dual" })
}

/// Makes the picture `pixels` (straight RGBA8, `width` by `height`) a
/// paper brushes can lay, named `name` (a paper of that name is
/// replaced). Returns its hash.
pub(crate) fn register_paper(
    name: &str,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Option<ContentHash> {
    let shape = crate::brush::TipShape::from_rgba(name, pixels, width, height)?;
    Some(register(name, BrushPicture::of_shape(&shape)?, true))
}

/// Every paper registered from materials: its name and hash.
pub(crate) fn papers() -> Vec<(String, ContentHash)> {
    papers_lock()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|entry| entry.paper)
        .map(|entry| (entry.name.clone(), entry.hash))
        .collect()
}

/// The registered paper or second tip whose hash is `hash`.
pub(crate) fn paper(hash: &ContentHash) -> Option<BrushPicture> {
    papers_lock()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|entry| entry.hash == *hash)
        .map(|entry| entry.picture.clone())
}

/// Registers as papers the materials in `folder` (a materials location)
/// whose settings say so. Returns how many.
pub(crate) fn load_papers(folder: &Path) -> usize {
    let mut found = 0;
    for paper in [true, false] {
        let Ok(entries) = sue_platform::list_dir(&brush_pictures(folder, paper), true) else {
            continue;
        };
        for path in entries.into_iter().map(|entry| entry.path) {
            if path.extension().and_then(|s| s.to_str()) == Some("png")
                && let Some(name) = path.file_stem().and_then(|s| s.to_str())
                && let Ok(bytes) = sue_platform::fs::read(&path)
                && register_brush_picture(name, &bytes, paper).is_some()
            {
                found += usize::from(paper);
            }
        }
    }
    for keep in Keep::ALL {
        let Ok(entries) = sue_platform::list_dir(&folder.join(keep.dir()), true) else {
            continue;
        };
        for path in entries.into_iter().map(|entry| entry.path) {
            if path.extension().and_then(|e| e.to_str()) != Some(EXTENSION) {
                continue;
            }
            let png = path.with_extension("png");
            let paper = MaterialProps::read(&png).is_some_and(|props| props.paper);
            let name = png
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            if paper
                && let Some(decoded) = sue_platform::fs::read(&png)
                    .ok()
                    .and_then(|bytes| sue_io::decode_png(&bytes).ok())
                && let Some(bytes) = decoded.tile.bytes()
                && register_paper(&name, bytes, decoded.tile.width(), decoded.tile.height())
                    .is_some()
            {
                found += 1;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_sut_paper_repeats_without_padded_rows() {
        let ink = [0, 0, 0, 88].repeat(18);
        let png = sue_io::encode_png_rgba(9, 2, &ink).unwrap();
        let id = register_brush_picture("fine weave", &png, true).unwrap();
        let texture = paper(&id).unwrap();
        assert_eq!((texture.width, texture.height), (9, 2));
        assert!(texture.coverage.iter().all(|sample| *sample == 88));
        let tip = register_brush_picture("fine detail", &png, false).unwrap();
        assert_eq!(paper(&tip).unwrap().height, 9);
        assert!(!papers().iter().any(|(name, _)| name == "fine detail"));
    }

    #[test]
    fn the_settings_file_round_trips_and_keeps_what_it_does_not_know() {
        let props = MaterialProps {
            scale: 0.5,
            tile: true,
            order: Order::Top,
            paper: true,
            unknown: vec!["glow\t3".to_owned()],
        };
        let text = props.to_text();
        assert!(text.starts_with(HEADER));
        assert_eq!(MaterialProps::from_text(&text), props);
        assert_eq!(MaterialProps::from_text(""), MaterialProps::default());
    }

    #[test]
    fn pasting_scales_then_tiles_or_centers() {
        let mut bytes = vec![0_u8; 8 * 8 * 4];
        for p in bytes.chunks_mut(4) {
            p.copy_from_slice(&[10, 20, 30, 255]);
        }
        let tile = RasterTile2D::from_bytes(8, 8, PixelFormat::Rgba8, bytes).unwrap();
        let half = MaterialProps {
            scale: 0.5,
            ..MaterialProps::default()
        }
        .paste_at(&tile, [4, 4], None)
        .unwrap();
        assert_eq!((half.width(), half.height()), (4, 4));
        assert_eq!(&half.bytes().unwrap()[..4], &[10, 20, 30, 255]);
        let alpha = |r: &RasterTile2D, x: u32, y: u32| {
            r.bytes().unwrap()[((y * r.width() + x) * 4 + 3) as usize]
        };
        let tiled = MaterialProps {
            scale: 0.5,
            tile: true,
            ..MaterialProps::default()
        }
        .paste_at(&tile, [20, 20], None)
        .unwrap();
        assert!(
            (0..20).all(|x| alpha(&tiled, x, 19) == 255),
            "covers the canvas"
        );
        let once = MaterialProps {
            scale: 0.5,
            ..MaterialProps::default()
        }
        .paste_at(&tile, [20, 20], None)
        .unwrap();
        assert_eq!(alpha(&once, 10, 10), 255);
        assert_eq!(alpha(&once, 2, 2), 0, "once, in the middle");
    }

    #[test]
    fn scaled_drop_keeps_its_target_and_clips_the_repeat_to_the_page() {
        let stamp = RasterTile2D::from_bytes(
            2,
            1,
            PixelFormat::Rgba8,
            vec![30, 80, 70, 255, 10, 10, 10, 0],
        )
        .unwrap();
        let props = MaterialProps {
            scale: 2.,
            ..MaterialProps::default()
        };
        let result = props.paste_at(&stamp, [16, 12], Some([4., 8.])).unwrap();
        let pixel =
            |x: usize, y: usize| &result.bytes().unwrap()[(y * 16 + x) * 4..(y * 16 + x + 1) * 4];
        assert_eq!(pixel(2, 7), [30, 80, 70, 255]);
        assert_eq!(pixel(3, 8), [30, 80, 70, 191]);
        assert_eq!(pixel(7, 6), [0; 4]);
        let repeated = MaterialProps {
            tile: true,
            ..props
        };
        let result = repeated.paste_at(&stamp, [12, 4], Some([6., 3.])).unwrap();
        let bytes = result.bytes().unwrap();
        assert_eq!(&bytes[..16], &bytes[16..32]);
        assert_eq!(&bytes[..16], &bytes[48..64]);
        assert_eq!(&bytes[..4], &[30, 80, 70, 255]);
        let large =
            RasterTile2D::from_bytes(2048, 2048, PixelFormat::Rgba8, vec![160; 2048 * 2048 * 4])
                .unwrap();
        for tile in [true, false] {
            let props = MaterialProps {
                tile,
                scale: 10.,
                ..MaterialProps::default()
            };
            let small = props.paste_at(&large, [8, 8], None).unwrap();
            assert_eq!(small.bytes().unwrap(), &[160; 256]);
        }
    }

    #[test]
    fn a_paper_registers_by_name_and_is_found_by_hash() {
        let mut bytes = vec![255_u8; 16 * 16 * 4];
        for (i, p) in bytes.chunks_mut(4).enumerate() {
            let v = if i % 3 == 0 { 0 } else { 255 };
            p[..3].copy_from_slice(&[v, v, v]);
        }
        let hash = register_paper("test weave", &bytes, 16, 16).expect("a paper");
        assert!(
            papers()
                .iter()
                .any(|(name, h)| name == "test weave" && *h == hash)
        );
        assert!(paper(&hash).is_some());
    }
}
