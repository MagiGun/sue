//! Two passes for registration. Only small geometry survives the first.
//! The second retains the fitted cels the importer needs, with shared
//! pixels for repeats. Cleanup alone needs only the second pass.

use std::path::{Path, PathBuf};

use sue_core::{PixelFormat, RasterTile2D};

use super::Options;
use super::pegs::{self, Marks, Pose};

// Only the retained RGBA canvases. Leave room for the open document,
// decoder, registration and cleanup to work on the next scan.
const REVIEW_BYTES: u64 = 512 << 20;

pub(super) struct Frame {
    pub name: String,
    pub tile: RasterTile2D,
    pub pose: Option<Pose>,
    pub dust: usize,
}

pub(in crate::studio::import_many) struct Review {
    pub(super) frames: Vec<Result<Frame, String>>,
    pub(super) fit: Option<Fit>,
    pub rejected: usize,
}

impl Review {
    pub fn approved(&self, skip: bool) -> bool {
        self.rejected < self.frames.len() && (self.rejected == 0 || skip)
    }

    pub fn pictures(&self) -> impl Iterator<Item = Result<(String, RasterTile2D), String>> + '_ {
        self.frames.iter().filter_map(|item| {
            let frame = item.as_ref().ok()?;
            Some(Ok((frame.name.clone(), frame.tile.clone())))
        })
    }
}

struct Sheet {
    size: [u32; 2],
    marks: Marks,
    pose: Pose,
}

/// One frame for the entire take, including all four corners of every
/// accepted scan. Never enlarge, crop or centre the sheets separately.
#[derive(Clone, Debug)]
pub(super) struct Fit {
    pub scale: f64,
    pub centres: Vec<[f64; 2]>,
    origin: [f64; 2],
    canvas: [u32; 2],
}

