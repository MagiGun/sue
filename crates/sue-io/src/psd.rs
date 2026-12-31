//! Layered Photoshop documents: `.psd` (version 1) and `.psb` (version 2,
//! "large document"), RGB with transparency, written and read with their
//! layers, folders, blend modes, opacity, visibility, layer masks and
//! resolution. A CMYK document is written with the separation of a press
//! and read through its own profile.
//!
//! Channel data is written PackBits compressed (RLE), as Photoshop writes
//! it. A document of 16 bits a channel keeps its layers in an `Lr16`
//! block, deflated, also as Photoshop does. Reading takes 8 and 16 bits a
//! channel, raw, RLE and zip channels with or without prediction; other
//! depths and color modes are refused with a reason.

use crate::press::{FileInks, Separation};

#[cfg(test)]
mod coverage;
mod deep;
mod inks;
mod matte;

/// What a layer record is: pixels, or one end of a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PsdKind {
    /// A layer of pixels.
    Pixels,
    /// The start (top) of a folder: the record with its name and style.
    FolderOpen {
        /// Shown open in the Layers panel.
        open: bool,
    },
    /// The end (bottom) of a folder, written before its layers.
    FolderEnd,
}

/// One layer record of a Photoshop document.
#[derive(Clone, Debug, PartialEq)]
pub struct PsdLayer {
    /// Its name.
    pub name: String,
    /// Pixels, or a folder end.
    pub kind: PsdKind,
    /// Where its pixels start in the document.
    pub left: i32,
    /// Where its pixels start in the document.
    pub top: i32,
    /// Its pixels' width.
    pub width: u32,
    /// Its pixels' height.
    pub height: u32,
    /// Straight RGBA8, `width * height * 4` bytes (empty for folders).
    pub pixels: Vec<u8>,
    /// What 16 bits a channel hold beyond `pixels`, sample by sample (as
    /// [`sue_core::RasterTile2D::fine`]); empty in a document of 8 bits.
    pub fine: Vec<i8>,
    /// 0 to 255.
    pub opacity: u8,
    /// Drawn at all.
    pub visible: bool,
    /// Clipped to the layer below.
    pub clip: bool,
    /// Protected against editing.
    pub locked: bool,
    /// Transparent pixels are protected.
    pub alpha_locked: bool,
    /// The blend mode key, such as `norm` or `mul ` (see [`blend_key`]).
    pub blend: [u8; 4],
    /// Its layer mask.
    pub mask: Option<PsdMask>,
}

/// A layer mask: one channel, 255 shows and 0 hides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PsdMask {
    /// Where its pixels start in the document.
    pub left: i32,
    /// Where its pixels start in the document.
    pub top: i32,
    /// Its pixels' width.
    pub width: u32,
    /// Its pixels' height.
    pub height: u32,
    /// `width * height` bytes.
    pub pixels: Vec<u8>,
    /// What 16 bits hold beyond `pixels`; empty in a document of 8 bits.
    pub fine: Vec<i8>,
    /// What the mask is outside its pixels: 0 or 255.
    pub outside: u8,
    /// It is on.
    pub enabled: bool,
    /// It moves with the layer.
    pub linked: bool,
}

impl PsdLayer {
    /// A visible, opaque, normal layer of `pixels`.
    #[must_use]
    pub fn pixels(
        name: &str,
        left: i32,
        top: i32,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            kind: PsdKind::Pixels,
            left,
            top,
            width,
            height,
            pixels,
            fine: Vec::new(),
            opacity: 255,
            visible: true,
            clip: false,
            locked: false,
            alpha_locked: false,
            blend: *b"norm",
            mask: None,
        }
    }

    /// One end of a folder.
    #[must_use]
    pub fn folder(name: &str, kind: PsdKind) -> Self {
        Self {
            kind,
            blend: if kind == PsdKind::FolderEnd {
                *b"norm"
            } else {
                *b"pass"
            },
            ..Self::pixels(name, 0, 0, 0, 0, Vec::new())
        }
    }
}

/// A Photoshop document: its size, layers (bottom first, folders as
/// [`PsdKind::FolderEnd`] then their layers then [`PsdKind::FolderOpen`])
/// and the merged picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Psd {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The layers, bottom first.
    pub layers: Vec<PsdLayer>,
    /// The whole picture merged, straight RGBA8. The file stores this
    /// RGB over white, so a round trip can quantize partially transparent
    /// colors. The separate layer and mask samples stay exact.
    pub merged: Vec<u8>,
    /// 16 bits a channel.
    pub deep: bool,
    /// What 16 bits hold beyond `merged`; empty in a document of 8 bits.
    pub merged_fine: Vec<i8>,
    /// The profile and the exact inks of a CMYK document that was read.
    pub inks: Option<FileInks>,
}

/// What a Photoshop document says about itself beyond its layers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PsdInfo {
    /// Bits a channel: 8 or 16 are read.
    pub depth: u16,
    /// Pixels per inch across, when the document says.
    pub dpi: Option<f64>,
}

/// Features a raster layer import cannot reproduce as live Photoshop
/// data. Keep the list independent of the translated UI reporting it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PsdFeatures {
    /// A Sue light exported as ordinary clipped pixels without its recipe.
    pub relight: bool,
    /// Editable text layers.
    pub text: bool,
    /// Layer styles and effects.
    pub effects: bool,
    /// Tone and color adjustment layers.
    pub adjustments: bool,
    /// Vector masks, fills and shapes.
    pub shapes: bool,
    /// Smart objects and placed assets.
    pub objects: bool,
    /// A World Space camera, written as what it sees.
    pub world: bool,
    /// Extra channels, partial locks, unsupported blending or mask options.
    pub other: bool,
    /// The embedded profile was applied to layer and merged samples.
    pub profile_converted: bool,
    /// Color resources were unreadable or used an unsupported profile.
    pub profile_ignored: bool,
}

impl PsdFeatures {
    fn tag(&mut self, key: [u8; 4]) {
        match &key {
            b"TySh" | b"tySh" => self.text = true,
            b"lfx2" | b"lmfx" | b"lrFX" => self.effects = true,
            b"brit" | b"levl" | b"curv" | b"expA" | b"vibA" | b"hue " | b"hue2" | b"blnc"
            | b"blwh" | b"phfl" | b"mixr" | b"clrL" | b"nvrt" | b"post" | b"thrs" | b"grdm"
            | b"selc" => self.adjustments = true,
            b"vmsk" | b"vsms" | b"vstk" | b"vscg" | b"SoCo" | b"PtFl" | b"GdFl" => {
                self.shapes = true
            }
            b"SoLd" | b"SoLE" | b"PlLd" | b"plLd" => self.objects = true,
            _ => {}
        }
    }
}

/// The decompressed bitmap budget also applies to a canvas expanded to
/// include off-page art. Charge each plane once, before allocating it.
#[derive(Debug)]
pub struct PixelBudget {
    remaining: usize,
}

impl Default for PixelBudget {
    fn default() -> Self {
        Self { remaining: 1 << 30 }
    }
}

