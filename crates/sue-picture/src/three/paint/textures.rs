//! A ZIP of textures for editing in a 2D painting program. Each slot
//! gets its own folder even when the model reuses a name or picture.
//! Only one slot is rasterized at a time. PNGs are already compressed,
//! so stream them directly into stored ZIP entries.

use std::io::Write;

use serde_json::json;
use sue_io::zip::ZipWriter;

use super::{Materials, RenderSource, SIDE};
use crate::three::Texture;

mod pixels;
#[cfg(test)]
mod tests;
mod uv;

const MIB: usize = 1024 * 1024;
const MAX_SLOTS: usize = 256;
const MAX_FACES: usize = 500_000;
const MAX_SOURCE_PIXELS: u64 = 48 * 1024 * 1024;
// The web file store retains the final archive in memory.
const MAX_PIXELS: u64 = if cfg!(target_arch = "wasm32") {
    16 << 20
} else {
    64 << 20
};
const MAX_BYTES: usize = if cfg!(target_arch = "wasm32") {
    48 * MIB
} else {
    192 * MIB
};
const MAX_SIDE: u32 = 2048;

fn too_large() -> String {
    tr!("model-textures-size")
}

fn missing() -> String {
    tr!("model-textures-missing")
}

/// A printable, single path component. The number prevents reserved
/// Windows names, duplicate material names and case-folding collisions.
fn folder(index: usize, name: &str) -> String {
    let mut stem = String::new();
    for c in name.chars().take(64) {
        if c.is_alphanumeric() {
            stem.push(c);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
        if stem.len() >= 64 {
            break;
        }
    }
    let stem = stem.trim_end_matches('-');
    let name = if stem.is_empty() { "Material" } else { stem };
    format!("{:03}-{name}", index + 1)
}

/// Keep source resolution in the usual range. A small source still
/// needs enough room for brushwork and a usable UV guide.
fn output_size(picture: Option<[u32; 2]>) -> [u32; 2] {
    let Some(size) = picture else {
        return [SIDE; 2];
    };
    let edge = size[0].max(size[1]).max(1);
    let long = edge.clamp(SIDE, MAX_SIDE);
    size.map(|n| {
        ((u64::from(n) * u64::from(long) + u64::from(edge / 2)) / u64::from(edge)).max(1) as u32
    })
}

struct Slot<'a> {
    folder: String,
    size: [u32; 2],
    color: [u8; 3],
    image: Option<&'a Texture>,
    paint: Option<&'a [u8]>,
    faces: Vec<usize>,
}

impl Slot<'_> {
    fn pixels(&self) -> u64 {
        let [w, h] = self.size.map(u64::from);
        let native = u64::from(SIDE).pow(2);
        if self.paint.is_none() {
            2 * w * h
        } else if self.size == [SIDE; 2] {
            4 * w * h
        } else {
            4 * w * h + native
        }
    }
}

struct Package<'a> {
    zip: ZipWriter,
    target: &'a mut dyn Write,
    bytes: usize,
}

impl<'a> Package<'a> {
    fn new(target: &'a mut dyn Write) -> Self {
        // End of central directory record, before any entries.
        Self {
            zip: ZipWriter::new(),
            target,
            bytes: 22,
        }
    }

    fn file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        // Local and directory headers count too. All entries are stored.
        let total = self
            .bytes
            .saturating_add(76 + 2 * name.len())
            .saturating_add(bytes.len());
        if total > MAX_BYTES {
            return Err(too_large());
        }
        self.zip.add(name, bytes, true);
        self.zip.drain_to(self.target)?;
        self.bytes = total;
        Ok(())
    }

    fn png(&mut self, slot: &Slot<'_>, name: &str, rgba: &[u8]) -> Result<(), String> {
        let [w, h] = slot.size;
        self.file(
            &format!("{}/{name}.png", slot.folder),
            &sue_io::encode_png_rgba(w, h, rgba)?,
        )
    }

    fn finish(self) -> Result<usize, String> {
        self.zip.finish_to(self.target)
    }
}

