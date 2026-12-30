//! Between what an OpenEXR file holds and what Sue paints on.

use std::collections::BTreeSet;

use sue_core::{PixelFormat, RasterTile2D};

use super::{Channel, EMPTY, File, Part, REC709, Samples, Window, on_cores, write};

/// A picture as Sue paints on it: straight sRGB layers, bottom first.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Width and height.
    pub size: [u32; 2],
    /// Its layers.
    pub layers: Vec<Layer>,
}

/// One layer of a [`Picture`].
#[derive(Clone, Debug)]
pub struct Layer {
    /// Its name in the file.
    pub name: String,
    /// Where its pixels start.
    pub offset: [i64; 2],
    /// Its pixels.
    pub tile: RasterTile2D,
    /// Whether it shows. Passes beside a finished picture do not, nor do
    /// channels that are not color.
    pub visible: bool,
}

/// The channels of one part that share the name before the last dot.
struct Group<'a> {
    part: &'a Part,
    name: String,
    /// Red, green, blue and alpha.
    color: Option<[&'a Samples; 3]>,
    alpha: Option<&'a Samples>,
    /// Everything else, under its whole name.
    other: Vec<(String, &'a Samples)>,
}

impl Group<'_> {
    /// Red, green, blue and alpha of a pixel as stored.
    fn at(&self, index: usize) -> [f32; 4] {
        let value = |samples: &Samples| {
            let value = samples.get(index);
            if value.is_nan() { 0.0 } else { value }
        };
        let [r, g, b] = self.color.map_or([0.0; 3], |color| color.map(value));
        [r, g, b, self.alpha.map_or(1.0, value)]
    }

    fn pixels(&self) -> usize {
        self.part.window.area()
    }

    /// Some renders leave the alpha of every pixel at zero. Their color is
    /// meant to be seen.
    fn solid(&self) -> bool {
        self.alpha.is_none()
            || (0..self.pixels()).all(|index| self.at(index)[3] <= 0.0)
                && (0..self.pixels()).any(|index| self.at(index)[..3] != [0.0; 3])
    }
}

/// Which of red, green, blue and alpha a channel is, or 4 for brightness.
fn slot(name: &str) -> Option<usize> {
    [
        ["r", "red"],
        ["g", "green"],
        ["b", "blue"],
        ["a", "alpha"],
        ["y", "y"],
    ]
    .iter()
    .position(|names| names.iter().any(|known| name.eq_ignore_ascii_case(known)))
}

/// The matrix from a file's own primaries to sRGB's, when they differ.
fn to_srgb(colors: Option<[[f32; 2]; 4]>) -> Option<[[f32; 3]; 3]> {
    let colors = colors?;
    let far = colors
        .as_flattened()
        .iter()
        .zip(REC709.as_flattened())
        .any(|(a, b)| (a - b).abs() > 0.001);
    if !far {
        return None;
    }
    let matrix = |[red, green, blue, white]: [[f32; 2]; 4]| {
        let at = |[x, y]: [f32; 2]| moxcms::Chromaticity::new(x, y);
        moxcms::ColorProfile::colorants_matrix(
            at(white).to_xyyb(),
            moxcms::ColorPrimaries {
                red: at(red),
                green: at(green),
                blue: at(blue),
            },
        )
    };
    let matrix = matrix(REC709).inverse().mat_mul(matrix(colors)).v;
    matrix
        .as_flattened()
        .iter()
        .all(|value| value.is_finite())
        .then(|| matrix.map(|row| row.map(|value| value as f32)))
}

/// Straight sRGB of a linear pixel multiplied by its alpha.
fn display([r, g, b, a]: [f32; 4], gain: f32, matrix: Option<&[[f32; 3]; 3]>) -> [f32; 4] {
    if a <= 0.0 {
        return [0.0; 4];
    }
    let mut rgb = [r, g, b].map(|value| value / a * gain);
    if let Some(matrix) = matrix {
        rgb = matrix.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]);
    }
    let [r, g, b] = rgb.map(|value| {
        if value <= 0.003_130_8 {
            (value * 12.92).max(0.0)
        } else {
            (1.055 * value.min(1.0).powf(1.0 / 2.4) - 0.055).min(1.0)
        }
    });
    [r, g, b, a.min(1.0)]
}