impl PixelBudget {
    /// Reserves the given rectangle and returns its byte length.
    ///
    /// # Errors
    /// If a dimension exceeds PSB bounds or the decoded data passes 1 GiB.
    pub fn reserve(
        &mut self,
        width: u32,
        height: u32,
        bytes_per_pixel: usize,
    ) -> Result<usize, String> {
        if width.max(height) > PSB_MAX_SIDE {
            return Err("a Photoshop layer is too wide or tall".into());
        }
        let size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|area| area.checked_mul(bytes_per_pixel))
            .filter(|&size| size <= self.remaining)
            .ok_or("the decoded Photoshop picture and its layers exceed 1 GiB")?;
        self.remaining -= size;
        Ok(size)
    }
}

/// The depth and resolution of a Photoshop document, from its header and
/// image resources alone.
///
/// # Errors
/// If the bytes are not a Photoshop document or end early.
pub fn psd_info(bytes: &[u8]) -> Result<PsdInfo, String> {
    let mut r = Reader {
        bytes,
        at: 0,
        big: false,
    };
    if r.take(4)? != b"8BPS" {
        return Err("not a Photoshop document".into());
    }
    r.take(2 + 6 + 2 + 4 + 4)?;
    let depth = r.u16()?;
    r.u16()?;
    let skip = r.u32()? as usize;
    r.take(skip)?;
    let resources = r.u32()? as usize;
    let dpi = resolution(r.take(resources)?);
    Ok(PsdInfo { depth, dpi })
}

/// The horizontal resolution in pixels per inch from the image resources
/// (`ResolutionInfo`, id 1005), when they hold it.
fn resolution(mut data: &[u8]) -> Option<f64> {
    while data.len() >= 12 && &data[..4] == b"8BIM" {
        let id = u16::from_be_bytes([data[4], data[5]]);
        let name = usize::from(data[6]);
        let name_size = (name + 1).next_multiple_of(2);
        let at = 6 + name_size;
        let size = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let end = (at + 4).checked_add(size)?;
        let body = data.get(at + 4..end)?;
        if id == 1005 && size >= 16 {
            let fixed = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
            let unit = u16::from_be_bytes([body[4], body[5]]);
            let value = f64::from(fixed) / 65536.0;
            // Unit 2 is pixels per centimeter.
            let dpi = if unit == 2 { value * 2.54 } else { value };
            return (dpi > 0.0 && dpi.is_finite()).then_some(dpi);
        }
        data = data.get(end.checked_add(size % 2)?..)?;
    }
    None
}

/// The image resource block that says the resolution is `dpi`.
fn resolution_block(dpi: f64) -> Vec<u8> {
    let fixed = (dpi.clamp(1.0, 65_535.0) * 65536.0).round() as u32;
    let mut out = Vec::with_capacity(28);
    out.extend_from_slice(b"8BIM");
    out.extend_from_slice(&1005_u16.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&16_u32.to_be_bytes());
    for _ in 0..2 {
        out.extend_from_slice(&fixed.to_be_bytes());
        // Pixels per inch, shown in inches.
        out.extend_from_slice(&1_u16.to_be_bytes());
        out.extend_from_slice(&1_u16.to_be_bytes());
    }
    out
}

mod preview;
mod profile;
pub use preview::merged_preview;

/// The largest side of a `.psd`; `.psb` goes to 300,000.
pub const PSD_MAX_SIDE: u32 = 30_000;
/// The largest side of a `.psb`.
pub const PSB_MAX_SIDE: u32 = 300_000;

/// The Photoshop blend key for a blend mode name as `sue_model` spells it
/// (`Normal`, `Multiply`, `ColorDodge` and so on); `norm` for unknown names.
#[must_use]
pub fn blend_key(name: &str) -> [u8; 4] {
    let key: &[u8; 4] = match name {
        "Darken" => b"dark",
        "Multiply" => b"mul ",
        "ColorBurn" => b"idiv",
        "LinearBurn" => b"lbrn",
        "Subtract" => b"fsub",
        "DarkerColor" => b"dkCl",
        "Lighten" => b"lite",
        "Screen" => b"scrn",
        // Photoshop has no glow modes: Clip Studio's Glow Dodge and Add
        // (Glow) go out as the dodge and add they glow beside.
        "ColorDodge" | "GlowDodge" => b"div ",
        "Add" | "AddGlow" => b"lddg",
        "LighterColor" => b"lgCl",
        "Overlay" => b"over",
        "SoftLight" => b"sLit",
        "HardLight" => b"hLit",
        "VividLight" => b"vLit",
        "LinearLight" => b"lLit",
        "PinLight" => b"pLit",
        "HardMix" => b"hMix",
        "Difference" => b"diff",
        "Exclusion" => b"smud",
        "Divide" => b"fdiv",
        "Hue" => b"hue ",
        "Saturation" => b"sat ",
        "Color" => b"colr",
        "Luminosity" => b"lum ",
        "PassThrough" => b"pass",
        _ => b"norm",
    };
    *key
}

/// The blend mode name for a Photoshop blend key; `Normal` for keys Sue
/// has no mode for (Dissolve among them).
#[must_use]
pub fn blend_name(key: [u8; 4]) -> &'static str {
    match &key {
        b"dark" => "Darken",
        b"mul " => "Multiply",
        b"idiv" => "ColorBurn",
        b"lbrn" => "LinearBurn",
        b"fsub" => "Subtract",
        b"dkCl" => "DarkerColor",
        b"lite" => "Lighten",
        b"scrn" => "Screen",
        b"div " => "ColorDodge",
        b"lddg" => "Add",
        b"lgCl" => "LighterColor",
        b"over" => "Overlay",
        b"sLit" => "SoftLight",
        b"hLit" => "HardLight",
        b"vLit" => "VividLight",
        b"lLit" => "LinearLight",
        b"pLit" => "PinLight",
        b"hMix" => "HardMix",
        b"diff" => "Difference",
        b"smud" => "Exclusion",
        b"fdiv" => "Divide",
        b"hue " => "Hue",
        b"sat " => "Saturation",
        b"colr" => "Color",
        b"lum " => "Luminosity",
        b"pass" => "PassThrough",
        _ => "Normal",
    }
}

/// Writes `psd` as a `.psd`, or a `.psb` when `big`.
///
/// # Errors
/// If the document is larger than the version allows, or a layer's pixels
/// do not fit its size.
pub fn encode_psd(psd: &Psd, big: bool) -> Result<Vec<u8>, String> {
    encode_psd_at(psd, big, None)
}

/// Writes `psd` as a `.psd`, or a `.psb` when `big`, saying its
/// resolution is `dpi` when given.
///
/// # Errors
/// If the document is larger than the version allows, or a layer's or
/// mask's pixels do not fit its size.
pub fn encode_psd_at(psd: &Psd, big: bool, dpi: Option<f64>) -> Result<Vec<u8>, String> {
    encode_psd_for(psd, big, dpi, None)
}

