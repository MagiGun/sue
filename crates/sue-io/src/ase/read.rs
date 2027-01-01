//! Reading. Every length is checked against the bytes there are, and
//! every picture against what the whole file may unpack to, before memory
//! is taken for it.

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    Ase, Cel, FRAME_HEADER, FRAME_MAGIC, Frame, HEADER, Layer, MAGIC, MOST_BYTES, Mode, Note,
    PLAIN_MS, Play, Swatch, Tag, blend_of, chunk,
};
use crate::raster::ToSrgb;

/// The most colors a palette may have.
const MOST_COLORS: u32 = 1 << 16;

/// A place in the bytes of a file or of one chunk.
struct Bytes<'a> {
    bytes: &'a [u8],
    at: usize,
}

const SHORT: &str = "the Aseprite file ends too early";
const BROKEN: &str = "the Aseprite file is damaged";
const TOO_BIG: &str = "the Aseprite file unpacks to more than 1 GB";

impl<'a> Bytes<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(count).ok_or(SHORT)?;
        let out = self.bytes.get(self.at..end).ok_or(SHORT)?;
        self.at = end;
        Ok(out)
    }

    fn rest(&mut self) -> &'a [u8] {
        let out = self.bytes.get(self.at..).unwrap_or_default();
        self.at = self.bytes.len();
        out
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.array::<1>()?[0])
    }

    fn word(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn short(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.array()?))
    }

    fn dword(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn text(&mut self) -> Result<String, String> {
        let length = usize::from(self.word()?);
        Ok(String::from_utf8_lossy(self.take(length)?).into_owned())
    }
}

/// What the text and the color of a user data chunk belong to.
#[derive(Clone, Copy)]
enum Owner {
    /// Nothing Sue keeps them for.
    Other,
    Layer(usize),
    Cel(usize, usize),
    /// The next of these tags.
    Tag(usize),
    Slice,
}

/// The tiles of a tileset, as one column of pictures.
struct Tiles {
    id: u32,
    size: [u32; 2],
    count: u32,
    rgba: Arc<[u8]>,
    /// The tile number that shows nothing.
    empty: u32,
}

struct Reader {
    ase: Ase,
    /// The tileset of each layer, for tile layers.
    tilesets: Vec<Option<u32>>,
    tiles: Vec<Tiles>,
    left: usize,
    profile: Option<ToSrgb<u8>>,
    /// The palette as it stands now.
    palette: Vec<Swatch>,
    /// Its colors, converted from the file's profile.
    colors: Vec<[u8; 4]>,
    /// The drawing of each frame and layer so far, for linked cels.
    shown: HashMap<(usize, usize), usize>,
    /// The newer kind of palette was there, so the older ones are passed.
    newer: bool,
    layer_opacity: bool,
    group_blend: bool,
    layer_ids: bool,
}

/// Reads an Aseprite file.
///
/// # Errors
/// If the bytes are not one, are damaged or end early, or unpack to more
/// than Sue takes.
pub fn read(bytes: &[u8]) -> Result<Ase, String> {
    let mut file = Bytes::new(bytes);
    let mut head = Bytes::new(file.take(HEADER)?);
    head.dword()?;
    if head.word()? != MAGIC {
        return Err("this is not an Aseprite file".into());
    }
    let frames = head.word()?;
    let (width, height) = (u32::from(head.word()?), u32::from(head.word()?));
    if width == 0 || height == 0 || frames == 0 {
        return Err(BROKEN.into());
    }
    let mode = match head.word()? {
        32 => Mode::Rgba,
        16 => Mode::Gray,
        8 => Mode::Indexed,
        _ => return Err(BROKEN.into()),
    };
    let flags = head.dword()?;
    let speed = head.word()?;
    head.take(8)?;
    let clear = head.byte()?;
    head.take(5)?;
    let pixel = [head.byte()?, head.byte()?];
    let grid = [
        i32::from(head.short()?),
        i32::from(head.short()?),
        i32::from(head.word()?),
        i32::from(head.word()?),
    ];
    let mut reader = Reader {
        ase: Ase {
            width,
            height,
            mode,
            clear,
            grid,
            ..Ase::default()
        },
        tilesets: Vec::new(),
        tiles: Vec::new(),
        left: MOST_BYTES,
        profile: None,
        palette: Vec::new(),
        colors: Vec::new(),
        shown: HashMap::new(),
        newer: false,
        layer_opacity: flags & 1 != 0,
        group_blend: flags & 2 != 0,
        layer_ids: flags & 4 != 0,
    };
    // A ratio with a zero in it means square pixels.
    reader.ase.lost.wide_pixels = !pixel.contains(&0) && pixel[0] != pixel[1];
    for index in 0..usize::from(frames) {
        reader.frame(&mut file, index, speed)?;
    }
    // Tags stand in the first frame, before the others are counted.
    for tag in &mut reader.ase.tags {
        tag.to = tag.to.min(frames - 1);
        tag.from = tag.from.min(tag.to);
    }
    Ok(reader.ase)
}

