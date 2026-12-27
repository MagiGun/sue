//! A single unretimed image clip. Positions in an action mixer use the
//! mixer's clock, which can differ from the document frame rate.

use super::tree::{self, Data, Node};
use super::{ClipCel, ClipDocument, ClipLayer, ClipTimeline, Row};
use crate::sqlite::Value;
use std::collections::HashMap;

const MAX_MIXER: usize = 1 << 20;

pub(super) struct Mixers<'a> {
    chunks: HashMap<&'a [u8], &'a [u8]>,
    remaining: usize,
}

impl<'a> Mixers<'a> {
    pub fn new(doc: &'a ClipDocument) -> Option<Self> {
        let mut chunks = HashMap::new();
        if doc.foreign.chunks.len() > 65_536 {
            return None;
        }
        for chunk in &doc.foreign.chunks {
            let data = &chunk.data;
            if chunk.kind != *b"Exta" || !data.starts_with(&40_u64.to_be_bytes()) {
                continue;
            }
            let id = data.get(8..48)?;
            if !id.starts_with(b"extrnlid") {
                continue;
            }
            if chunks.insert(id, &data[48..]).is_some() {
                return None;
            }
        }
        Some(Self {
            chunks,
            remaining: 16 << 20,
        })
    }

    fn unpack(&mut self, id: &[u8], size: i64) -> Option<Vec<u8>> {
        let size = usize::try_from(size).ok()?;
        if !(20..=MAX_MIXER).contains(&size) || id.len() != 40 {
            return None;
        }
        let data = self.chunks.get(id)?;
        // Exta uses a big-endian payload size. The action mixer itself
        // prefixes its zlib stream with a little-endian byte count.
        let payload = u64::from_be_bytes(data.get(..8)?.try_into().ok()?);
        let compressed = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?);
        let stream = data.get(12..)?;
        if payload != (data.len() - 8) as u64
            || compressed as usize != stream.len()
            || stream.len() > MAX_MIXER
        {
            return None;
        }
        self.remaining = self.remaining.checked_sub(size + stream.len())?;
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(stream, size).ok()?;
        (raw.len() == size).then_some(raw)
    }

    // Where both precisions are present they must describe the same
    // exposures. Do not use a stale fallback if the other copy is broken.
    pub fn track(
        &mut self,
        row: Row<'_>,
        timeline: &ClipTimeline,
        folder: Option<&ClipLayer>,
    ) -> Option<Vec<ClipCel>> {
        let mut result = None;
        for (column, size, wide) in [
            ("TrackActionMixer2", "TrackActionMixer2Size", true),
            ("TrackActionMixer", "TrackActionMixerSize", false),
        ] {
            let Some(id) = row.get(column).filter(|v| !matches!(v, Value::Null)) else {
                if !matches!(row.get(size), None | Some(Value::Null | Value::Integer(0))) {
                    return None;
                }
                continue;
            };
            let raw = self.unpack(id.bytes()?, row.int(size)?)?;
            let root = tree::parse(&raw, wide)?;
            let keys = exposures(&root, timeline, folder)?;
            if result.as_ref().is_some_and(|other| other != &keys) {
                return None;
            }
            result = Some(keys);
        }
        result
    }
}

fn exposures(
    root: &Node<'_>,
    timeline: &ClipTimeline,
    folder: Option<&ClipLayer>,
) -> Option<Vec<ClipCel>> {
    let general = root.child("General")?;
    let action = general.child("ActionNodeClip")?;
    let clip = action.child("TimeClip")?;
    let motion = action.child("MotionClip")?;
    let blend = action.child("MotionBlend")?;
    let rate = action.child("TimeInfo")?.number("Rate")?;
    let anim = action.child("AnimInfo")?;
    // Multiple clips, shifts, time stretching and blends need their
    // own mapping. Never promote their raw local times to global keys.
    if general.children.len() != 1
        || action.children.len() != 5
        || clip.children.len() != 3
        || motion.children.len() != 3
        || blend.children.len() != 3
        || action.child("TimeInfo")?.children.len() != 1
        || !(1.0..=10_000.0).contains(&rate)
        || clip.number("Start")? != 0.
        || motion.number("Start")? != 0.
        || clip.number("End")? != motion.number("End")?
        || clip.number("Rate")? != rate
        || motion.number("Rate")? != rate
        || blend.number("BlendEnable")? != 0.
        || blend.number("ShiftBlend")? != 0.
        || blend.number("NextBlend")? != 0.
    {
        return None;
    }
    let frame = |t: f64| {
        let f = t * f64::from(timeline.fps) / rate;
        let rounded = f.round();
        (t >= 0. && (f - rounded).abs() < 0.001 && rounded <= f64::from(timeline.frames))
            .then_some(rounded as u32)
    };
    let end = frame(clip.number("End")?)?;
    let Some(folder) = folder else {
        return (anim.children.is_empty() && end == timeline.frames).then(Vec::new);
    };
    let param = anim.child("Param")?;
    let curve = anim.child("FCurve")?;
    if anim.children.len() != 2
        || curve.children.len() != 7
        || param.attr("Name")? != "ImageCelName"
        || curve.attr("Type")? != "ImageCelName"
    {
        return None;
    }
    let Data::Numbers(times) = &curve.child("Frame")?.value else {
        return None;
    };
    let Data::Numbers(values) = &curve.child("Value")?.value else {
        return None;
    };
    let Data::Strings(tags) = &curve.child("Tag")?.value else {
        return None;
    };
    let Data::Strings(interp) = &curve.child("Interp")?.value else {
        return None;
    };
    let Data::Bytes(revise) = &curve.child("ReviseConstant")?.value else {
        return None;
    };
    let n = times.len();
    if times.first() != Some(&0.)
        || values.len() != n
        || tags.len() != n
        || interp.len() != n
        || !interp.iter().all(|&s| s == "Constant")
        || revise.len() != n
        || !revise.iter().all(|&b| b == 1)
    {
        return None;
    }
    for name in ["LeftSlope", "RightSlope"] {
        let Data::Numbers(slopes) = &curve.child(name)?.value else {
            return None;
        };
        if slopes.len() != n || !slopes.iter().all(|&s| s == 0.) {
            return None;
        }
    }

    let mut children = HashMap::new();
    for (index, layer) in (0_u32..).zip(&folder.children) {
        if layer.name.len() > 255 || children.insert(layer.name.as_str(), index).is_some() {
            return None;
        }
    }
    let mut cels = Vec::with_capacity(n + 1);
    let mut names = HashMap::new();
    for ((&time, &value), &tag) in times.iter().zip(values).zip(tags) {
        let at = frame(time)?;
        if at >= end
            || cels.last().is_some_and(|cel: &ClipCel| cel.frame >= at)
            || tag.is_empty()
            || tag.chars().any(char::is_control)
            || value.fract() != 0.
            || !(0.0..=100_000.).contains(&value)
            || names
                .insert(value as i32, tag)
                .is_some_and(|old| old != tag)
        {
            return None;
        }
        // Tag is a name, not an ordinal. Folder cels are direct children
        // too, and the numbered paint layers inside them are not candidates.
        let child = *children.get(tag)?;
        cels.push(ClipCel {
            frame: at,
            child: Some(child),
        });
    }
    let Data::Number(default) = param.value else {
        return None;
    };
    if default.fract() != 0. || *names.get(&(default as i32))? != param.attr("Tag")? {
        return None;
    }
    if end < timeline.frames {
        cels.push(ClipCel {
            frame: end,
            child: None,
        });
    }
    Some(cels)
}