/// Like [`encode_psd_at`], in CMYK as `press` splits it when given, with
/// the profile of the press.
///
/// # Errors
/// As for [`encode_psd_at`].
#[expect(
    clippy::too_many_lines,
    reason = "one pass from top to bottom; split up, its steps would be read out of order"
)]
pub fn encode_psd_for(
    psd: &Psd,
    big: bool,
    dpi: Option<f64>,
    press: Option<&Separation>,
) -> Result<Vec<u8>, String> {
    let max = if big { PSB_MAX_SIDE } else { PSD_MAX_SIDE };
    if psd.width == 0 || psd.height == 0 || psd.width.max(psd.height) > max {
        return Err(format!(
            "A .{} is 1 to {max} pixels a side",
            if big { "psb" } else { "psd" }
        ));
    }
    let mut budget = PixelBudget::default();
    if psd.merged.len() != budget.reserve(psd.width, psd.height, 4)? {
        return Err("the merged picture does not fit the size".into());
    }
    let fits = |bytes: &[u8], fine: &[i8]| fine.is_empty() || fine.len() == bytes.len();
    if !fits(&psd.merged, &psd.merged_fine) {
        return Err("the merged picture does not fit the size".into());
    }
    let mut out = Writer {
        bytes: Vec::new(),
        big,
    };
    out.bytes.extend_from_slice(b"8BPS");
    out.u16(if big { 2 } else { 1 });
    out.bytes.extend_from_slice(&[0; 6]);
    let colors = if press.is_some() { 4 } else { 3 };
    out.u16(colors + 1);
    out.u32(psd.height);
    out.u32(psd.width);
    out.u16(if psd.deep { 16 } else { 8 });
    // Mode 3 is RGB, 4 is CMYK.
    out.u16(colors);
    // No color mode data; the resolution when known, and the profile.
    out.u32(0);
    let mut resources = dpi.map(resolution_block).unwrap_or_default();
    if let Some(press) = press {
        resources.extend(inks::profile_block(press.press().bytes()));
    }
    out.u32(resources.len() as u32);
    out.bytes.extend_from_slice(&resources);

    // Layer and mask information.
    let section = out.reserve_long();
    let mut info = out.reserve_long();
    if psd.deep {
        // Photoshop leaves the usual place empty and keeps the layers of
        // 16 bits in a block of their own.
        out.u32(0);
        out.bytes.extend_from_slice(b"8BIMLr16");
        info = out.reserve_long();
    }
    let count = i16::try_from(psd.layers.len()).map_err(|_| "too many layers")?;
    // Negative: the merged picture's first extra channel is its alpha.
    out.u16((-count) as u16);
    // Channel lengths precede their data. Keep just the locations to
    // fill, so a large document never needs a second set of planes.
    let mut channels = Vec::with_capacity(psd.layers.len() * 4);
    for layer in &psd.layers {
        if layer.pixels.len() != budget.reserve(layer.width, layer.height, 4)? {
            return Err(format!("the pixels of {} do not fit its size", layer.name));
        }
        if !fits(&layer.pixels, &layer.fine) {
            return Err(format!("the pixels of {} do not fit its size", layer.name));
        }
        let edge = |origin: i32, length: u32| {
            origin
                .checked_add_unsigned(length)
                .ok_or("a Photoshop layer or mask lies too far from the canvas")
        };
        if let Some(mask) = &layer.mask
            && (mask.pixels.len() != budget.reserve(mask.width, mask.height, 1)?
                || !fits(&mask.pixels, &mask.fine))
        {
            return Err(format!("the mask of {} does not fit its size", layer.name));
        }
        out.i32(layer.top);
        out.i32(layer.left);
        out.i32(edge(layer.top, layer.height)?);
        out.i32(edge(layer.left, layer.width)?);
        out.u16(colors + 1 + u16::from(layer.mask.is_some()));
        out.u16((-1_i16) as u16);
        let mut plane = (
            out.reserve_long(),
            &layer.pixels,
            &layer.fine,
            layer.width,
            layer.height,
            4,
            3,
            None,
        );
        channels.push(plane);
        for id in 0..colors {
            out.u16(id);
            plane.0 = out.reserve_long();
            plane.6 = usize::from(id);
            plane.7 = press;
            channels.push(plane);
        }
        if let Some(mask) = &layer.mask {
            out.u16((-2_i16) as u16);
            channels.push((
                out.reserve_long(),
                &mask.pixels,
                &mask.fine,
                mask.width,
                mask.height,
                1,
                0,
                None,
            ));
        }
        out.bytes.extend_from_slice(b"8BIM");
        out.bytes.extend_from_slice(&layer.blend);
        out.bytes.push(layer.opacity);
        out.bytes.push(u8::from(layer.clip));
        // Bit 1 hides; bit 3 says bit 4 is meaningful (as Photoshop writes).
        out.bytes
            .push((if layer.visible { 0x08 } else { 0x0A }) | u8::from(layer.alpha_locked));
        out.bytes.push(0);
        let extra = out.reserve_u32();
        match &layer.mask {
            Some(mask) => {
                out.u32(20);
                out.i32(mask.top);
                out.i32(mask.left);
                out.i32(edge(mask.top, mask.height)?);
                out.i32(edge(mask.left, mask.width)?);
                out.bytes.push(mask.outside);
                // Bit 1 turns the mask off; bit 0 says its place does not
                // follow the layer (unlinked).
                out.bytes
                    .push(u8::from(!mask.linked) | u8::from(!mask.enabled) << 1);
                out.bytes.extend_from_slice(&[0, 0]);
            }
            None => out.u32(0),
        }
        out.u32(0); // No blending ranges.
        pascal_name(&mut out.bytes, &layer.name);
        unicode_name(&mut out.bytes, &layer.name);
        if layer.locked || layer.alpha_locked {
            out.bytes.extend_from_slice(b"8BIMlspf");
            out.u32(4);
            out.u32((u32::from(layer.locked) << 31) | u32::from(layer.alpha_locked));
        }
        if layer.kind != PsdKind::Pixels {
            let divider = match layer.kind {
                PsdKind::FolderOpen { open: true } => 1,
                PsdKind::FolderOpen { open: false } => 2,
                PsdKind::FolderEnd | PsdKind::Pixels => 3,
            };
            out.bytes.extend_from_slice(b"8BIMlsct");
            out.u32(12);
            out.u32(divider);
            out.bytes.extend_from_slice(b"8BIM");
            out.bytes.extend_from_slice(&layer.blend);
        }
        out.fill_u32(extra);
    }
    // The inks of one layer at a time, from its first channel of color.
    let mut split = deep::Plane::default();
    for (at, pixels, fine, width, height, step, slot, press) in channels {
        let start = out.bytes.len();
        let (pixels, fine) = if let Some(press) = press {
            if slot == 0 {
                split = inks::stored(press, pixels, fine)?;
            }
            (&split.0, &split.1)
        } else {
            (pixels, fine)
        };
        if psd.deep {
            out.zip16(pixels, fine, width, step, slot);
        } else {
            out.rle(pixels, width, height, step, &[slot])?;
        }
        let length = out.bytes.len() - start;
        if big {
            out.bytes[at..at + 8].copy_from_slice(&(length as u64).to_be_bytes());
        } else {
            let length = u32::try_from(length).map_err(|_| "a channel is too long for PSD")?;
            out.bytes[at..at + 4].copy_from_slice(&length.to_be_bytes());
        }
    }
    // The layer info's length is even, a block's a multiple of four.
    let unit = if psd.deep { 4 } else { 2 };
    while !(out.bytes.len() - info - if big { 8 } else { 4 }).is_multiple_of(unit) {
        out.bytes.push(0);
    }
    out.fill_long(info);
    if !psd.deep {
        out.u32(0); // No global layer mask.
    }
    // With no layers there is no negative count available to distinguish
    // transparency from a saved selection. Mark it explicitly in both
    // cases so the composite is also distinct from older straight RGB.
    out.bytes
        .extend_from_slice(if psd.deep { b"8BIMMt16" } else { b"8BIMMtrn" });
    out.long(0);
    out.fill_long(section);

    // The merged picture, RLE, planar: RGB over white, then alpha.
    if let Some(press) = press {
        out.merged_inks(psd, press)?;
        return Ok(out.bytes);
    }
    if psd.deep {
        out.merged16(&psd.merged, &psd.merged_fine, psd.width, psd.height)?;
        return Ok(out.bytes);
    }
    out.rle(&psd.merged, psd.width, psd.height, 4, &[0, 1, 2, 3])?;
    Ok(out.bytes)
}

