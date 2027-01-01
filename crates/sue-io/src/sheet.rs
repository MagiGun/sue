//! Sprite sheets: the frames of an animation laid out in one picture,
//! the JSON that says where each of them is, and a sheet cut into cells
//! again.
//!
//! Every box is in pixels of the sheet, as it was enlarged. The JSON has
//! the shape game engines and packing tools commonly read: `frames` (a
//! list, or one entry a name) with `frame`, `spriteSourceSize`,
//! `sourceSize` and `duration`, and `meta` with the sheet's size, its
//! scale and the `frameTags`.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use crate::ase::Play;

mod cut;
#[cfg(test)]
mod tests;

pub use cut::{Cells, Grid};

/// The most pixels a sheet has.
pub const MOST_PIXELS: u64 = 1 << 27;
/// The longest side of a sheet.
pub const LONGEST: u32 = 65_535;
/// The most a frame is enlarged.
pub const MOST_SCALE: u32 = 16;

/// How the frames lie on the sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Side by side in one row.
    #[default]
    Row,
    /// Below each other in one column.
    Column,
    /// In rows of this many.
    Grid(u32),
    /// As tightly as they go, in no order.
    Packed,
}

/// How a sheet is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How the frames lie.
    pub layout: Layout,
    /// Clear pixels round all of them, not enlarged.
    pub outside: u32,
    /// Clear pixels between two of them, not enlarged.
    pub between: u32,
    /// Without the clear pixels round each drawing.
    pub trim: bool,
    /// Frames that look the same share one place.
    pub merge: bool,
    /// How many pixels wide and high each pixel becomes.
    pub scale: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            layout: Layout::Row,
            outside: 0,
            between: 0,
            trim: false,
            merge: false,
            scale: 1,
        }
    }
}

/// What keeps a sheet from being made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// There is nothing to lay out.
    Empty,
    /// It would be larger than a sheet can be: its width and height, or
    /// zeros when it is not even known.
    TooLarge([u64; 2]),
}

/// Where a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// On the sheet: x, y, width and height.
    pub on_sheet: [u32; 4],
    /// Its part of the whole frame: x, y, width and height.
    pub in_frame: [u32; 4],
    /// The whole frame's width and height.
    pub whole: [u32; 2],
    /// Clear pixels were taken off.
    pub trimmed: bool,
}

/// A finished sheet.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// Width and height.
    pub size: [u32; 2],
    /// Straight RGBA.
    pub rgba: Vec<u8>,
    /// Where the frames are, in the order they were added.
    pub places: Vec<Place>,
    /// How much they were enlarged.
    pub scale: u32,
}

/// A drawing on the sheet, as it was before it was enlarged.
struct Image {
    size: [u32; 2],
    rgba: Vec<u8>,
    row: u32,
}

/// A frame of the animation: its drawing and the part of it that is kept.
struct Shot {
    image: usize,
    inside: [u32; 2],
    whole: [u32; 2],
}

/// Makes a sheet, a frame at a time: only what goes on the sheet is kept.
pub struct Maker {
    settings: Settings,
    images: Vec<Image>,
    shots: Vec<Shot>,
    known: HashMap<u64, Vec<usize>>,
    pixels: u64,
}

