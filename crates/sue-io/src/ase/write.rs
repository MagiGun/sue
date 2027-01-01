//! Writing. A file Sue writes has a color profile (sRGB), the newer kind
//! of palette, packed cels, a linked cel for a drawing shown again, and
//! the tags with their colors as user data.

use std::collections::HashMap;

use super::{
    Ase, Cel, FRAME_HEADER, FRAME_MAGIC, HEADER, Layer, MAGIC, Mode, Note, blend_number, chunk,
};

const TOO_MUCH: &str = "the picture has more than an Aseprite file can hold";

/// The places the colors of a picture take in its palette.
pub(super) struct Places {
    places: HashMap<[u8; 4], u8>,
    clear: u8,
}

impl Places {
    pub(super) fn new(ase: &Ase) -> Self {
        let mut places = HashMap::new();
        for (at, swatch) in (0..=u8::MAX).zip(&ase.palette) {
            if at != ase.clear {
                places.entry(swatch.rgba).or_insert(at);
            }
        }
        Self {
            places,
            clear: ase.clear,
        }
    }

    /// The same for the background, whose pixels may take the clear
    /// place's color too.
    fn of_background(ase: &Ase) -> Self {
        let mut all = Self::new(ase);
        if let Some(swatch) = ase.palette.get(usize::from(ase.clear)) {
            let [r, g, b, _] = swatch.rgba;
            all.places.entry([r, g, b, 255]).or_insert(ase.clear);
        }
        all
    }

    fn place(&self, pixel: [u8; 4]) -> Option<u8> {
        if pixel[3] == 0 {
            return Some(self.clear);
        }
        self.places.get(&pixel).copied()
    }

    pub(super) fn fit(&self, rgba: &[u8]) -> bool {
        // Most neighbors are the same color.
        let mut last = [0; 4];
        rgba.as_chunks::<4>().0.iter().all(|pixel| {
            if *pixel == last {
                return true;
            }
            last = *pixel;
            self.place(*pixel).is_some()
        })
    }
}

fn word(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn dword(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

fn small(value: usize) -> Result<u16, String> {
    u16::try_from(value).map_err(|_| TOO_MUCH.to_owned())
}

/// A text, cut where it is longer than the format takes.
fn text(out: &mut Vec<u8>, value: &str) {
    let mut end = value.len().min(usize::from(u16::MAX));
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    word(out, end as u16);
    out.extend(&value.as_bytes()[..end]);
}

/// Adds a chunk and counts it.
fn chunk(frame: &mut Vec<u8>, count: &mut u32, kind: u16, data: &[u8]) -> Result<(), String> {
    dword(frame, u32::try_from(data.len() + 6).map_err(|_| TOO_MUCH)?);
    word(frame, kind);
    frame.extend(data);
    *count += 1;
    Ok(())
}

fn user_data(note: &Note) -> Vec<u8> {
    let mut out = Vec::new();
    let flags = u32::from(!note.text.is_empty()) | u32::from(note.color.is_some()) << 1;
    dword(&mut out, flags);
    if !note.text.is_empty() {
        text(&mut out, &note.text);
    }
    if let Some(color) = note.color {
        out.extend(color);
    }
    out
}

fn layer_chunk(layer: &Layer) -> Vec<u8> {
    let mut out = Vec::new();
    let flag = |on: bool, bit: u16| u16::from(on) << bit;
    word(
        &mut out,
        flag(layer.visible, 0)
            | flag(layer.editable, 1)
            | flag(layer.still, 2)
            | flag(layer.background, 3)
            | flag(layer.linked, 4)
            | flag(layer.group && !layer.open, 5)
            | flag(layer.reference, 6),
    );
    word(&mut out, u16::from(layer.group));
    word(&mut out, layer.depth);
    // A width and a height that nobody reads.
    dword(&mut out, 0);
    word(&mut out, blend_number(layer.blend).unwrap_or(0));
    out.push(layer.opacity);
    out.extend([0; 3]);
    text(&mut out, &layer.name);
    out
}

fn palette_chunk(ase: &Ase) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let count = u32::try_from(ase.palette.len()).map_err(|_| TOO_MUCH)?;
    dword(&mut out, count);
    dword(&mut out, 0);
    dword(&mut out, count - 1);
    out.extend([0; 8]);
    for swatch in &ase.palette {
        word(&mut out, u16::from(!swatch.name.is_empty()));
        out.extend(swatch.rgba);
        if !swatch.name.is_empty() {
            text(&mut out, &swatch.name);
        }
    }
    Ok(out)
}

fn tags_chunk(ase: &Ase) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    word(&mut out, small(ase.tags.len())?);
    out.extend([0; 8]);
    for tag in &ase.tags {
        word(&mut out, tag.from);
        word(&mut out, tag.to);
        out.push(tag.play as u8);
        word(&mut out, tag.repeat);
        out.extend([0; 6]);
        let [r, g, b, _] = tag.note.color.unwrap_or([0, 0, 0, 255]);
        out.extend([r, g, b, 0]);
        text(&mut out, &tag.name);
    }
    Ok(out)
}