/// Reads a `.psd` or `.psb`.
///
/// # Errors
/// If the bytes are not a Photoshop document Sue can read: 8 or 16-bit
/// RGB or CMYK with raw, RLE or zip channels.
pub fn decode_psd(bytes: &[u8]) -> Result<Psd, String> {
    decode_psd_with_features(bytes).map(|(psd, _)| psd)
}

/// Like [`decode_psd`], also identifying live features whose original
/// settings the imported pixels cannot replace.
///
/// # Errors
/// Returns the same errors as [`decode_psd`].
pub fn decode_psd_with_features(bytes: &[u8]) -> Result<(Psd, PsdFeatures), String> {
    let mut r = Reader {
        bytes,
        at: 0,
        big: false,
    };
    if r.take(4)? != b"8BPS" {
        return Err("not a Photoshop document".into());
    }
    r.big = match r.u16()? {
        1 => false,
        2 => true,
        other => return Err(format!("Photoshop version {other} is not known")),
    };
    r.take(6)?;
    let channels = r.u16()?;
    let height = r.u32()?;
    let width = r.u32()?;
    let depth = r.u16()?;
    let mode = r.u16()?;
    if depth != 8 && depth != 16 {
        return Err(format!("{depth}-bit Photoshop documents are not read yet"));
    }
    let cmyk = match mode {
        3 => false,
        4 => true,
        _ => return Err("only RGB and CMYK Photoshop documents are read".into()),
    };
    // Samples a pixel: the colors, then alpha.
    let step = if cmyk { inks::STEP } else { 4 };
    let limit = if r.big { PSB_MAX_SIDE } else { PSD_MAX_SIDE };
    if width == 0 || height == 0 || width.max(height) > limit {
        return Err("the Photoshop document has an invalid size".into());
    }
    if !(step - 1..=56).contains(&usize::from(channels)) {
        return Err("the Photoshop document has an invalid channel count".into());
    }
    let mut budget = PixelBudget::default();
    budget.reserve(width, height, step)?;
    let mut features = PsdFeatures::default();
    let color = r.u32()? as usize;
    r.take(color)?;
    let resources = r.u32()? as usize;
    let resource_block = r.take(resources)?;
    let profile = profile::Profile::read(
        &mut std::io::Cursor::new(resource_block),
        resources as u64,
        || false,
    );
    let section = r.length()?;
    let mut section = r.block(section)?;
    let layout = matte::inspect(
        &mut std::io::Cursor::new(section.bytes),
        section.bytes.len() as u64,
        section.big,
        depth,
        !cmyk
            && channels == 4
            && color == 0
            && matches!(resources, 0 | 28)
            && r.bytes[r.at..].starts_with(&1_u16.to_be_bytes()),
        || false,
    )?;
    let mut layers = Vec::new();
    if !layout.layers.is_empty() {
        let end = usize::try_from(layout.layers.end).map_err(|_| "the document is damaged")?;
        section.at = layout.layers.start as usize;
        let mut layer_data = section.block(end - section.at)?;
        layers = read_layers(&mut layer_data, depth, step, &mut budget, &mut features)?;
    }
    features.other |= channels > layout.alpha.channels() + u16::from(cmyk);
    let (mut merged, mut merged_fine) = read_merged(&mut r, width, height, channels, depth, step)?;
    let mut inks = None;
    if cmyk {
        inks = inks::open(
            &profile,
            width,
            &mut layers,
            (&mut merged, &mut merged_fine),
            layout.alpha,
        )?;
        features.profile_converted = inks.is_some();
    } else {
        if channels >= 4 {
            layout.alpha.restore(&mut merged, &mut merged_fine);
        }
        features.profile_converted = profile.convert(
            layers
                .iter_mut()
                .map(|layer| (layer.pixels.as_mut_slice(), layer.fine.as_mut_slice()))
                .chain(std::iter::once((
                    merged.as_mut_slice(),
                    merged_fine.as_mut_slice(),
                ))),
        )?;
    }
    // Inks mean nothing without the profile of their press.
    features.profile_ignored = (cmyk || profile.present()) && !features.profile_converted;
    Ok((
        Psd {
            width,
            height,
            layers,
            merged,
            deep: depth == 16,
            merged_fine,
            inks,
        },
        features,
    ))
}