impl Maker {
    /// Nothing yet.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        let scale = settings.scale.clamp(1, MOST_SCALE);
        Self {
            settings: Settings { scale, ..settings },
            images: Vec::new(),
            shots: Vec::new(),
            known: HashMap::new(),
            pixels: 0,
        }
    }

    /// Adds a frame of straight RGBA to the rows from `row` on: frames of
    /// another `row` begin a new one.
    ///
    /// # Errors
    /// More pixels than a sheet can have.
    pub fn add(&mut self, row: u32, size: [u32; 2], rgba: &[u8]) -> Result<(), Trouble> {
        let rect = if self.settings.trim {
            filled(size, rgba)
        } else {
            [0, 0, size[0], size[1]]
        };
        let [x, y, width, height] = rect;
        let mut cut = Vec::new();
        if rect == [0, 0, size[0], size[1]] {
            cut.extend_from_slice(rgba);
        } else {
            for line in y..y + height {
                let from = (line as usize * size[0] as usize + x as usize) * 4;
                let to = from + width as usize * 4;
                cut.extend_from_slice(rgba.get(from..to).unwrap_or_default());
            }
        }
        cut.resize(width as usize * height as usize * 4, 0);
        let mut hasher = DefaultHasher::new();
        ([width, height], &cut).hash(&mut hasher);
        let key = hasher.finish();
        let same = self.settings.merge.then(|| self.known.get(&key)).flatten();
        let same = same.and_then(|list| {
            let images = &self.images;
            list.iter()
                .find(|at| images[**at].size == [width, height] && images[**at].rgba == cut)
                .copied()
        });
        let image = if let Some(image) = same {
            image
        } else {
            self.pixels += u64::from(width) * u64::from(height);
            if self.pixels * u64::from(self.settings.scale).pow(2) > MOST_PIXELS {
                return Err(Trouble::TooLarge([0, 0]));
            }
            self.images.push(Image {
                size: [width, height],
                rgba: cut,
                row,
            });
            self.known
                .entry(key)
                .or_default()
                .push(self.images.len() - 1);
            self.images.len() - 1
        };
        self.shots.push(Shot {
            image,
            inside: [x, y],
            whole: size,
        });
        Ok(())
    }

    /// The sheet.
    ///
    /// # Errors
    /// No frames, or more pixels than a sheet can have.
    pub fn finish(self) -> Result<Sheet, Trouble> {
        if self.images.is_empty() {
            return Err(Trouble::Empty);
        }
        let Settings {
            layout,
            outside,
            between,
            scale,
            ..
        } = self.settings;
        let sizes: Vec<[u64; 2]> = self
            .images
            .iter()
            .map(|image| image.size.map(|side| u64::from(side) * u64::from(scale)))
            .collect();
        let gap = u64::from(between);
        let (spots, size) = match layout {
            Layout::Packed => pack(&sizes, gap),
            _ => {
                let across = match layout {
                    Layout::Column => 1,
                    Layout::Grid(count) => count.max(1) as usize,
                    _ => usize::MAX,
                };
                let rows = self.images.iter().map(|image| image.row);
                rank(&sizes, rows, across, layout == Layout::Column, gap)
            }
        };
        let size = size.map(|side| side + 2 * u64::from(outside));
        if size.iter().any(|side| *side > u64::from(LONGEST)) || size[0] * size[1] > MOST_PIXELS {
            return Err(Trouble::TooLarge(size));
        }
        let size = size.map(|side| side as u32);
        let mut rgba = vec![0; size[0] as usize * size[1] as usize * 4];
        let spots: Vec<[u32; 2]> = spots
            .into_iter()
            .map(|spot| spot.map(|at| at as u32 + outside))
            .collect();
        for (image, spot) in self.images.iter().zip(&spots) {
            enlarge(image, scale as usize, *spot, size[0] as usize, &mut rgba);
        }
        let places = self
            .shots
            .iter()
            .map(|shot| {
                let image = &self.images[shot.image];
                let [width, height] = image.size.map(|side| side * scale);
                let [x, y] = spots[shot.image];
                let [left, top] = shot.inside.map(|at| at * scale);
                let whole = shot.whole.map(|side| side * scale);
                Place {
                    on_sheet: [x, y, width, height],
                    in_frame: [left, top, width, height],
                    whole,
                    trimmed: whole != [width, height],
                }
            })
            .collect();
        Ok(Sheet {
            size,
            rgba,
            places,
            scale,
        })
    }
}

/// The smallest box round what is not clear in straight RGBA. A picture
/// with nothing on it keeps one pixel.
fn filled([width, height]: [u32; 2], rgba: &[u8]) -> [u32; 4] {
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (y, line) in rgba.chunks_exact(width.max(1) as usize * 4).enumerate() {
        let solid = |pixel: &[u8]| pixel[3] > 0;
        let Some(first) = line.chunks_exact(4).position(solid) else {
            continue;
        };
        let last = line.chunks_exact(4).rposition(solid).unwrap_or(first);
        left = left.min(first as u32);
        right = right.max(last as u32 + 1);
        top = top.min(y as u32);
        bottom = y as u32 + 1;
    }
    if right == 0 {
        return [0, 0, width.min(1), height.min(1)];
    }
    [left, top, right - left, bottom - top]
}