impl Reader {
    fn frame(&mut self, file: &mut Bytes<'_>, index: usize, speed: u16) -> Result<(), String> {
        let start = file.at;
        let mut head = Bytes::new(file.take(FRAME_HEADER)?);
        let size = head.dword()? as usize;
        if head.word()? != FRAME_MAGIC {
            return Err(BROKEN.into());
        }
        let old_count = head.word()?;
        let ms = head.word()?;
        head.take(2)?;
        let count = match head.dword()? {
            0 => u32::from(old_count),
            count => count,
        };
        let ms = [ms, speed, PLAIN_MS]
            .into_iter()
            .find(|ms| *ms > 0)
            .unwrap_or(PLAIN_MS);
        self.ase.frames.push(Frame {
            ms,
            cels: Vec::new(),
        });
        let mut chunks = Vec::new();
        for _ in 0..count {
            let size = file.dword()? as usize;
            let kind = file.word()?;
            // The length counts itself and the kind.
            chunks.push((kind, file.take(size.checked_sub(6).ok_or(BROKEN)?)?));
        }
        // Programs may leave room after the last chunk.
        if let Some(end) = start.checked_add(size).filter(|end| *end > file.at) {
            file.take(end - file.at)?;
        }
        // The colors of a frame stand before its cels, whatever the order
        // of the chunks is.
        for (_, data) in chunks.iter().filter(|(kind, _)| *kind == chunk::PROFILE) {
            self.profile(data)?;
        }
        for (_, data) in chunks.iter().filter(|(kind, _)| *kind == chunk::PALETTE) {
            self.new_palette(data)?;
        }
        for (kind, data) in &chunks {
            if matches!(*kind, chunk::OLD_PALETTE | chunk::OLDER_PALETTE) && !self.newer {
                self.old_palette(data, *kind == chunk::OLDER_PALETTE)?;
            }
        }
        self.use_palette(index)?;
        let mut owner = Owner::Other;
        for (kind, data) in chunks {
            match kind {
                chunk::LAYER => {
                    self.layer(data)?;
                    owner = Owner::Layer(self.ase.layers.len() - 1);
                }
                chunk::CEL => {
                    let at = self.ase.frames[index].cels.len();
                    self.cel(data, index)?;
                    owner = if self.ase.frames[index].cels.len() > at {
                        Owner::Cel(index, at)
                    } else {
                        Owner::Other
                    };
                }
                chunk::CEL_EXTRA => {
                    let flags = Bytes::new(data).dword()?;
                    self.ase.lost.scaled |= flags & 1 != 0;
                }
                chunk::TAGS => {
                    let first = self.ase.tags.len();
                    self.tags(data)?;
                    owner = Owner::Tag(first);
                }
                chunk::USER_DATA => owner = self.user_data(data, owner)?,
                chunk::SLICE => {
                    self.keep(kind, data);
                    owner = Owner::Slice;
                }
                chunk::TILESET => {
                    self.tileset(data)?;
                    owner = Owner::Other;
                }
                chunk::MASK => self.ase.lost.mask = true,
                // What these name is kept elsewhere; the tiles that need
                // them say so themselves.
                chunk::EXTERNAL => owner = Owner::Other,
                chunk::PALETTE | chunk::OLD_PALETTE | chunk::OLDER_PALETTE => owner = Owner::Other,
                _ => {}
            }
        }
        Ok(())
    }

    /// Keeps a chunk as it is, to write it again.
    fn keep(&mut self, kind: u16, data: &[u8]) {
        // It came out of a chunk, so its length fits one.
        let size = u32::try_from(data.len() + 6).unwrap_or(u32::MAX);
        self.ase.slices.extend(size.to_le_bytes());
        self.ase.slices.extend(kind.to_le_bytes());
        self.ase.slices.extend(data);
    }

    /// Takes `width` by `height` pixels of `bytes` bytes from what the
    /// file may unpack to.
    fn charge(&mut self, width: u32, height: u32, bytes: usize) -> Result<usize, String> {
        let length = (width as usize)
            .checked_mul(height as usize)
            .and_then(|area| area.checked_mul(bytes))
            .filter(|length| *length <= self.left)
            .ok_or(TOO_BIG)?;
        self.left -= length;
        Ok(length)
    }