#[expect(
    clippy::too_many_lines,
    reason = "one pass from top to bottom; split up, its steps would be read out of order"
)]
fn read_layers(
    r: &mut Reader<'_>,
    depth: u16,
    step: usize,
    budget: &mut PixelBudget,
    features: &mut PsdFeatures,
) -> Result<Vec<PsdLayer>, String> {
    let count = (r.u16()? as i16).unsigned_abs() as usize;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let top = r.i32()?;
        let left = r.i32()?;
        let bottom = r.i32()?;
        let right = r.i32()?;
        let extent = |start: i32, end: i32| {
            u32::try_from(i64::from(end) - i64::from(start))
                .map_err(|_| "a Photoshop layer or mask has inverted bounds")
        };
        let width = extent(left, right)?;
        let height = extent(top, bottom)?;
        budget.reserve(width, height, step)?;
        let channel_count = r.u16()? as usize;
        if channel_count > 56 {
            return Err("a layer has too many channels".into());
        }
        let mut channels = Vec::with_capacity(channel_count);
        for _ in 0..channel_count {
            let id = r.u16()? as i16;
            let length = r.length()?;
            features.other |= !(-2..step as i16 - 1).contains(&id);
            channels.push((id, length));
        }
        if r.take(4)? != b"8BIM" {
            return Err("a layer record is damaged".into());
        }
        let mut blend = [0; 4];
        blend.copy_from_slice(r.take(4)?);
        let opacity = r.u8()?;
        let clip = r.u8()? != 0;
        let flags = r.u8()?;
        let mut locked = false;
        let mut alpha_locked = flags & 1 != 0;
        r.u8()?;
        let extra = r.u32()? as usize;
        let r = &mut r.block(extra)?;
        let extra_end = r.bytes.len();
        let mask_size = r.u32()? as usize;
        let mask_data = r.take(mask_size)?;
        let mask = if mask_size >= 18 {
            let int = |at: usize| {
                i32::from_be_bytes([
                    mask_data[at],
                    mask_data[at + 1],
                    mask_data[at + 2],
                    mask_data[at + 3],
                ])
            };
            let (top, left, bottom, right) = (int(0), int(4), int(8), int(12));
            let flags = mask_data[17];
            features.other |= flags & !3 != 0 || mask_size > 20;
            let width = extent(left, right)?;
            let height = extent(top, bottom)?;
            budget.reserve(width, height, 1)?;
            Some(PsdMask {
                left,
                top,
                width,
                height,
                pixels: Vec::new(),
                fine: Vec::new(),
                outside: if mask_data[16] >= 128 { 255 } else { 0 },
                enabled: flags & 2 == 0,
                linked: flags & 1 == 0,
            })
        } else if mask_size == 0 {
            None
        } else {
            return Err("a Photoshop mask record is cut short".into());
        };
        let ranges = r.u32()? as usize;
        r.take(ranges)?;
        let length = r.u8()? as usize;
        let mut name = String::from_utf8_lossy(r.take(length)?).into_owned();
        let padded = (length + 1).div_ceil(4) * 4;
        r.take(padded - 1 - length)?;
        let mut kind = PsdKind::Pixels;
        while r.at + 12 <= extra_end {
            let signature = r.take(4)?;
            if signature != b"8BIM" && signature != b"8B64" {
                break;
            }
            let mut key = [0; 4];
            key.copy_from_slice(r.take(4)?);
            let size = if r.big && matte::LONG.contains(&&key) {
                usize::try_from(r.u64()?).map_err(|_| "the document is damaged")?
            } else {
                r.u32()? as usize
            };
            let data = r.take(size)?;
            features.tag(key);
            match &key {
                b"lspf" if data.len() >= 4 => {
                    let protection = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                    locked = protection & 0x8000_0000 != 0;
                    alpha_locked |= protection & 1 != 0;
                    features.other |= !locked && protection & !1 != 0;
                }
                b"luni" if data.len() >= 4 => {
                    let chars = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
                    let units: Vec<u16> = data[4..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .take(chars)
                        .map(|pair| u16::from_be_bytes(*pair))
                        .collect();
                    name = String::from_utf16_lossy(&units)
                        .trim_end_matches('\0')
                        .to_owned();
                }
                b"lsct" | b"lsdk" if data.len() >= 4 => {
                    kind = match u32::from_be_bytes([data[0], data[1], data[2], data[3]]) {
                        1 => PsdKind::FolderOpen { open: true },
                        2 => PsdKind::FolderOpen { open: false },
                        3 => PsdKind::FolderEnd,
                        _ => kind,
                    };
                    if data.len() >= 12 && &data[4..8] == b"8BIM" {
                        blend.copy_from_slice(&data[8..12]);
                    }
                }
                _ => {}
            }
        }
        features.other |= blend_key(blend_name(blend)) != blend;
        records.push((
            PsdLayer {
                name,
                kind,
                left,
                top,
                width,
                height,
                pixels: Vec::new(),
                fine: Vec::new(),
                opacity,
                visible: flags & 0x02 == 0,
                clip,
                locked,
                alpha_locked,
                blend,
                mask,
            },
            channels,
        ));
    }
    let mut layers = Vec::with_capacity(count);
    for (mut layer, channels) in records {
        let area = layer.width as usize * layer.height as usize;
        let mut pixels = vec![0_u8; area * step];
        let mut fine = vec![0_i8; if depth == 16 { area * step } else { 0 }];
        if area > 0 {
            // Opaque unless an alpha channel says otherwise.
            for pixel in pixels.chunks_mut(step) {
                pixel[step - 1] = 255;
            }
        }
        let mut mask_plane = None;
        for (id, length) in channels {
            let data = r.take(length)?;
            if id == -2 {
                mask_plane = Some(data);
                continue;
            }
            let slot = match id {
                -1 => Some(step - 1),
                _ => usize::try_from(id).ok().filter(|&id| id < step - 1),
            };
            let Some(slot) = slot else {
                continue;
            };
            if area == 0 {
                continue;
            }
            if data.len() < 2 {
                return Err("a layer channel is cut short".into());
            }
            let plane = channel_plane(data, layer.width, layer.height, r.big, depth)?;
            for (index, value) in plane.0.into_iter().enumerate().take(area) {
                pixels[index * step + slot] = value;
            }
            for (index, value) in plane.1.into_iter().enumerate().take(area) {
                fine[index * step + slot] = value;
            }
        }
        layer.pixels = pixels;
        layer.fine = fine;
        if let Some(mask) = &mut layer.mask {
            let area = mask.width as usize * mask.height as usize;
            let deep_area = if depth == 16 { area } else { 0 };
            (mask.pixels, mask.fine) = match mask_plane {
                Some(data) if area > 0 && data.len() >= 2 => {
                    let mut plane = channel_plane(data, mask.width, mask.height, r.big, depth)?;
                    plane.0.resize(area, mask.outside);
                    plane.1.resize(deep_area, 0);
                    plane
                }
                Some(_) if area > 0 => return Err("a mask channel is cut short".into()),
                _ => (vec![mask.outside; area], vec![0; deep_area]),
            };
        }
        layers.push(layer);
    }
    Ok(layers)
}

fn read_merged(
    r: &mut Reader<'_>,
    width: u32,
    height: u32,
    channels: u16,
    depth: u16,
    step: usize,
) -> Result<deep::Plane, String> {
    let area = width as usize * height as usize;
    let mut merged = vec![255_u8; area * step];
    let mut merged_fine = vec![0_i8; if depth == 16 { area * step } else { 0 }];
    let compression = r.u16()?;
    let used = usize::from(channels).min(step);
    let bytes = usize::from(depth / 8);
    let row = width as usize * bytes;
    let planes: Vec<deep::Plane> = match compression {
        0 => (0..used)
            .map(|_| r.take(area * bytes).map(|raw| deep::plane(raw, depth)))
            .collect::<Result<_, _>>()?,
        2 | 3 => {
            let packed = &r.bytes[r.at..];
            let raw_len =
                PixelBudget::default().reserve(width, height, bytes * usize::from(channels))?;
            let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed, raw_len)
                .map_err(|_| "the merged picture does not inflate")?;
            (0..used)
                .map(|channel| {
                    let mut plane = raw
                        .get(channel * area * bytes..(channel + 1) * area * bytes)
                        .ok_or("the merged picture is cut short")?
                        .to_vec();
                    if compression == 3 {
                        unpredict(&mut plane, row, bytes);
                    }
                    Ok(deep::plane(&plane, depth))
                })
                .collect::<Result<_, String>>()?
        }
        1 => {
            let rows = height as usize * usize::from(channels);
            let mut counts = Vec::with_capacity(rows);
            for _ in 0..rows {
                counts.push(if r.big {
                    r.u32()? as usize
                } else {
                    r.u16()? as usize
                });
            }
            let mut planes = Vec::with_capacity(used);
            for channel in 0..used {
                let mut plane = Vec::with_capacity(area);
                for line in 0..height as usize {
                    let packed = r.take(counts[channel * height as usize + line])?;
                    plane.extend(unpackbits(packed, row)?);
                }
                planes.push(deep::plane(&plane, depth));
            }
            planes
        }
        other => return Err(format!("Photoshop compression {other} is not read yet")),
    };
    for (slot, plane) in planes.iter().enumerate() {
        for (index, value) in plane.0.iter().enumerate().take(area) {
            merged[index * step + slot] = *value;
        }
        for (index, value) in plane.1.iter().enumerate().take(area) {
            merged_fine[index * step + slot] = *value;
        }
    }
    Ok((merged, merged_fine))
}