impl RenderSource {
    /// Export mapped materials, their current base colors and the
    /// captured paint. Returns (number of mapped materials, ZIP bytes).
    /// The output must be discarded on failure. Returning an error from
    /// `progress` cancels preparation, drawing or encoding between images.
    ///
    /// # Errors
    /// No usable UVs, inconsistent material data, exceeding the export
    /// budget, cancellation, an encoder error or a failed write.
    pub fn write_textures(
        self,
        target: &mut dyn Write,
        mut progress: impl FnMut(f32) -> Result<(), String>,
    ) -> Result<(usize, usize), String> {
        progress(0.)?;
        if self.tiles.len() > MAX_SLOTS || !Self::within_budget(&self.model, [SIDE; 2]) {
            return Err(too_large());
        }
        let materials = Materials::for_texture_export(&self.model)?;
        progress(0.02)?;
        let (slots, manifest) = self.slots_for_export(&materials, || progress(0.04))?;
        let mut archive = Package::new(target);
        archive.file("Materials.json", &manifest)?;
        archive.file("Read me.txt", tr!("model-textures-guide").as_bytes())?;
        let mut samples = uv::SAMPLES;
        for (index, slot) in slots.iter().enumerate() {
            let mut set =
                |part: f32| progress(0.05 + 0.94 * (index as f32 + part) / slots.len() as f32);
            set(0.)?;
            let guide = uv::template(&materials, slot, &mut samples, || set(0.05))?;
            set(0.15)?;
            archive.png(slot, "UV", &guide)?;
            drop(guide);
            set(0.25)?;
            pixels::write(&mut archive, slot, |fraction| set(0.25 + fraction * 0.75))?;
        }
        progress(0.99)?;
        let bytes = archive.finish()?;
        progress(1.)?;
        Ok((slots.len(), bytes))
    }

    fn slots_for_export<'a>(
        &'a self,
        materials: &'a Materials,
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<(Vec<Slot<'a>>, Vec<u8>), String> {
        let count = materials.slots().len();
        let faces = materials
            .slots()
            .iter()
            .map(|slot| slot.faces)
            .sum::<usize>();
        if count > MAX_SLOTS || faces > MAX_FACES {
            return Err(too_large());
        }
        let mut groups = vec![Vec::new(); count];
        for face in 0..faces {
            if face.is_multiple_of(8192) {
                check()?;
            }
            if materials.uv_of(face).is_some() {
                let index = materials.slot_of(face).ok_or_else(missing)?;
                groups.get_mut(index).ok_or_else(missing)?.push(face);
            }
        }
        let mut strokes = vec![None; count];
        for (index, tile) in &self.tiles {
            let destination = strokes.get_mut(*index).ok_or_else(missing)?;
            if destination
                .replace(tile.bytes().ok_or_else(missing)?)
                .is_some()
            {
                return Err(missing());
            }
        }
        let mut entries = Vec::with_capacity(count);
        let mut slots = Vec::new();
        let (mut input, mut output) = (0_u64, 0_u64);
        for (index, faces) in groups.into_iter().enumerate() {
            let meta = &materials.slots()[index];
            let mut row = json!({
                "slot": index + 1, "name": meta.name.chars().take(256).collect::<String>(),
                "triangles":meta.faces,"mapped":faces.len(),
                "sourceSize":meta.picture,
                "sourceEnabled":materials.shows_picture(index),
            });
            if let Some(&first) = faces.first() {
                let image = if materials.shows_picture(index) {
                    let texture = materials.picture_for(first).ok_or_else(missing)?;
                    let [w, h] = texture.size.map(u64::from);
                    let pixels = w * h;
                    input = input.saturating_add(pixels);
                    if input > MAX_SOURCE_PIXELS {
                        return Err(too_large());
                    }
                    if pixels == 0 || pixels * 4 != texture.rgba.len() as u64 {
                        return Err(missing());
                    }
                    Some(texture)
                } else {
                    None
                };
                let slot = Slot {
                    folder: folder(index, &meta.name),
                    size: output_size(meta.picture),
                    color: materials.color(index).ok_or_else(missing)?,
                    image,
                    paint: strokes[index],
                    faces,
                };
                output += slot.pixels();
                if output > MAX_PIXELS {
                    return Err(too_large());
                }
                row["folder"] = json!(slot.folder);
                row["outputSize"] = json!(slot.size);
                row["tint"] = json!(slot.color);
                row["paint"] = json!(slot.paint.is_some());
                slots.push(slot);
            } else if strokes[index].is_some() {
                // Never silently omit brushwork whose slot no longer
                // agrees with the retained model.
                return Err(missing());
            } else {
                row["skipped"] = json!("no UVs");
            }
            entries.push(row);
        }
        if slots.is_empty() {
            return Err(tr!("model-textures-unmapped"));
        }
        let manifest = json!({
            "format":"Sue textures 1",
            "origin":"top-left", "wrap":"repeat", "space":"sRGB", "alpha":"straight",
            "materials": entries
        });
        Ok((
            slots,
            serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        ))
    }
}