    /// Unpacks `data` into exactly `length` bytes.
    fn unpack(data: &[u8], length: usize) -> Result<Vec<u8>, String> {
        let out = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, length)
            .map_err(|_| BROKEN)?;
        if out.len() == length {
            Ok(out)
        } else {
            Err(BROKEN.into())
        }
    }

    fn profile(&mut self, data: &[u8]) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let kind = data.word()?;
        let flags = data.word()?;
        let gamma = data.dword()?;
        data.take(8)?;
        if kind == 2 {
            let length = data.dword()? as usize;
            self.profile = ToSrgb::new(data.take(length)?);
            self.ase.lost.profile |= self.profile.is_none();
        } else {
            // A gamma of its own instead of the usual curve.
            self.ase.lost.profile |= flags & 1 != 0 && gamma != 0;
        }
        Ok(())
    }

    fn new_palette(&mut self, data: &[u8]) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let size = data.dword()?;
        let (first, last) = (data.dword()?, data.dword()?);
        data.take(8)?;
        if size > MOST_COLORS || first > last || last >= size {
            return Err(BROKEN.into());
        }
        self.newer = true;
        self.palette.resize(size as usize, Swatch::default());
        for at in first..=last {
            let named = data.word()? & 1 != 0;
            let rgba = data.array()?;
            let name = if named { data.text()? } else { String::new() };
            self.palette[at as usize] = Swatch { rgba, name };
        }
        Ok(())
    }

    /// The older palettes: runs of colors, each after some to pass over.
    fn old_palette(&mut self, data: &[u8], small: bool) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let mut at = 0_usize;
        for _ in 0..data.word()? {
            at += usize::from(data.byte()?);
            let count = match data.byte()? {
                0 => 256,
                count => usize::from(count),
            };
            for _ in 0..count {
                let rgb: [u8; 3] = data.array()?;
                if at >= 256 {
                    return Err(BROKEN.into());
                }
                if self.palette.len() <= at {
                    let black = Swatch {
                        rgba: [0, 0, 0, 255],
                        name: String::new(),
                    };
                    self.palette.resize(at + 1, black);
                }
                // 0 to 63 in the oldest files.
                let [r, g, b] = rgb.map(|v| match small {
                    true => (u16::from(v.min(63)) * 255 / 63) as u8,
                    false => v,
                });
                self.palette[at].rgba = [r, g, b, 255];
                at += 1;
            }
        }
        Ok(())
    }

    /// Takes the palette as it stands for the cels of `frame`. The first
    /// one is the file's.
    fn use_palette(&mut self, frame: usize) -> Result<(), String> {
        let mut colors: Vec<u8> = self.palette.iter().flat_map(|swatch| swatch.rgba).collect();
        if let Some(profile) = &self.profile {
            profile.apply(&mut colors)?;
        }
        let colors = colors.as_chunks::<4>().0.to_vec();
        if frame == 0 || self.ase.palette.is_empty() {
            self.ase.palette = self.palette.clone();
            for (swatch, rgba) in self.ase.palette.iter_mut().zip(&colors) {
                swatch.rgba = *rgba;
            }
        } else {
            self.ase.lost.palettes |= colors != self.colors;
        }
        self.colors = colors;
        Ok(())
    }

    fn layer(&mut self, data: &[u8]) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let flags = data.word()?;
        let kind = data.word()?;
        let depth = data.word()?;
        data.take(4)?;
        let blend = blend_of(data.word()?);
        let opacity = data.byte()?;
        data.take(3)?;
        let name = data.text()?;
        let group = kind == 1;
        self.tilesets
            .push(if kind == 2 { Some(data.dword()?) } else { None });
        if self.layer_ids {
            // Its lasting id, which Sue has no use for.
            data.rest();
        }
        // A layer is at most one deeper than the one before, and deeper
        // than a layer that is no group never.
        let most = self
            .ase
            .layers
            .last()
            .map_or(0, |last| last.depth + u16::from(last.group));
        let (blend, opacity) = match (group, self.group_blend, self.layer_opacity) {
            (true, false, _) => (sue_model::BlendMode::Through, 255),
            (false, _, false) => (blend, 255),
            _ => (blend, opacity),
        };
        self.ase.layers.push(Layer {
            name,
            group,
            depth: depth.min(most),
            visible: flags & 1 != 0,
            editable: flags & 2 != 0,
            still: flags & 4 != 0,
            background: flags & 8 != 0,
            linked: flags & 16 != 0,
            open: flags & 32 == 0,
            reference: flags & 64 != 0,
            blend,
            opacity,
            note: Note::default(),
        });
        Ok(())
    }

    fn cel(&mut self, data: &[u8], frame: usize) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let layer = usize::from(data.word()?);
        let at = [i32::from(data.short()?), i32::from(data.short()?)];
        let opacity = data.byte()?;
        let kind = data.word()?;
        let order = data.short()?;
        data.take(5)?;
        let Some(background) = self
            .ase
            .layers
            .get(layer)
            .filter(|layer| !layer.group)
            .map(|layer| layer.background)
        else {
            return Err(BROKEN.into());
        };
        self.ase.lost.order |= order != 0;
        if self.shown.contains_key(&(frame, layer)) {
            // A layer shows one cel in a frame.
            return Ok(());
        }
        let drawing = match kind {
            0 | 2 => {
                let (width, height) = (u32::from(data.word()?), u32::from(data.word()?));
                let length = self.charge(width, height, self.ase.mode.bytes())?;
                let pixels = if kind == 0 {
                    data.take(length)?.to_vec()
                } else {
                    Self::unpack(data.rest(), length)?
                };
                let rgba = self.rgba(pixels, background)?;
                (width > 0 && height > 0).then(|| self.ase.add(width, height, rgba))
            }
            1 => {
                // The drawing of an earlier frame. A link to one without a
                // cel there shows nothing.
                let from = usize::from(data.word()?);
                self.shown.get(&(from, layer)).copied()
            }
            3 => self.tile_cel(&mut data, layer)?,
            _ => None,
        };
        if let Some(drawing) = drawing {
            self.shown.insert((frame, layer), drawing);
            self.ase.frames[frame].cels.push(Cel {
                layer,
                drawing,
                at,
                opacity,
                note: Note::default(),
            });
        }
        Ok(())
    }

    /// Pixels of the file's depth as RGBA.
    fn rgba(&mut self, pixels: Vec<u8>, background: bool) -> Result<Arc<[u8]>, String> {
        if self.ase.mode == Mode::Rgba {
            let mut pixels = pixels;
            if let Some(profile) = &self.profile {
                profile.apply(&mut pixels)?;
            }
            return Ok(pixels.into());
        }
        let count = pixels.len() / self.ase.mode.bytes();
        let length = self.charge(u32::try_from(count).map_err(|_| TOO_BIG)?, 1, 4)?;
        let mut out = Vec::with_capacity(length);
        if self.ase.mode == Mode::Gray {
            for [gray, alpha] in pixels.as_chunks::<2>().0 {
                out.extend([*gray, *gray, *gray, *alpha]);
            }
            if let Some(profile) = &self.profile {
                profile.apply(&mut out)?;
            }
        } else {
            // The clear place shows its color on the background, which
            // has no clear pixels. A place past the end is clear.
            for place in pixels {
                let color = if place == self.ase.clear && !background {
                    [0; 4]
                } else {
                    let mut color = self
                        .colors
                        .get(usize::from(place))
                        .copied()
                        .unwrap_or_default();
                    if background {
                        color[3] = 255;
                    }
                    color
                };
                out.extend(color);
            }
        }
        Ok(out.into())
    }

    fn tileset(&mut self, data: &[u8]) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let id = data.dword()?;
        let flags = data.dword()?;
        let count = data.dword()?;
        let size = [u32::from(data.word()?), u32::from(data.word()?)];
        data.take(16)?;
        data.text()?;
        if flags & 1 != 0 {
            data.take(8)?;
        }
        if flags & 2 == 0 {
            return Ok(());
        }
        let packed = data.dword()? as usize;
        let packed = data.take(packed)?;
        let high = size[1].checked_mul(count).ok_or(TOO_BIG)?;
        let length = self.charge(size[0], high, self.ase.mode.bytes())?;
        let pixels = Self::unpack(packed, length)?;
        let rgba = self.rgba(pixels, false)?;
        self.tiles.push(Tiles {
            id,
            size,
            count,
            rgba,
            // Files of a version that was never released count from
            // nothing instead of keeping the first tile empty.
            empty: if flags & 4 != 0 { 0 } else { u32::MAX },
        });
        Ok(())
    }

    /// A cel made of tiles, laid out as pixels.
    fn tile_cel(&mut self, data: &mut Bytes<'_>, layer: usize) -> Result<Option<usize>, String> {
        let (across, down) = (u32::from(data.word()?), u32::from(data.word()?));
        let bits = data.word()?;
        let [mask, flip_x, flip_y, turn] =
            [data.dword()?, data.dword()?, data.dword()?, data.dword()?];
        data.take(10)?;
        let step = match bits {
            8 => 1,
            16 => 2,
            32 => 4,
            _ => return Err(BROKEN.into()),
        };
        let length = self.charge(across, down, step)?;
        let cells = Self::unpack(data.rest(), length)?;
        self.ase.lost.tiles = true;
        let wanted = self.tilesets.get(layer).copied().flatten();
        let Some(set) = self.tiles.iter().position(|set| Some(set.id) == wanted) else {
            self.ase.lost.tiles_elsewhere = true;
            return Ok(None);
        };
        let [tile_w, tile_h] = self.tiles[set].size;
        let (width, height) = (
            across.checked_mul(tile_w).ok_or(TOO_BIG)?,
            down.checked_mul(tile_h).ok_or(TOO_BIG)?,
        );
        let length = self.charge(width, height, 4)?;
        if length == 0 {
            return Ok(None);
        }
        let mut out = vec![0; length];
        let set = &self.tiles[set];
        let (w, h) = (tile_w as usize, tile_h as usize);
        for (place, cell) in cells.chunks_exact(step).enumerate() {
            let mut value = [0; 4];
            value[..step].copy_from_slice(cell);
            let value = u32::from_le_bytes(value);
            let tile = value & mask;
            if value == set.empty || tile == set.empty || tile >= set.count {
                continue;
            }
            let from = tile as usize * w * h * 4;
            let (column, row) = (place % across as usize, place / across as usize);
            for y in 0..h {
                for x in 0..w {
                    // The page gives no order for the flips. As in other
                    // tile formats the axes are swapped first, then the
                    // tile is turned left to right and upside down.
                    let (mut sx, mut sy) = (x, y);
                    if value & flip_x != 0 {
                        sx = w - 1 - sx;
                    }
                    if value & flip_y != 0 {
                        sy = h - 1 - sy;
                    }
                    if value & turn != 0 {
                        (sx, sy) = (sy, sx);
                    }
                    // Swapped axes of a tile that is not square.
                    if sx >= w || sy >= h {
                        continue;
                    }
                    let source = from + (sy * w + sx) * 4;
                    let target = ((row * h + y) * width as usize + column * w + x) * 4;
                    out[target..target + 4].copy_from_slice(&set.rgba[source..source + 4]);
                }
            }
        }
        Ok(Some(self.ase.add(width, height, out)))
    }

    fn tags(&mut self, data: &[u8]) -> Result<(), String> {
        let mut data = Bytes::new(data);
        let count = data.word()?;
        data.take(8)?;
        for _ in 0..count {
            let (from, to) = (data.word()?, data.word()?);
            let play = Play::ALL
                .get(usize::from(data.byte()?))
                .copied()
                .unwrap_or_default();
            let repeat = data.word()?;
            data.take(6)?;
            let [r, g, b] = data.array()?;
            data.take(1)?;
            let name = data.text()?;
            self.ase.tags.push(Tag {
                name,
                from,
                to,
                play,
                repeat,
                // Files before the newer user data keep the color here.
                note: Note {
                    text: String::new(),
                    color: Some([r, g, b, 255]),
                },
            });
        }
        Ok(())
    }

    /// What is written beside `owner`. Answers what the next one is for.
    fn user_data(&mut self, raw: &[u8], owner: Owner) -> Result<Owner, String> {
        let mut data = Bytes::new(raw);
        let flags = data.dword()?;
        let text = if flags & 1 != 0 {
            data.text()?
        } else {
            String::new()
        };
        let color = if flags & 2 != 0 {
            Some(data.array()?)
        } else {
            None
        };
        if let Owner::Slice = owner {
            self.keep(chunk::USER_DATA, raw);
            return Ok(Owner::Other);
        }
        if flags & 4 != 0 {
            let size = data.dword()? as usize;
            let maps = data.dword()?;
            data.take(size.checked_sub(8).ok_or(BROKEN)?)?;
            self.ase.lost.properties |= maps > 0;
        }
        let note = match owner {
            Owner::Layer(at) => self.ase.layers.get_mut(at).map(|layer| &mut layer.note),
            Owner::Cel(frame, at) => self.ase.frames[frame]
                .cels
                .get_mut(at)
                .map(|cel| &mut cel.note),
            Owner::Tag(at) => self.ase.tags.get_mut(at).map(|tag| &mut tag.note),
            Owner::Other | Owner::Slice => None,
        };
        if let Some(note) = note {
            note.text = text;
            note.color = color.or(note.color);
        }
        // The tags have one each, one after the other. So have the tiles
        // of a tileset, which Sue does not keep.
        Ok(match owner {
            Owner::Tag(at) => Owner::Tag(at + 1),
            _ => Owner::Other,
        })
    }
}