/// Rows of `across`, each cell as large as the largest drawing. A new
/// `row` starts a new row, or a new column with `down`.
fn rank(
    sizes: &[[u64; 2]],
    rows: impl Iterator<Item = u32>,
    across: usize,
    down: bool,
    gap: u64,
) -> (Vec<[u64; 2]>, [u64; 2]) {
    let cell = sizes.iter().fold([0, 0], |most: [u64; 2], size| {
        [most[0].max(size[0]), most[1].max(size[1])]
    });
    let (mut at, mut line, mut before) = (0, 0, None);
    let mut used = [0, 0];
    let spots = rows
        .map(|row| {
            let other = before.is_some_and(|before| before != row);
            // In a column the next row of frames stands beside it.
            if other || (!down && at == across) {
                at = 0;
                line += 1;
            }
            before = Some(row);
            let place = if down { [line, at] } else { [at, line] };
            at += 1;
            used = [used[0].max(place[0] + 1), used[1].max(place[1] + 1)];
            [0, 1].map(|axis| place[axis] as u64 * (cell[axis] + gap))
        })
        .collect();
    let size = [0, 1].map(|axis| used[axis] as u64 * (cell[axis] + gap) - gap);
    (spots, size)
}

/// Packs boxes along a skyline, the highest first, and keeps the width
/// that leaves the least free, the squarest of equals.
fn pack(sizes: &[[u64; 2]], gap: u64) -> (Vec<[u64; 2]>, [u64; 2]) {
    let widest = sizes.iter().map(|size| size[0]).max().unwrap_or(1);
    let area: u64 = sizes
        .iter()
        .map(|size| (size[0] + gap) * (size[1] + gap))
        .sum();
    let side = area.isqrt().max(1);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|at| {
        (
            std::cmp::Reverse(sizes[*at][1]),
            std::cmp::Reverse(sizes[*at][0]),
        )
    });
    // A few widths about the square's; fewer for very many frames.
    let tries = if sizes.len() > 2000 { 4 } else { 24 };
    let mut best: Option<(u64, u64, Vec<[u64; 2]>, [u64; 2])> = None;
    for step in 0..=tries {
        let width = (side * (16 + step) / 16).max(widest);
        let (spots, size) = skyline(sizes, &order, width, gap);
        let score = (size[0] * size[1], size[0].max(size[1]));
        if best.as_ref().is_none_or(|best| score < (best.0, best.1)) {
            best = Some((score.0, score.1, spots, size));
        }
    }
    best.map_or((Vec::new(), [0, 0]), |best| (best.2, best.3))
}

/// Each box in its turn where its lower edge comes out highest on the
/// sheet, the leftmost of equals.
fn skyline(sizes: &[[u64; 2]], order: &[usize], width: u64, gap: u64) -> (Vec<[u64; 2]>, [u64; 2]) {
    // Where the line of what is taken changes: from x on it is at y.
    let mut line: Vec<[u64; 2]> = vec![[0, 0]];
    let mut spots = vec![[0, 0]; sizes.len()];
    let mut size = [0, 0];
    for &at in order {
        let [wide, high] = sizes[at];
        let mut best: Option<([u64; 2], usize)> = None;
        for (index, [x, _]) in line.iter().enumerate() {
            if x + wide > width {
                break;
            }
            let under = line[index..]
                .iter()
                .take_while(|part| part[0] < x + wide + gap);
            let y = under.map(|part| part[1]).max().unwrap_or(0);
            if best.is_none_or(|(spot, _)| y < spot[1]) {
                best = Some(([*x, y], index));
            }
        }
        // `width` holds the widest, so the line's start always does.
        let ([x, y], index) =
            best.unwrap_or(([0, line.iter().map(|p| p[1]).max().unwrap_or(0)], 0));
        spots[at] = [x, y];
        size = [size[0].max(x + wide), size[1].max(y + high)];
        let end = x + wide + gap;
        let covered = line[index..]
            .iter()
            .take_while(|part| part[0] < end)
            .count();
        let after = line[index + covered - 1][1];
        let mut new = vec![[x, y + high + gap]];
        let next = line.get(index + covered).map_or(u64::MAX, |part| part[0]);
        if end < next {
            new.push([end, after]);
        }
        line.splice(index..index + covered, new);
    }
    (spots, size)
}