impl Ase {
    /// The file.
    ///
    /// # Errors
    /// If it has more layers, frames or pixels than the format can hold,
    /// or is indexed and has colors its palette lacks.
    pub fn write(&self) -> Result<Vec<u8>, String> {
        if self.frames.is_empty() || self.width == 0 || self.height == 0 {
            return Err("the picture has no size".into());
        }
        let size = [small(self.width as usize)?, small(self.height as usize)?];
        let groups = self
            .layers
            .iter()
            .any(|layer| layer.group && layer.blend != sue_model::BlendMode::Through);
        let mut out = Vec::new();
        // The length of the file, once it is known.
        dword(&mut out, 0);
        word(&mut out, MAGIC);
        word(&mut out, small(self.frames.len())?);
        word(&mut out, size[0]);
        word(&mut out, size[1]);
        word(&mut out, self.mode.bits());
        // Opacities of layers count, and those of groups when one has an
        // opacity or a mode of its own.
        dword(&mut out, 1 | u32::from(groups) << 1);
        word(&mut out, self.frames[0].ms);
        dword(&mut out, 0);
        dword(&mut out, 0);
        out.push(if self.mode == Mode::Indexed {
            self.clear
        } else {
            0
        });
        out.extend([0; 3]);
        word(&mut out, self.palette.len().min(256) as u16);
        out.extend([1, 1]);
        let [x, y, w, h] = self.grid;
        for side in [x, y] {
            let side = side.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            out.extend(side.to_le_bytes());
        }
        for side in [w, h] {
            word(&mut out, side.clamp(0, i32::from(u16::MAX)) as u16);
        }
        out.resize(HEADER, 0);
        let places = [Places::new(self), Places::of_background(self)];
        // Where each layer showed a cel first, to link later ones to it.
        let mut first = HashMap::new();
        for (index, frame) in self.frames.iter().enumerate() {
            let start = out.len();
            dword(&mut out, 0);
            word(&mut out, FRAME_MAGIC);
            word(&mut out, 0);
            word(&mut out, frame.ms.max(1));
            word(&mut out, 0);
            dword(&mut out, 0);
            let mut count = 0;
            if index == 0 {
                self.first_chunks(&mut out, &mut count)?;
            }
            for cel in &frame.cels {
                let data = self.cel_chunk(cel, index, &places, &mut first)?;
                chunk(&mut out, &mut count, chunk::CEL, &data)?;
                if !cel.note.is_empty() {
                    let note = user_data(&cel.note);
                    chunk(&mut out, &mut count, chunk::USER_DATA, &note)?;
                }
            }
            if index == 0 && !self.slices.is_empty() {
                out.extend(&self.slices);
                count += kept_chunks(&self.slices);
            }
            let length = u32::try_from(out.len() - start).map_err(|_| TOO_MUCH)?;
            out[start..start + 4].copy_from_slice(&length.to_le_bytes());
            // The older count, which says to read the newer one when the
            // chunks are too many for it.
            let old = u16::try_from(count).unwrap_or(u16::MAX);
            out[start + 6..start + 8].copy_from_slice(&old.to_le_bytes());
            out[start + 12..start + FRAME_HEADER].copy_from_slice(&count.to_le_bytes());
        }
        let length = u32::try_from(out.len()).map_err(|_| TOO_MUCH)?;
        out[..4].copy_from_slice(&length.to_le_bytes());
        Ok(out)
    }

