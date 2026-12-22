//! A portable motion contains a name and seven ordered channels. Decode
//! only this fixed schema. No external entity references, nested dynamic
//! values, brushes or bitmaps are needed to share a preset.

use super::*;
use sue_core::codec::{Reader, Writer};
use sue_core::{Preset, PresetLibrary, Properties};

/// Bound both native file reads and imports passed directly as bytes.
pub const FILE_LIMIT: usize = 8 * 1024 * 1024;
/// The user library is read only when the dialog opens or changes it.
pub const LIBRARY_LIMIT: usize = 32 * 1024 * 1024;
const LIMIT: usize = 2048;
const MAGIC: &[u8] = b"SUE.MOTION\x01";
const LIBRARY: &[u8] = b"SUE.MOTIONS\x01";
const DATA: &str = "curves";

fn invalid() -> String {
    tr!("motion-invalid")
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name == name.trim()
        && name.len() <= 256
        && !name.chars().any(char::is_control)
}

fn number(value: f64) -> bool {
    value.is_finite() && value.abs() <= 1.0e9
}

impl Motion {
    /// Presets of a layer or folder have a different target from cameras.
    #[must_use]
    pub fn target(camera: bool) -> &'static str {
        if camera {
            "anim.motion.camera"
        } else {
            "anim.motion.layer"
        }
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if !(1..=100_000).contains(&self.frames)
            || !self.size.iter().all(|side| (1..=1_000_000).contains(side))
            || !(0.01..=10_000.0).contains(&self.rate.as_f64())
            || self.channels.iter().all(Vec::is_empty)
        {
            return Err(invalid());
        }
        for channel in self.active() {
            let points = &self.channels[channel];
            if points[0].frame != 0 || points.last().is_none_or(|p| p.frame != self.frames - 1) {
                return Err(invalid());
            }
            for (i, point) in points.iter().enumerate() {
                if !number(point.value)
                    || point.frame >= self.frames
                    || (i > 0 && points[i - 1].frame >= point.frame)
                {
                    return Err(invalid());
                }
                if let Interpolation::Bezier { out, incoming } = point.interpolation {
                    let right = points
                        .get(i + 1)
                        .filter(|p| p.frame > point.frame && p.frame < self.frames)
                        .ok_or_else(invalid)?;
                    let span = when(right.frame - point.frame, self.rate).seconds();
                    if !out.into_iter().chain(incoming).all(number)
                        || out[0] < 0.0
                        || incoming[0] > 0.0
                        || out[0] - incoming[0] > span + 1e-8
                    {
                        return Err(invalid());
                    }
                } else if point.manual {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }

    /// Pack the named motion into Sue's normal preset library.
    pub fn preset(&self, name: &str) -> Result<Preset, String> {
        if !valid_name(name.trim()) {
            return Err(tr!("motion-name-required"));
        }
        self.validate()?;
        let mut out = Writer::new();
        out.u32(self.size[0]);
        out.u32(self.size[1]);
        out.u32(self.frames);
        out.u32(self.rate.numerator());
        out.u32(self.rate.denominator());
        for points in &self.channels {
            out.len(points.len());
            for point in points {
                out.u32(point.frame);
                out.f64(point.value);
                match point.interpolation {
                    Interpolation::Constant => out.u8(0),
                    Interpolation::Linear => out.u8(1),
                    Interpolation::Bezier { out: arm, incoming } => {
                        out.u8(if point.manual { 3 } else { 2 });
                        for value in arm.into_iter().chain(incoming) {
                            out.f64(value);
                        }
                    }
                }
            }
            if out.as_bytes().len() > FILE_LIMIT - 512 {
                return Err(tr!("motion-file-too-large"));
            }
        }
        let mut values = Properties::new();
        values.set(DATA, Value::Bytes(out.into_bytes()));
        Ok(Preset::new(name.trim(), Self::target(self.camera), values))
    }

    /// Read a preset made by this module after checking its kind, names,
    /// offsets, endpoint coverage, handle ordering and finite coordinates.
    pub fn from_preset(preset: &Preset) -> Result<Self, String> {
        let camera = preset.target == Self::target(true);
        let Some(Value::Bytes(bytes)) = preset.values.get(DATA) else {
            return Err(invalid());
        };
        if !valid_name(&preset.name)
            || preset.target != Self::target(camera)
            || bytes.len() > FILE_LIMIT
            || preset.values.len() != 1
        {
            return Err(invalid());
        }
        let mut input = Reader::new(bytes);
        let mut read = || -> Option<Self> {
            let size = [input.u32().ok()?, input.u32().ok()?];
            let frames = input.u32().ok()?;
            let (num, den) = (input.u32().ok()?, input.u32().ok()?);
            if num == 0 || den == 0 || !(1..=100_000).contains(&frames) {
                return None;
            }
            let mut motion = Self {
                camera,
                size,
                rate: Rate::new(num, den),
                frames,
                channels: Default::default(),
            };
            for points in &mut motion.channels {
                let count = input.len(13).ok()?;
                if count > frames as usize {
                    return None;
                }
                points.reserve(count);
                for _ in 0..count {
                    let frame = input.u32().ok()?;
                    let value = input.f64().ok()?;
                    let tag = input.u8().ok()?;
                    let interpolation = match tag {
                        0 => Interpolation::Constant,
                        1 => Interpolation::Linear,
                        2 | 3 => Interpolation::Bezier {
                            out: [input.f64().ok()?, input.f64().ok()?],
                            incoming: [input.f64().ok()?, input.f64().ok()?],
                        },
                        _ => return None,
                    };
                    points.push(Point {
                        frame,
                        value,
                        interpolation,
                        manual: tag == 3,
                    });
                }
            }
            input.is_empty().then_some(motion)
        };
        let motion = read().ok_or_else(invalid)?;
        motion.validate()?;
        Ok(motion)
    }
}

/// A single, portable .suemotion file.
pub fn encode(preset: &Preset) -> Result<Vec<u8>, String> {
    let motion = Motion::from_preset(preset)?;
    let Some(Value::Bytes(data)) = preset.values.get(DATA) else {
        return Err(invalid());
    };
    let mut out = Writer::new();
    out.raw(MAGIC);
    out.str(&preset.name);
    out.bool(motion.camera);
    out.bytes(data);
    if out.as_bytes().len() > FILE_LIMIT {
        return Err(tr!("motion-file-too-large"));
    }
    Ok(out.into_bytes())
}

/// Validate one portable preset without touching the library.
pub fn decode(bytes: &[u8]) -> Result<Preset, String> {
    if bytes.len() > FILE_LIMIT {
        return Err(tr!("motion-file-too-large"));
    }
    let mut input = Reader::new(bytes.strip_prefix(MAGIC).ok_or_else(invalid)?);
    let name = input.bytes().map_err(|_| invalid())?;
    if name.len() > 256 {
        return Err(invalid());
    }
    let name = std::str::from_utf8(name).map_err(|_| invalid())?;
    let camera = input.bool().map_err(|_| invalid())?;
    let data = input.bytes().map_err(|_| invalid())?;
    if !valid_name(name) || !input.is_empty() {
        return Err(invalid());
    }
    let mut values = Properties::new();
    values.set(DATA, Value::Bytes(data.to_vec()));
    let preset = Preset::new(name, Motion::target(camera), values);
    Motion::from_preset(&preset)?;
    Ok(preset)
}

/// One checked snapshot. Failure leaves the previous file intact.
pub fn library_bytes(library: &PresetLibrary) -> Result<Vec<u8>, String> {
    let mut out = Writer::new();
    out.raw(LIBRARY);
    let count = library.iter().count();
    if count > LIMIT {
        return Err(tr!("motion-library-full"));
    }
    out.len(count);
    for preset in library.iter() {
        let bytes = encode(preset)?;
        if out.as_bytes().len() + bytes.len() + 10 > LIBRARY_LIMIT {
            return Err(tr!("motion-library-full"));
        }
        out.bytes(&bytes);
    }
    Ok(out.into_bytes())
}

/// A library with a duplicate name on one target is invalid. Never
/// silently keep a subset and overwrite the only copy on the next edit.
pub fn read_library(bytes: &[u8]) -> Result<PresetLibrary, String> {
    if bytes.len() > LIBRARY_LIMIT {
        return Err(tr!("motion-library-full"));
    }
    let mut input = Reader::new(bytes.strip_prefix(LIBRARY).ok_or_else(invalid)?);
    let count = input.len(1).map_err(|_| invalid())?;
    if count > LIMIT {
        return Err(tr!("motion-library-full"));
    }
    let mut library = PresetLibrary::new();
    for _ in 0..count {
        let entry = input.bytes().map_err(|_| invalid())?;
        if library.add(decode(entry)?).is_some() {
            return Err(invalid());
        }
    }
    if !input.is_empty() {
        return Err(invalid());
    }
    Ok(library)
}