/// Linear light multiplied by its alpha, of a straight sRGB pixel.
#[must_use]
pub fn linear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let [r, g, b] = [r, g, b].map(|value| {
        let light = if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        };
        light * a
    });
    [r, g, b, a]
}

/// The pixels Sue paints on, 16 bits a channel, from straight sRGB. Every
/// layer read goes through here.
fn tile(window: Window, pixel: impl Fn(usize) -> [f32; 4] + Sync) -> Option<RasterTile2D> {
    let width = window.width as usize;
    let rows = on_cores((0..window.height as usize).collect(), |y| {
        (y * width..(y + 1) * width)
            .flat_map(|index| pixel(index).map(|value| (value * 65535.0).round() as u16))
            .collect::<Vec<u16>>()
    });
    let samples = rows.concat();
    RasterTile2D::from_samples16(window.width, window.height, PixelFormat::Rgba8, &samples).ok()
}

/// How dark each value of a channel that is not color is, 0 to 1: as it is
/// when it fits, from -1 to 1 when it is a direction, else from the
/// smallest to the largest value there is.
fn gray(samples: &Samples) -> Box<dyn Fn(usize) -> f32 + Sync + '_> {
    if let Samples::Uint(values) = samples {
        return numbers(|index| values[index], values.len());
    }
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for index in 0..samples.len() {
        let value = samples.get(index);
        if value.is_finite() {
            low = low.min(value);
            high = high.max(value);
        }
    }
    if (-1.001..0.0).contains(&low) && high <= 1.001 {
        (low, high) = (-1.0, 1.0);
    } else if low < 0.0 || high > 1.0 {
        (low, high) = (0..samples.len())
            .map(|index| samples.get(index))
            .filter(|value| value.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            });
    }
    let range = (high - low).max(f32::MIN_POSITIVE);
    Box::new(move |index| {
        let value = samples.get(index);
        if value.is_nan() {
            0.0
        } else {
            ((value - low) / range).clamp(0.0, 1.0)
        }
    })
}

/// Numbers that name things, each with a gray of its own. Zero is black.
fn numbers<'a>(
    number: impl Fn(usize) -> u32 + Sync + 'a,
    count: usize,
) -> Box<dyn Fn(usize) -> f32 + Sync + 'a> {
    let mut seen = BTreeSet::new();
    for index in 0..count {
        let id = number(index);
        if id != 0 && seen.len() <= 255 {
            seen.insert(id);
        }
    }
    let seen: Vec<u32> = seen.into_iter().collect();
    Box::new(move |index| {
        let id = number(index);
        if id == 0 {
            0.0
        } else if seen.len() > 255 {
            // More than there are grays: near numbers still look different.
            (id.wrapping_mul(0x9e37_79b9) >> 24).max(1) as f32 / 255.0
        } else {
            let place = seen.binary_search(&id).map_or(0, |place| place + 1);
            place as f32 / seen.len() as f32
        }
    })
}