impl Fit {
    fn new(canvas: [u32; 2], sheets: &[Result<Sheet, String>]) -> Self {
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for sheet in sheets.iter().flatten() {
            let [w, h] = sheet.size.map(f64::from);
            for point in [[0., 0.], [w, 0.], [0., h], [w, h]] {
                let corner = sheet.pose.map(point);
                for i in 0..2 {
                    low[i] = low[i].min(corner[i]);
                    high[i] = high[i].max(corner[i]);
                }
            }
        }
        let low = low.map(|v| (v + 1e-7).floor());
        let high = high.map(|v| (v - 1e-7).ceil());
        let extent = [high[0] - low[0], high[1] - low[1]];
        let scale = (f64::from(canvas[0]) / extent[0])
            .min(f64::from(canvas[1]) / extent[1])
            .min(1.0);
        let origin = std::array::from_fn(|i| {
            ((f64::from(canvas[i]) - scale * extent[i]) / 2.0)
                .floor()
                .max(0.0)
                - scale * low[i]
        });
        let centres = sheets
            .first()
            .and_then(|item| item.as_ref().ok())
            .map(|sheet| {
                sheet
                    .marks
                    .holes
                    .iter()
                    .map(|hole| {
                        [
                            origin[0] + scale * hole.at[0],
                            origin[1] + scale * hole.at[1],
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            scale,
            centres,
            origin,
            canvas,
        }
    }

    fn place(&self, tile: RasterTile2D, pose: Pose) -> Result<RasterTile2D, String> {
        let size = [tile.width(), tile.height()];
        if size == self.canvas
            && self.scale == 1.0
            && self.origin == [0.0; 2]
            && pose.angle == 0.0
            && pose.shift == [0.0; 2]
        {
            return Ok(tile);
        }
        // Reduce with the normal area filter first so a narrow ink line
        // cannot fall between samples. Both resamplers respect alpha.
        let source = tile.bytes().ok_or_else(|| tr!("scan-format"))?;
        let reduced = size.map(|n| (f64::from(n) * self.scale).round().max(1.0) as u32);
        let small;
        let pixels = if reduced == size {
            source
        } else {
            small = crate::doc::resize_rgba(source, size, reduced);
            &small
        };
        let [w, h] = self.canvas;
        let mut out = RasterTile2D::new(w, h, PixelFormat::Rgba8).map_err(|e| crate::why(&e))?;
        let bytes = out.bytes_mut().ok_or_else(|| tr!("scan-format"))?;
        // Only three inverse evaluations per scan. Pixel centres are at
        // halves in both the detector and Sue's smooth sampler.
        let point = |x: f64, y: f64| {
            let at = pose.inverse([
                (x - self.origin[0]) / self.scale,
                (y - self.origin[1]) / self.scale,
            ]);
            [
                at[0] * f64::from(reduced[0]) / f64::from(size[0]),
                at[1] * f64::from(reduced[1]) / f64::from(size[1]),
            ]
        };
        let base = point(0.5, 0.5);
        let (right, down) = (point(1.5, 0.5), point(0.5, 1.5));
        let dx = [right[0] - base[0], right[1] - base[1]];
        let dy = [down[0] - base[0], down[1] - base[1]];
        let sampler = crate::transform::Interpolation::Smooth;
        for (y, row) in bytes.chunks_exact_mut(w as usize * 4).enumerate() {
            let mut sx = base[0] + y as f64 * dy[0];
            let mut sy = base[1] + y as f64 * dy[1];
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&sampler.sample(
                    &crate::transform::Source::new(pixels, reduced),
                    sx as f32,
                    sy as f32,
                ));
                sx += dx[0];
                sy += dx[1];
            }
        }
        Ok(out)
    }
}

/// For opaque scans only borrow the alpha byte for dust detection. The
/// original opacity and colour of every non-speck pixel survive exactly.
fn clean(
    tile: &mut RasterTile2D,
    marks: Option<&Marks>,
    options: Options,
) -> Result<usize, String> {
    if !(options.ink || options.dust || options.clear_pegs && marks.is_some()) {
        return Ok(0);
    }
    let (w, h) = (tile.width(), tile.height());
    let bytes = tile.bytes_mut().ok_or_else(|| tr!("scan-format"))?;
    let paper = options.paper.round().clamp(96.0, 255.0) as u32;
    if options.clear_pegs
        && let Some(marks) = marks
    {
        marks.clear(bytes, [w, h], paper);
    }
    let dust = if options.dust {
        options.speck.round().clamp(1.0, 8.0) as u32
    } else {
        0
    };
    if options.ink {
        // Key light paper to transparent and keep the grey antialiasing
        // as ink coverage. Preserve whatever transparency was there.
        for p in bytes.as_chunks_mut::<4>().0 {
            let ink = paper.saturating_sub(pegs::light(p));
            let alpha = ((u32::from(p[3]) * ink + paper / 2) / paper) as u8;
            p.copy_from_slice(&[0, 0, 0, alpha]);
        }
        return Ok(
            if dust > 0 && bytes.as_chunks::<4>().0.iter().any(|p| p[3] == 0) {
                crate::correct::remove_dust(bytes, w, h, [0, 0, w, h], dust)
            } else {
                0
            },
        );
    }
    if dust == 0 {
        return Ok(0);
    }
    let mut alpha = Vec::with_capacity(w as usize * h as usize);
    let mut paper_samples = [0_u64; 4];
    let mut clear = 0_u64;
    for p in bytes.as_chunks_mut::<4>().0 {
        alpha.push(p[3]);
        if p[3] == 0 {
            clear += 1;
        } else if pegs::light(p) >= paper {
            for (sum, value) in paper_samples[..3].iter_mut().zip(&p[..3]) {
                *sum += u64::from(*value);
            }
            paper_samples[3] += 1;
            p[3] = 0;
        }
    }
    let [r, g, b, n] = paper_samples;
    if n == 0 && clear == 0 {
        return Ok(0);
    }
    let (mask, count) = crate::correct::dust_mask(bytes, w, h, [0, 0, w, h], dust, true);
    let background = if n == 0 || clear > n {
        [0; 4]
    } else {
        [(r / n) as u8, (g / n) as u8, (b / n) as u8, 255]
    };
    for ((pixel, old), remove) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(alpha).zip(mask) {
        if remove == 0 {
            pixel[3] = old;
        } else {
            pixel.copy_from_slice(&background);
        }
    }
    Ok(count)
}

fn rgba(tile: &RasterTile2D) -> Result<[u32; 2], String> {
    if tile.format() != PixelFormat::Rgba8 {
        return Err(tr!("scan-format"));
    }
    Ok([tile.width(), tile.height()])
}

fn inspect(tile: &RasterTile2D, options: Options, first: Option<&Sheet>) -> Result<Sheet, String> {
    let size = rgba(tile)?;
    let marks = pegs::detect(tile, options.margin, options.depth.round() as u32)?;
    if let Some(first) = first
        && size
            .iter()
            .zip(first.size)
            .any(|(&a, b)| a.abs_diff(b) > b / 5)
    {
        return Err(tr!("scan-bad-match"));
    }
    let reference = first.map_or(&marks, |sheet| &sheet.marks);
    let pose = marks.align(reference, size)?;
    Ok(Sheet { size, marks, pose })
}

pub(super) fn prepare(
    paths: &[PathBuf],
    canvas: [u32; 2],
    options: Options,
    read: impl FnMut(&Path) -> Result<(String, RasterTile2D), String>,
    progress: impl FnMut(f32) -> bool,
) -> Result<Review, String> {
    prepare_with_limit(paths, canvas, options, REVIEW_BYTES, read, progress)
}

pub(super) fn prepare_with_limit(
    paths: &[PathBuf],
    canvas: [u32; 2],
    options: Options,
    limit: u64,
    mut read: impl FnMut(&Path) -> Result<(String, RasterTile2D), String>,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<Review, String> {
    if paths.is_empty() || paths.len() > 100_000 || canvas.contains(&0) {
        return Err(tr!("scan-invalid-size"));
    }
    // Every successful output, including a registered scan, is exactly
    // one canvas in RGBA8. Check it before decoding or allocating a tile.
    let frame_bytes = u64::from(canvas[0])
        .checked_mul(u64::from(canvas[1]))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|&bytes| bytes <= limit)
        .ok_or_else(|| tr!("scan-large-canvas", limit = limit >> 20))?;
    let mut remaining = limit;
    let mut sheets: Vec<Result<Sheet, String>> = Vec::new();
    let fit = if options.register {
        for (i, path) in paths.iter().enumerate() {
            if !progress(i as f32 / paths.len() as f32 * 0.4) {
                return Err(tr!("cancel"));
            }
            let first = sheets.first().and_then(|entry| entry.as_ref().ok());
            let result = read(path).and_then(|(_, tile)| inspect(&tile, options, first));
            if i == 0
                && let Err(why) = &result
            {
                return Err(tr!("scan-first-failed", reason = why));
            }
            sheets.push(result);
        }
        Some(Fit::new(canvas, &sheets))
    } else {
        None
    };
    let mut frames: Vec<Result<Frame, String>> = Vec::with_capacity(paths.len());
    let mut rejected = 0;
    for (i, path) in paths.iter().enumerate() {
        let fraction = i as f32 / paths.len() as f32;
        if !progress(if options.register {
            0.4 + 0.6 * fraction
        } else {
            fraction
        }) {
            return Err(tr!("cancel"));
        }
        let sheet = match sheets.get(i) {
            Some(Err(reason)) => {
                frames.push(Err(reason.clone()));
                rejected += 1;
                continue;
            }
            Some(Ok(sheet)) => Some(sheet),
            None => None,
        };
        let mut prepared = read(path).and_then(|(name, mut tile)| {
            let size = rgba(&tile)?;
            if let Some(sheet) = sheet
                && (size != sheet.size
                    || pegs::detect(&tile, options.margin, options.depth.round() as u32)?
                        != sheet.marks)
            {
                return Err(tr!("scan-changed"));
            }
            let dust = clean(&mut tile, sheet.map(|sheet| &sheet.marks), options)?;
            let tile = match (sheet, &fit) {
                (Some(sheet), Some(fit)) => fit.place(tile, sheet.pose)?,
                _ if size == canvas => tile,
                _ => crate::doc::fitted(&tile, canvas)
                    .ok_or_else(|| tr!("layer-not-pictures-size"))?,
            };
            Ok(Frame {
                name,
                tile,
                pose: sheet.map(|sheet| sheet.pose),
                dust,
            })
        });
        match &mut prepared {
            // Identical consecutive drawings share their retained pixels
            // even when the artist wants separate editable cels.
            Ok(frame) => {
                if let Some(Ok(last)) = frames.last()
                    && last.tile == frame.tile
                {
                    frame.tile = last.tile.clone();
                } else {
                    // Exhaustion must stop the review, not become a
                    // skippable rejection that silently shortens a take.
                    remaining = remaining
                        .checked_sub(frame_bytes)
                        .ok_or_else(|| tr!("scan-review-limit", limit = limit >> 20))?;
                }
            }
            Err(why) => {
                if i == 0 && options.register {
                    return Err(tr!("scan-first-failed", reason = why.as_str()));
                }
                rejected += 1;
            }
        }
        frames.push(prepared);
    }
    Ok(Review {
        frames,
        fit,
        rejected,
    })
}