/// Lays `image` on the sheet, each pixel `scale` wide and high.
fn enlarge(image: &Image, scale: usize, [x, y]: [u32; 2], width: usize, out: &mut [u8]) {
    let wide = image.size[0] as usize;
    if wide == 0 {
        return;
    }
    let mut line = Vec::with_capacity(wide * scale * 4);
    for (row, pixels) in image.rgba.chunks_exact(wide * 4).enumerate() {
        line.clear();
        for pixel in pixels.as_chunks::<4>().0 {
            for _ in 0..scale {
                line.extend_from_slice(pixel);
            }
        }
        for down in 0..scale {
            let at = ((y as usize + row * scale + down) * width + x as usize) * 4;
            out[at..at + line.len()].copy_from_slice(&line);
        }
    }
}

/// A tag for the JSON: its frames are counted from 0, both included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    /// Its name.
    pub name: String,
    /// The first frame.
    pub from: usize,
    /// The last frame.
    pub to: usize,
    /// How it plays.
    pub play: Play,
    /// How often; 0 for ever.
    pub repeat: u16,
}

/// What the JSON says besides the places.
#[derive(Clone, Debug, Default)]
pub struct About<'a> {
    /// The sheet's file name.
    pub image: &'a str,
    /// Each frame's name and how long it shows, in 1/1000 s.
    pub frames: &'a [(String, u32)],
    /// The animation's tags.
    pub tags: &'a [Tag],
    /// The layers that have a row each, in their order.
    pub layers: &'a [String],
    /// One entry a name rather than a list.
    pub by_name: bool,
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn boxed([x, y, w, h]: [u32; 4]) -> String {
    format!("{{ \"x\": {x}, \"y\": {y}, \"w\": {w}, \"h\": {h} }}")
}

fn sized([w, h]: [u32; 2]) -> String {
    format!("{{ \"w\": {w}, \"h\": {h} }}")
}

/// The JSON that goes beside `sheet`. Frames by name need each its own.
#[must_use]
pub fn json(sheet: &Sheet, about: &About<'_>) -> String {
    let (open, close) = if about.by_name {
        ('{', '}')
    } else {
        ('[', ']')
    };
    let mut out = format!("{{\n  \"frames\": {open}\n");
    let frames = sheet.places.iter().zip(about.frames);
    let count = sheet.places.len().min(about.frames.len());
    for (index, (place, (name, ms))) in frames.enumerate() {
        let name = quoted(name);
        if about.by_name {
            let _ = writeln!(out, "    {name}: {{");
        } else {
            let _ = writeln!(out, "    {{\n      \"filename\": {name},");
        }
        let _ = writeln!(
            out,
            "      \"frame\": {},\n      \"rotated\": false,\n      \"trimmed\": {},\n      \
             \"spriteSourceSize\": {},\n      \"sourceSize\": {},\n      \"duration\": {ms}",
            boxed(place.on_sheet),
            place.trimmed,
            boxed(place.in_frame),
            sized(place.whole),
        );
        let comma = if index + 1 < count { "," } else { "" };
        let _ = writeln!(out, "    }}{comma}");
    }
    let _ = writeln!(
        out,
        "  {close},\n  \"meta\": {{\n    \"app\": \"Sue\",\n    \"version\": {},\n    \
         \"image\": {},\n    \"format\": \"RGBA8888\",\n    \"size\": {},\n    \
         \"scale\": \"{}\",",
        quoted(env!("CARGO_PKG_VERSION")),
        quoted(about.image),
        sized(sheet.size),
        sheet.scale,
    );
    if !about.layers.is_empty() {
        let layers = about.layers.iter();
        let layers: Vec<String> = layers
            .map(|name| format!("      {{ \"name\": {} }}", quoted(name)))
            .collect();
        let _ = writeln!(out, "    \"layers\": [\n{}\n    ],", layers.join(",\n"));
    }
    let tags: Vec<String> = about
        .tags
        .iter()
        .map(|tag| {
            let repeat = match tag.repeat {
                0 => String::new(),
                count => format!(", \"repeat\": \"{count}\""),
            };
            format!(
                "      {{ \"name\": {}, \"from\": {}, \"to\": {}, \"direction\": {}{repeat} }}",
                quoted(&tag.name),
                tag.from,
                tag.to,
                quoted(tag.play.name()),
            )
        })
        .collect();
    let tags = match tags.join(",\n") {
        none if none.is_empty() => String::new(),
        tags => format!("\n{tags}\n    "),
    };
    let _ = writeln!(out, "    \"frameTags\": [{tags}]\n  }}\n}}");
    out
}