/// Undoes zip prediction: each sample of a row of `row` bytes was stored
/// as its difference from the one before (samples of `bytes` bytes).
fn unpredict(plane: &mut [u8], row: usize, bytes: usize) {
    if row == 0 {
        return;
    }
    for line in plane.chunks_mut(row) {
        if bytes == 2 {
            let mut last = 0_u16;
            for pair in line.as_chunks_mut::<2>().0 {
                last = last.wrapping_add(u16::from_be_bytes(*pair));
                *pair = last.to_be_bytes();
            }
        } else {
            for i in 1..line.len() {
                line[i] = line[i].wrapping_add(line[i - 1]);
            }
        }
    }
}

/// One channel's data (its compression, then its pixels) as a plane.
fn channel_plane(
    data: &[u8],
    width: u32,
    height: u32,
    big: bool,
    depth: u16,
) -> Result<deep::Plane, String> {
    let compression = u16::from_be_bytes([data[0], data[1]]);
    let body = &data[2..];
    let bytes = usize::from(depth / 8);
    let row = width as usize * bytes;
    let area = width as usize * height as usize * bytes;
    match compression {
        0 => Ok(deep::plane(
            body.get(..area).ok_or("a channel is cut short")?,
            depth,
        )),
        2 | 3 => {
            let mut plane =
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(body, area.max(1))
                    .map_err(|_| "a channel does not inflate")?;
            if plane.len() < area {
                return Err("a channel is cut short".into());
            }
            if compression == 3 {
                unpredict(&mut plane, row, bytes);
            }
            Ok(deep::plane(&plane, depth))
        }
        1 => {
            let size = if big { 4 } else { 2 };
            let table = height as usize * size;
            let counts = body.get(..table).ok_or("a channel is cut short")?;
            let mut at = table;
            let mut plane = Vec::with_capacity(area);
            for count in counts.chunks_exact(size) {
                let count = if big {
                    u32::from_be_bytes([count[0], count[1], count[2], count[3]]) as usize
                } else {
                    u16::from_be_bytes([count[0], count[1]]) as usize
                };
                let end = at.checked_add(count).ok_or("a channel is cut short")?;
                let packed = body.get(at..end).ok_or("a channel is cut short")?;
                plane.extend(unpackbits(packed, row)?);
                at = end;
            }
            Ok(deep::plane(&plane, depth))
        }
        other => Err(format!("Photoshop compression {other} is not read yet")),
    }
}

/// PackBits for a single channel row.
fn packbits(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len() / 2 + 2);
    let mut at = 0;
    while at < row.len() {
        let mut run = 1;
        while at + run < row.len() && run < 128 && row[at + run] == row[at] {
            run += 1;
        }
        if run >= 2 {
            out.push((257 - run) as u8);
            out.push(row[at]);
            at += run;
            continue;
        }
        let start = at;
        while at < row.len() && at - start < 128 {
            if at + 1 < row.len() && row[at] == row[at + 1] {
                break;
            }
            at += 1;
        }
        out.push((at - start - 1) as u8);
        out.extend_from_slice(&row[start..at]);
    }
    out
}

/// PackBits undone, to `width` bytes.
fn unpackbits(packed: &[u8], width: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(width);
    let mut at = 0;
    while at < packed.len() && out.len() < width {
        let header = packed[at] as i8;
        at += 1;
        if header >= 0 {
            let count = header as usize + 1;
            out.extend_from_slice(packed.get(at..at + count).ok_or("a row is cut short")?);
            at += count;
        } else if header != -128 {
            let count = 1 - header as isize;
            let value = *packed.get(at).ok_or("a row is cut short")?;
            out.extend(std::iter::repeat_n(value, count as usize));
            at += 1;
        }
    }
    if out.len() != width {
        return Err("a Photoshop channel row does not fit its width".into());
    }
    Ok(out)
}

/// The layer name as a Pascal string padded to four bytes (at most 255
/// bytes; the Unicode name keeps the rest).
fn pascal_name(out: &mut Vec<u8>, name: &str) {
    let mut bytes: Vec<u8> = name
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .collect();
    bytes.truncate(255);
    out.push(bytes.len() as u8);
    out.extend_from_slice(&bytes);
    let padded = (bytes.len() + 1).div_ceil(4) * 4;
    out.extend(std::iter::repeat_n(0, padded - bytes.len() - 1));
}

/// The layer name in full, as UTF-16 (`luni`).
fn unicode_name(out: &mut Vec<u8>, name: &str) {
    let units: Vec<u16> = name.encode_utf16().collect();
    let mut data = Vec::with_capacity(4 + units.len() * 2);
    data.extend_from_slice(&(units.len() as u32).to_be_bytes());
    for unit in units {
        data.extend_from_slice(&unit.to_be_bytes());
    }
    while data.len() % 4 != 0 {
        data.push(0);
    }
    out.extend_from_slice(b"8BIMluni");
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&data);
}

struct Writer {
    bytes: Vec<u8>,
    big: bool,
}