    /// What only the first frame has: the color profile, the palette, the
    /// layers and the tags.
    fn first_chunks(&self, out: &mut Vec<u8>, count: &mut u32) -> Result<(), String> {
        // sRGB, no flags, no gamma.
        let mut profile = vec![1, 0];
        profile.resize(16, 0);
        chunk(out, count, chunk::PROFILE, &profile)?;
        if !self.palette.is_empty() {
            chunk(out, count, chunk::PALETTE, &palette_chunk(self)?)?;
        }
        for layer in &self.layers {
            chunk(out, count, chunk::LAYER, &layer_chunk(layer))?;
            if !layer.note.is_empty() {
                chunk(out, count, chunk::USER_DATA, &user_data(&layer.note))?;
            }
        }
        if !self.tags.is_empty() {
            chunk(out, count, chunk::TAGS, &tags_chunk(self)?)?;
            for tag in &self.tags {
                chunk(out, count, chunk::USER_DATA, &user_data(&tag.note))?;
            }
        }
        Ok(())
    }

    fn cel_chunk(
        &self,
        cel: &Cel,
        frame: usize,
        places: &[Places; 2],
        first: &mut HashMap<(usize, usize, [i32; 2], u8), usize>,
    ) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        word(&mut out, small(cel.layer)?);
        for side in cel.at {
            let side = i16::try_from(side).map_err(|_| TOO_MUCH)?;
            out.extend(side.to_le_bytes());
        }
        out.push(cel.opacity);
        let key = (cel.layer, cel.drawing, cel.at, cel.opacity);
        let linked = first.get(&key).copied();
        word(&mut out, if linked.is_some() { 1 } else { 2 });
        // In the order of the layers.
        out.extend([0; 7]);
        if let Some(from) = linked {
            word(&mut out, small(from)?);
            return Ok(out);
        }
        first.insert(key, frame);
        let drawing = self.drawings.get(cel.drawing).ok_or(TOO_MUCH)?;
        word(&mut out, small(drawing.width as usize)?);
        word(&mut out, small(drawing.height as usize)?);
        let background = self
            .layers
            .get(cel.layer)
            .is_some_and(|layer| layer.background);
        let pixels = drawing.rgba.as_chunks::<4>().0;
        let packed = match self.mode {
            Mode::Rgba => miniz_oxide::deflate::compress_to_vec_zlib(&drawing.rgba, 6),
            Mode::Gray => {
                let gray: Vec<u8> = pixels.iter().flat_map(|p| [p[0], p[3]]).collect();
                miniz_oxide::deflate::compress_to_vec_zlib(&gray, 6)
            }
            Mode::Indexed => {
                let places = &places[usize::from(background)];
                let indices: Option<Vec<u8>> = pixels.iter().map(|p| places.place(*p)).collect();
                let indices = indices.ok_or("a color is not in the palette")?;
                miniz_oxide::deflate::compress_to_vec_zlib(&indices, 6)
            }
        };
        out.extend(packed);
        Ok(out)
    }
}

/// How many chunks were kept as they are.
fn kept_chunks(mut bytes: &[u8]) -> u32 {
    let mut count = 0;
    while let Some(size) = bytes.first_chunk::<4>() {
        count += 1;
        let size = (u32::from_le_bytes(*size) as usize).max(6);
        bytes = bytes.get(size..).unwrap_or_default();
    }
    count
}