impl File {
    fn groups(&self, name: &str) -> Vec<Group<'_>> {
        let mut groups: Vec<Group<'_>> = Vec::new();
        for part in &self.parts {
            let first = groups.len();
            let several = self.parts.len() > 1;
            let mut prefixes: Vec<&str> = Vec::new();
            for channel in &part.channels {
                let (prefix, last) = channel.name.rsplit_once('.').unwrap_or(("", &channel.name));
                let at = prefixes.iter().position(|known| *known == prefix);
                let at = at.unwrap_or_else(|| {
                    let inside =
                        prefix == part.name || prefix.starts_with(&(part.name.clone() + "."));
                    let name = match (part.name.as_str(), prefix) {
                        ("", "") => name.to_owned(),
                        (part, "") => part.to_owned(),
                        (_, prefix) if !several || inside || part.name.is_empty() => {
                            prefix.to_owned()
                        }
                        (part, prefix) => format!("{part}.{prefix}"),
                    };
                    groups.push(Group {
                        part,
                        name,
                        color: None,
                        alpha: None,
                        other: Vec::new(),
                    });
                    prefixes.push(prefix);
                    prefixes.len() - 1
                });
                let group = &mut groups[first + at];
                let whole = if several && !group.name.is_empty() && group.name != name {
                    format!("{}.{last}", group.name)
                } else {
                    channel.name.clone()
                };
                group.other.push((whole, &channel.samples));
            }
        }
        for group in &mut groups {
            let find = |wanted: usize| {
                group.other.iter().position(|(name, _)| {
                    slot(name.rsplit('.').next().unwrap_or_default()) == Some(wanted)
                })
            };
            let [Some(r), Some(g), Some(b)] =
                [0, 1, 2].map(find).map(|found| found.or_else(|| find(4)))
            else {
                continue;
            };
            let alpha = find(3);
            group.color = Some([r, g, b].map(|index| group.other[index].1));
            group.alpha = alpha.map(|index| group.other[index].1);
            let mut index = 0;
            group.other.retain(|_| {
                index += 1;
                ![Some(r), Some(g), Some(b), alpha].contains(&Some(index - 1))
            });
        }
        groups
    }

    /// The names Cryptomatte layers start with.
    fn mattes(&self) -> impl Iterator<Item = &str> {
        self.texts.iter().filter_map(|(key, value)| {
            (key.starts_with("cryptomatte/") && key.ends_with("/name")).then_some(value.as_str())
        })
    }

    /// The Cryptomatte `group` belongs to, and its place in it. The one
    /// without a number is only there to look at.
    fn matte(&self, group: &Group<'_>) -> Option<(&str, Option<u32>)> {
        self.mattes().find_map(|name| {
            let place = group.name.strip_prefix(name)?;
            match place {
                "" => Some((name, None)),
                place if place.bytes().all(|b| b.is_ascii_digit()) => {
                    Some((name, place.parse().ok()))
                }
                _ => None,
            }
        })
    }

    /// The brightest color there is, white being 1.
    #[must_use]
    pub fn brightest(&self) -> f32 {
        let mut brightest = 0.0_f32;
        for group in self.groups("") {
            if group.color.is_none() || self.matte(&group).is_some() {
                continue;
            }
            for index in 0..group.pixels() {
                let [r, g, b, a] = group.at(index);
                let alpha = if a > 0.01 { a } else { 1.0 };
                let value = r.max(g).max(b) / alpha;
                if value.is_finite() {
                    brightest = brightest.max(value);
                }
            }
        }
        brightest
    }

    /// The file as a picture. `name` is for a layer the file has no name
    /// for. `exposure` makes the colors lighter or darker, in stops.
    ///
    /// The finished picture is the lowest layer. When there is one, the
    /// passes above it are off.
    ///
    /// # Errors
    /// A file with nothing to see.
    pub fn picture(&self, name: &str, exposure: f32) -> Result<Picture, String> {
        let gain = exposure.exp2();
        let matrix = to_srgb(self.colors);
        let mut groups = self.groups(name);
        let finished = |group: &Group<'_>| {
            group.color.is_some()
                && (group.name == name || {
                    let last = group.name.rsplit('.').next().unwrap_or_default();
                    ["rgba", "rgb", "beauty", "combined", "composite"]
                        .iter()
                        .any(|known| last.eq_ignore_ascii_case(known))
                })
        };
        if let Some(found) = groups.iter().position(finished) {
            groups[..=found].rotate_right(1);
        }
        let complete = groups.first().is_some_and(finished);
        // Sue's own files say in which order their layers lie.
        if let Some((_, order)) = self.texts.iter().find(|(key, _)| key == ORDER) {
            let order: Vec<&str> = order.lines().collect();
            groups[usize::from(complete)..].sort_by_key(|group| {
                order
                    .iter()
                    .position(|name| *name == group.name)
                    .unwrap_or(usize::MAX)
            });
        }
        let (mut colors, mut grays) = (Vec::new(), Vec::new());
        let add = |layers: &mut Vec<Layer>,
                   name: &str,
                   window: Window,
                   visible: bool,
                   tile: Option<RasterTile2D>| {
            layers.extend(tile.map(|tile| Layer {
                name: name.to_owned(),
                offset: [
                    i64::from(window.x) - i64::from(self.window.x),
                    i64::from(window.y) - i64::from(self.window.y),
                ],
                tile,
                visible,
            }));
        };
        for group in &groups {
            let window = group.part.window;
            if let Some((matte, place)) = self.matte(group) {
                // The thing that covers most of a pixel comes first.
                if let (Some(0), Some([first, ..])) = (place, group.color) {
                    let id = |index: usize| first.get(index).to_bits();
                    let shade = numbers(id, group.pixels());
                    let tile = tile(window, |index| {
                        let gray = shade(index);
                        [gray, gray, gray, 1.0]
                    });
                    add(&mut grays, matte, window, false, tile);
                }
                continue;
            }
            if group.color.is_some() {
                let solid = group.solid();
                let visible = !complete || colors.is_empty();
                let tile = tile(window, |index| {
                    let [r, g, b, a] = group.at(index);
                    display(
                        [r, g, b, if solid { 1.0 } else { a }],
                        gain,
                        matrix.as_ref(),
                    )
                });
                add(&mut colors, &group.name, window, visible, tile);
            }
            for (name, samples) in &group.other {
                let shade = gray(samples);
                let tile = tile(window, |index| {
                    let gray = shade(index);
                    [gray, gray, gray, 1.0]
                });
                add(&mut grays, name, window, false, tile);
            }
        }
        // A file of nothing but depth or a mask still has something to show.
        if colors.is_empty()
            && let Some(first) = grays.first_mut()
        {
            first.visible = true;
        }
        colors.append(&mut grays);
        if colors.is_empty() {
            return Err(EMPTY.to_owned());
        }
        Ok(Picture {
            size: [self.window.width, self.window.height],
            layers: colors,
        })
    }

    /// What the file shows, on the whole of its picture.
    ///
    /// # Errors
    /// A file with nothing to see.
    pub fn flat(&self, exposure: f32) -> Result<RasterTile2D, String> {
        let picture = self.picture("", exposure)?;
        let [width, height] = picture.size;
        let mut out = vec![0.0_f32; self.window.area() * 4];
        for layer in picture.layers.iter().filter(|layer| layer.visible) {
            let row = layer.tile.width() as usize * 4;
            let samples = layer.tile.samples16().unwrap_or_default();
            for (y, row) in samples.chunks_exact(row).enumerate() {
                let y = y as i64 + layer.offset[1];
                for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                    let x = x as i64 + layer.offset[0];
                    if !(0..i64::from(width)).contains(&x) || !(0..i64::from(height)).contains(&y) {
                        continue;
                    }
                    let [r, g, b, a] = pixel.map(|value| f32::from(value) / 65535.0);
                    let at = (y as usize * width as usize + x as usize) * 4;
                    for (under, over) in out[at..at + 4].iter_mut().zip([r * a, g * a, b * a, a]) {
                        *under = over + *under * (1.0 - a);
                    }
                }
            }
        }
        let out = out.as_chunks::<4>().0;
        let flat = tile(self.window, |index| {
            let [r, g, b, a] = out[index];
            let [r, g, b] = [r, g, b].map(|value| if a > 0.0 { value / a } else { 0.0 });
            [r, g, b, a]
        });
        flat.ok_or_else(|| EMPTY.to_owned())
    }

    /// The same file with no side longer than `side`, to try an exposure
    /// on.
    #[must_use]
    pub fn small(&self, side: u32) -> Self {
        let step = self
            .window
            .width
            .max(self.window.height)
            .div_ceil(side)
            .max(1);
        let shrink = |part: &Part| {
            let from = part.window;
            let window = Window {
                x: (from.x - self.window.x).div_euclid(step as i32),
                y: (from.y - self.window.y).div_euclid(step as i32),
                width: from.width.div_ceil(step),
                height: from.height.div_ceil(step),
            };
            let average = |channel: &Channel| {
                let mean = |index: u32| {
                    let (x, y) = (index % window.width * step, index / window.width * step);
                    let (mut sum, mut count) = (0.0, 0.0);
                    for y in y..(y + step).min(from.height) {
                        for x in x..(x + step).min(from.width) {
                            let index = y as usize * from.width as usize + x as usize;
                            sum += channel.samples.get(index);
                            count += 1.0;
                        }
                    }
                    sum / count
                };
                Channel {
                    name: channel.name.clone(),
                    samples: Samples::Float((0..window.width * window.height).map(mean).collect()),
                }
            };
            Part {
                name: part.name.clone(),
                window,
                channels: part.channels.iter().map(average).collect(),
            }
        };
        Self {
            window: Window::of(
                self.window.width.div_ceil(step),
                self.window.height.div_ceil(step),
            ),
            parts: self.parts.iter().map(shrink).collect(),
            colors: self.colors,
            texts: self.texts.clone(),
            ..Self::default()
        }
    }
}