impl Writer {
    /// Emit PackBits a row at a time and fill in the row table in place.
    fn rle(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        step: usize,
        slots: &[usize],
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            self.u16(0);
            return Ok(());
        }
        let mut table = self.row_table(height as usize * slots.len());
        let width = width as usize;
        let mut row = Vec::with_capacity(width);
        for &slot in slots {
            for source in pixels.chunks_exact(width * step) {
                row.clear();
                if slots.len() == 4 && slot != 3 {
                    row.extend(
                        source
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|p| matte::over_white(p[slot], p[3])),
                    );
                } else {
                    row.extend(source.iter().skip(slot).step_by(step).copied());
                }
                self.packed_row(&mut table, &row)?;
            }
        }
        Ok(())
    }

    /// Starts RLE data with a table for the lengths of `rows` rows, and
    /// says where it lies.
    fn row_table(&mut self, rows: usize) -> usize {
        self.u16(1);
        let at = self.bytes.len();
        let size = if self.big { 4 } else { 2 };
        self.bytes.resize(at + size * rows, 0);
        at
    }

    /// Packs one row and puts its length into the table at `at`, which
    /// moves on to the next row.
    fn packed_row(&mut self, at: &mut usize, row: &[u8]) -> Result<(), String> {
        let packed = packbits(row);
        if self.big {
            self.bytes[*at..*at + 4].copy_from_slice(&(packed.len() as u32).to_be_bytes());
            *at += 4;
        } else {
            let len = u16::try_from(packed.len())
                .map_err(|_| "a row is too long for PSD. Save as PSB")?;
            self.bytes[*at..*at + 2].copy_from_slice(&len.to_be_bytes());
            *at += 2;
        }
        self.bytes.extend_from_slice(&packed);
        Ok(())
    }

    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    /// A length that is 8 bytes in a `.psb`.
    fn long(&mut self, value: u64) {
        if self.big {
            self.bytes.extend_from_slice(&value.to_be_bytes());
        } else {
            self.u32(value as u32);
        }
    }

    fn reserve_u32(&mut self) -> usize {
        let at = self.bytes.len();
        self.u32(0);
        at
    }

    fn reserve_long(&mut self) -> usize {
        let at = self.bytes.len();
        self.long(0);
        at
    }

    /// The length of everything after the 4-byte field at `at`.
    fn fill_u32(&mut self, at: usize) {
        let length = (self.bytes.len() - at - 4) as u32;
        self.bytes[at..at + 4].copy_from_slice(&length.to_be_bytes());
    }

    fn fill_long(&mut self, at: usize) {
        if self.big {
            let length = (self.bytes.len() - at - 8) as u64;
            self.bytes[at..at + 8].copy_from_slice(&length.to_be_bytes());
        } else {
            self.fill_u32(at);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    big: bool,
}

impl<'a> Reader<'a> {
    fn length(&mut self) -> Result<usize, String> {
        usize::try_from(self.long()?).map_err(|_| "the document is damaged".into())
    }

    fn block(&mut self, size: usize) -> Result<Self, String> {
        Ok(Self {
            bytes: self.take(size)?,
            at: 0,
            big: self.big,
        })
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .ok_or("the document is damaged")?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or("the document is cut short")?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        let mut eight = [0; 8];
        eight.copy_from_slice(b);
        Ok(u64::from_be_bytes(eight))
    }

    fn long(&mut self) -> Result<u64, String> {
        if self.big {
            self.u64()
        } else {
            Ok(u64::from(self.u32()?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Psd {
        let (width, height) = (6_u32, 4_u32);
        let mut merged = vec![0_u8; (width * height * 4) as usize];
        for (index, pixel) in merged.chunks_mut(4).enumerate() {
            pixel.copy_from_slice(&[index as u8 * 10, 200, 7, 255]);
        }
        // A gradient layer, offset, half transparent in places.
        let mut ink = Vec::new();
        for index in 0..(3 * 2) {
            ink.extend_from_slice(&[
                255,
                index as u8 * 40,
                0,
                if index % 2 == 0 { 255 } else { 128 },
            ]);
        }
        let mut inside = PsdLayer::pixels("Inked \u{3042}", 2, 1, 3, 2, ink);
        inside.blend = blend_key("Multiply");
        inside.opacity = 200;
        inside.clip = true;
        let mut hidden = PsdLayer::pixels("Hidden", 0, 0, 6, 4, vec![9; 6 * 4 * 4]);
        hidden.visible = false;
        Psd {
            width,
            height,
            layers: vec![
                PsdLayer::pixels("Paper", 0, 0, 6, 4, vec![255; 6 * 4 * 4]),
                PsdLayer::folder("</Layer group>", PsdKind::FolderEnd),
                hidden,
                inside,
                PsdLayer::folder("Folder", PsdKind::FolderOpen { open: false }),
            ],
            merged,
            ..Psd::default()
        }
    }

    #[test]
    fn psd_and_psb_round_trip_layers_folders_and_styles() {
        for big in [false, true] {
            let psd = sample();
            let bytes = encode_psd(&psd, big).unwrap();
            assert_eq!(&bytes[..4], b"8BPS");
            assert_eq!(bytes[5], if big { 2 } else { 1 });
            let back = decode_psd(&bytes).unwrap();
            assert_eq!(back, psd, "big {big}");
        }
    }

    #[test]
    fn packbits_round_trips_runs_and_literals() {
        let mut row: Vec<u8> = (0..300).map(|i| (i % 7) as u8).collect();
        row.extend(std::iter::repeat_n(42, 500));
        row.extend([1, 2, 1, 1, 3]);
        let packed = packbits(&row);
        assert!(packed.len() < row.len());
        assert_eq!(unpackbits(&packed, row.len()).unwrap(), row);
        assert_eq!(unpackbits(&packbits(&[]), 0).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn blend_keys_go_both_ways() {
        for name in [
            "Normal",
            "Multiply",
            "Screen",
            "Overlay",
            "ColorDodge",
            "Luminosity",
            "PassThrough",
        ] {
            assert_eq!(blend_name(blend_key(name)), name);
        }
        assert_eq!(blend_name(*b"diss"), "Normal");
    }

    #[test]
    fn damaged_or_unknown_documents_are_refused() {
        assert!(decode_psd(b"nope").is_err());
        let mut bytes = encode_psd(&sample(), false).unwrap();
        bytes.truncate(bytes.len() / 2);
        assert!(decode_psd(&bytes).is_err());
        let too_big = Psd {
            width: PSD_MAX_SIDE + 1,
            height: 1,
            layers: Vec::new(),
            merged: vec![0; (PSD_MAX_SIDE as usize + 1) * 4],
            ..Psd::default()
        };
        assert!(encode_psd(&too_big, false).is_err());
    }

    #[test]
    fn layer_masks_round_trip_on_off_and_unlinked() {
        for big in [false, true] {
            let mut psd = sample();
            let ramp = |w: u32, h: u32| (0..w * h).map(|i| (i * 37 % 256) as u8).collect();
            psd.layers[2].mask = Some(PsdMask {
                left: -2,
                top: 1,
                width: 4,
                height: 3,
                pixels: ramp(4, 3),
                outside: 255,
                enabled: true,
                linked: true,
                fine: Vec::new(),
            });
            psd.layers[3].mask = Some(PsdMask {
                left: 3,
                top: 0,
                width: 2,
                height: 2,
                pixels: ramp(2, 2),
                outside: 0,
                enabled: false,
                linked: false,
                fine: Vec::new(),
            });
            // A folder carries a mask too.
            psd.layers[4].mask = Some(PsdMask {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                pixels: Vec::new(),
                outside: 0,
                enabled: true,
                linked: true,
                fine: Vec::new(),
            });
            let bytes = encode_psd(&psd, big).unwrap();
            assert_eq!(decode_psd(&bytes).unwrap(), psd, "big {big}");
        }
        let mut wrong = sample();
        wrong.layers[0].mask = Some(PsdMask {
            left: 0,
            top: 0,
            width: 2,
            height: 2,
            pixels: vec![1],
            outside: 0,
            enabled: true,
            linked: true,
            fine: Vec::new(),
        });
        assert!(encode_psd(&wrong, false).is_err());
    }

    #[test]
    fn the_resolution_is_written_and_read() {
        let psd = sample();
        let plain = encode_psd(&psd, false).unwrap();
        assert_eq!(
            psd_info(&plain).unwrap(),
            PsdInfo {
                depth: 8,
                dpi: None
            }
        );
        for dpi in [72.0, 350.0, 600.5] {
            let bytes = encode_psd_at(&psd, false, Some(dpi)).unwrap();
            let info = psd_info(&bytes).unwrap();
            assert!((info.dpi.unwrap() - dpi).abs() < 1e-3, "{dpi}");
            assert_eq!(decode_psd(&bytes).unwrap(), psd);
        }
        // Pixels per centimeter read as per inch.
        let mut block = resolution_block(100.0);
        block[16..18].copy_from_slice(&2_u16.to_be_bytes());
        assert!((resolution(&block).unwrap() - 254.0).abs() < 1e-3);
        // A resource before it, with a name of odd length, is stepped over.
        let mut both = b"8BIM\x03\xed\x03abc\x00\x00\x00\x03xyz\x00".to_vec();
        both.extend(resolution_block(300.0));
        assert!((resolution(&both).unwrap() - 300.0).abs() < 1e-3);
        assert_eq!(resolution(b"8BIM\x03\xed\x00\x00\xff\xff\xff\xff"), None);
    }

    /// A 16-bit document of `width` by `height` with one layer whose four
    /// channels are stored raw, RLE, zip and zip with prediction, and a
    /// raw merged picture; each sample is `value(x, y, channel)`.
    fn sixteen_bit(width: u32, height: u32, value: impl Fn(u32, u32, usize) -> u16) -> Vec<u8> {
        let plane = |channel: usize| -> Vec<u8> {
            let mut out = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    out.extend_from_slice(&value(x, y, channel).to_be_bytes());
                }
            }
            out
        };
        let row = width as usize * 2;
        let channel_data = |channel: usize, compression: u16| -> Vec<u8> {
            let raw = plane(channel);
            let mut out = compression.to_be_bytes().to_vec();
            match compression {
                0 => out.extend(raw),
                1 => {
                    let rows: Vec<Vec<u8>> = raw.chunks(row).map(packbits).collect();
                    for packed in &rows {
                        out.extend_from_slice(&(packed.len() as u16).to_be_bytes());
                    }
                    for packed in rows {
                        out.extend(packed);
                    }
                }
                2 => out.extend(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)),
                _ => {
                    let mut predicted = raw.clone();
                    for line in predicted.chunks_mut(row) {
                        let samples: Vec<u16> = line
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| u16::from_be_bytes(*pair))
                            .collect();
                        for (i, pair) in line.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                            let before = if i == 0 { 0 } else { samples[i - 1] };
                            *pair = samples[i].wrapping_sub(before).to_be_bytes();
                        }
                    }
                    out.extend(miniz_oxide::deflate::compress_to_vec_zlib(&predicted, 6));
                }
            }
            out
        };
        let mut w = Writer {
            bytes: Vec::new(),
            big: false,
        };
        w.bytes.extend_from_slice(b"8BPS");
        w.u16(1);
        w.bytes.extend_from_slice(&[0; 6]);
        w.u16(4);
        w.u32(height);
        w.u32(width);
        w.u16(16);
        w.u16(3);
        w.u32(0);
        w.u32(0);
        let section = w.reserve_long();
        let info = w.reserve_long();
        w.u16((-1_i16) as u16);
        // Alpha raw, red RLE, green zip, blue zip with prediction.
        let channels: Vec<(i16, Vec<u8>)> = vec![
            (-1, channel_data(3, 0)),
            (0, channel_data(0, 1)),
            (1, channel_data(1, 2)),
            (2, channel_data(2, 3)),
        ];
        w.i32(0);
        w.i32(0);
        w.i32(height as i32);
        w.i32(width as i32);
        w.u16(4);
        for (id, data) in &channels {
            w.u16(*id as u16);
            w.u32(data.len() as u32);
        }
        w.bytes.extend_from_slice(b"8BIMnorm");
        w.bytes.extend_from_slice(&[255, 0, 8, 0]);
        let extra = w.reserve_u32();
        w.u32(0);
        w.u32(0);
        pascal_name(&mut w.bytes, "Deep");
        w.fill_u32(extra);
        for (_, data) in channels {
            w.bytes.extend(data);
        }
        if (w.bytes.len() - info - 4) % 2 == 1 {
            w.bytes.push(0);
        }
        w.fill_long(info);
        w.u32(0);
        w.fill_long(section);
        w.u16(0);
        for channel in [0, 1, 2, 3] {
            w.bytes.extend(plane(channel));
        }
        w.bytes
    }

    #[test]
    fn sixteen_bit_documents_read_at_full_depth() {
        let (width, height) = (37_u32, 5_u32);
        let value = |x: u32, y: u32, channel: usize| -> u16 {
            ((x * 1777 + y * 9001 + channel as u32 * 12_345) % 65_536) as u16
        };
        let bytes = sixteen_bit(width, height, value);
        assert_eq!(psd_info(&bytes).unwrap().depth, 16);
        let psd = decode_psd(&bytes).unwrap();
        let eight = |v: u16| ((u32::from(v) * 255 + 32_767) / 65_535) as u8;
        assert!(psd.deep);
        let layer = &psd.layers[0];
        assert_eq!(
            (layer.name.as_str(), layer.width, layer.height),
            ("Deep", width, height)
        );
        for y in 0..height {
            for x in 0..width {
                let at = ((y * width + x) * 4) as usize;
                let want: Vec<u8> = (0..4).map(|c| eight(value(x, y, c))).collect();
                assert_eq!(&layer.pixels[at..at + 4], &want[..], "layer at {x},{y}");
                assert_eq!(&psd.merged[at..at + 4], &want[..], "merged at {x},{y}");
                for (bytes, fine) in [
                    (&layer.pixels, &layer.fine),
                    (&psd.merged, &psd.merged_fine),
                ] {
                    for c in 0..4 {
                        let back = sue_core::join16(bytes[at + c], fine[at + c]);
                        // One value in 257 has no exact fine part.
                        assert!(value(x, y, c) - back <= 1, "{x},{y},{c}");
                    }
                }
            }
        }
        // The ends of the range land on the ends.
        assert_eq!((eight(0), eight(65_535), eight(32_896)), (0, 255, 128));
        // Cut anywhere, it fails cleanly.
        for cut in (0..bytes.len()).step_by(13) {
            let _ = decode_psd(&bytes[..cut]);
        }
        let mut deeper = bytes.clone();
        deeper[22..24].copy_from_slice(&32_u16.to_be_bytes());
        assert!(decode_psd(&deeper).unwrap_err().contains("32-bit"));
    }

    /// Photoshop keeps the layers of a 16-bit document in an `Lr16`
    /// block after the global mask info, with the layer info left empty.
    #[test]
    fn sixteen_bit_layers_kept_in_an_lr16_block_are_read() {
        let (width, height) = (9_u32, 4_u32);
        let value = |x: u32, y: u32, channel: usize| -> u16 {
            ((x * 7001 + y * 333 + channel as u32 * 20_000) % 65_536) as u16
        };
        let plain = sixteen_bit(width, height, value);
        let want = decode_psd(&plain).unwrap();
        // Header, color mode and resources take 34 bytes; then the
        // section's length, the layer info's length and the layer info.
        let length = |at: usize| u32::from_be_bytes(plain[at..at + 4].try_into().unwrap());
        let info = length(38) as usize;
        let body = &plain[42..42 + info];
        let rest = &plain[42 + info + 4..];
        for (signature, padding) in [(b"8BIM", 0), (b"8B64", 3)] {
            let mut block = Vec::new();
            // An unknown block first, which is stepped over.
            block.extend_from_slice(b"8BIMPatt");
            block.extend_from_slice(&3_u32.to_be_bytes());
            block.extend_from_slice(&[1, 2, 3]);
            block.extend(std::iter::repeat_n(0, padding));
            block.extend_from_slice(signature);
            block.extend_from_slice(b"Lr16");
            block.extend_from_slice(&(info as u32).to_be_bytes());
            block.extend_from_slice(body);
            let mut bytes = plain[..34].to_vec();
            bytes.extend_from_slice(&((4 + 4 + block.len()) as u32).to_be_bytes());
            bytes.extend_from_slice(&0_u32.to_be_bytes());
            bytes.extend_from_slice(&0_u32.to_be_bytes());
            bytes.extend(block);
            bytes.extend_from_slice(rest);
            assert_eq!(decode_psd(&bytes).unwrap(), want, "padding {padding}");
            for cut in 34..bytes.len() {
                let _ = decode_psd(&bytes[..cut]);
            }
        }
    }

    #[test]
    fn eight_bit_zip_channels_with_prediction_are_read() {
        let mut row = vec![10_u8, 12, 15, 15, 200, 3];
        let original = row.clone();
        for i in (1..row.len()).rev() {
            row[i] = row[i].wrapping_sub(row[i - 1]);
        }
        unpredict(&mut row, 6, 1);
        assert_eq!(row, original);
    }
}