/// The text attribute with Sue's layers, one name on each line, the lowest
/// first. An OpenEXR file keeps its channels by their names.
pub const ORDER: &str = "sueLayers";

/// Red, green, blue and alpha of the layer `name` in 16-bit float, of
/// linear pixels multiplied by their alpha.
#[must_use]
pub fn color(name: &str, pixels: &[[f32; 4]]) -> Vec<Channel> {
    let dot = if name.is_empty() { "" } else { "." };
    (0..4)
        .map(|index| Channel {
            name: format!("{name}{dot}{}", ["R", "G", "B", "A"][index]),
            samples: Samples::half(pixels.iter().map(|pixel| pixel[index])),
        })
        .collect()
}

/// The pixels of `tile` as an OpenEXR file keeps them: linear light
/// multiplied by its alpha.
///
/// # Errors
/// A picture without pixels.
pub fn pixels(tile: &RasterTile2D) -> Result<Vec<[f32; 4]>, String> {
    if tile.fine().is_some()
        && tile.format() == PixelFormat::Rgba8
        && let Some(samples) = tile.samples16()
    {
        let light: Vec<f32> = (0..=u16::MAX)
            .map(|value| {
                let value = f32::from(value) / 65535.0;
                linear([value, value, value, 1.0])[0]
            })
            .collect();
        let samples = samples.as_chunks::<4>().0;
        let light = |&[r, g, b, a]: &[u16; 4]| {
            let a = f32::from(a) / 65535.0;
            let [r, g, b] = [r, g, b].map(|value| light[usize::from(value)] * a);
            [r, g, b, a]
        };
        return Ok(samples.iter().map(light).collect());
    }
    let bytes = tile.bytes().unwrap_or_default();
    // Each byte's light once. A picture has millions of them.
    let light: [f32; 256] = std::array::from_fn(|value| {
        let value = value as f32 / 255.0;
        linear([value, value, value, 1.0])[0]
    });
    let light = |[r, g, b, a]: [u8; 4]| {
        let a = f32::from(a) / 255.0;
        let [r, g, b] = [r, g, b].map(|value| light[usize::from(value)] * a);
        [r, g, b, a]
    };
    Ok(match tile.format() {
        PixelFormat::Rgba8 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(light)
            .collect(),
        PixelFormat::Gray8 => bytes.iter().map(|&g| light([g, g, g, 255])).collect(),
        PixelFormat::RgbaF32 => {
            let samples = tile.f32_samples().ok_or("the picture has no pixels")?;
            let samples = samples.as_chunks::<4>().0;
            samples.iter().copied().map(linear).collect()
        }
    })
}

/// `tile` as an OpenEXR file of one layer.
///
/// # Errors
/// A picture without pixels.
pub fn encode(tile: &RasterTile2D) -> Result<Vec<u8>, String> {
    let window = Window::of(tile.width(), tile.height());
    write(&File {
        window,
        parts: vec![Part {
            window,
            channels: color("", &pixels(tile)?),
            ..Part::default()
        }],
        colors: Some(REC709),
        ..File::default()
    })
}
