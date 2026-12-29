//! Fix the time scale of a constant-rate movie produced by our system encoder.
//!
//! Windows writes e.g. 29,970 ticks per second and 1,000 ticks per sample
//! for both 30000/1001 and 2997/100. Setting frame timestamps on the sink
//! writer alone cannot distinguish those two timelines. Keep the compressed
//! samples intact and give each frame the exact number of media ticks.

use super::{MovieError, Rate, mp4_boxes, mp4_child, mp4_header, mp4_u32};

mod audio;

fn child_mut<'a>(body: &'a mut [u8], kind: &[u8; 4]) -> Option<&'a mut [u8]> {
    let mut matches = mp4_boxes(body)?.into_iter().filter(|b| &b.kind == kind);
    let found = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let whole = &mut body[found.start..found.start + found.len];
    let skip = mp4_header(whole);
    whole.get_mut(skip..)
}

fn put(data: &mut [u8], at: usize, n: u32) -> Option<()> {
    data.get_mut(at..at.checked_add(4)?)?
        .copy_from_slice(&n.to_be_bytes());
    Some(())
}

// mvhd and mdhd put the time scale after the creation and modification
// times. A v1 header has two 64-bit timestamps instead of two 32-bit ones.
fn scale_index(data: &[u8]) -> Option<usize> {
    match data.first()? {
        0 => Some(12),
        1 => Some(20),
        _ => None,
    }
}

fn set_duration(data: &mut [u8], track: bool, ticks: u64) -> Option<()> {
    let index = scale_index(data)? + if track { 8 } else { 4 };
    if data[0] == 0 {
        let ticks = u32::try_from(ticks).ok()?;
        if ticks == u32::MAX {
            return None;
        }
        put(data, index, ticks)
    } else {
        data.get_mut(index..index + 8)?
            .copy_from_slice(&ticks.to_be_bytes());
        Some(())
    }
}

fn track_duration(trak: &[u8]) -> Option<u64> {
    let header = mp4_child(trak, b"tkhd")?;
    let at = scale_index(header)? + 8;
    if header[0] == 0 {
        Some(u64::from(mp4_u32(header, at)?))
    } else {
        Some(u64::from_be_bytes(header.get(at..at + 8)?.try_into().ok()?))
    }
}

struct Timing {
    frames: u64,
    rate: Rate,
    old_scale: u32,
    scale: u32,
    delta: u32,
}

impl Timing {
    fn new(frames: u64, rate: Rate, old_scale: u32) -> Option<Self> {
        let n = rate.numerator();
        let d = rate.denominator();
        if old_scale == 0 || frames == 0 {
            return None;
        }
        // Preserve an encoder scale that already represents the exact rate,
        // provided the full duration still fits a version-zero media header.
        let k = if old_scale.is_multiple_of(n)
            && u128::from(frames) * u128::from(d) * u128::from(old_scale / n) < u128::from(u32::MAX)
        {
            old_scale / n
        } else {
            1
        };
        Some(Self {
            frames,
            rate,
            old_scale,
            scale: n.checked_mul(k)?,
            delta: d.checked_mul(k)?,
        })
    }

    // Composition timestamps are relative to decode time. A reordered
    // picture must keep the same displacement in frames, including negative
    // displacements in version-one composition tables.
    fn shift(&self, ticks: i64) -> Option<i64> {
        let unit = i128::from(self.old_scale) * i128::from(self.rate.denominator());
        let value = i128::from(ticks) * i128::from(self.rate.numerator());
        let offset = (value + value.signum() * (unit / 2)) / unit;
        // Refuse arbitrary presentation times. The only allowed discrepancy
        // is rounding of the encoder's constant cadence.
        if (value - offset * unit).abs() * 8 > unit {
            return None;
        }
        i64::try_from(offset.checked_mul(i128::from(self.delta))?).ok()
    }

    fn table(&self, data: &mut [u8], composition: bool) -> Option<()> {
        let signed = match data.first()? {
            0 => false,
            1 if composition => true,
            _ => return None,
        };
        let runs = usize::try_from(mp4_u32(data, 4)?).ok()?;
        let body = data.get_mut(8..)?;
        if body.len() != runs.checked_mul(8)? {
            return None;
        }
        let mut total = 0_u64;
        for entry in body.as_chunks_mut::<8>().0 {
            let count = mp4_u32(entry, 0)?;
            if count == 0 {
                return None;
            }
            total = total.checked_add(u64::from(count))?;
            let raw = mp4_u32(entry, 4)?;
            let old = if signed {
                i64::from(raw.cast_signed())
            } else {
                i64::from(raw)
            };
            let mapped = self.shift(old)?;
            if !composition && mapped != i64::from(self.delta) {
                return None;
            }
            let new = if signed {
                i32::try_from(mapped).ok()?.cast_unsigned()
            } else {
                u32::try_from(mapped).ok()?
            };
            put(entry, 4, new)?;
        }
        (total == self.frames).then_some(())
    }

    fn rewrite(&self, track: &mut [u8], duration: u64) -> Option<()> {
        // Sue adds the video edit list for B frames *after* this pass.
        // A pre-existing edit or composition shift would also need scaling.
        if mp4_child(track, b"edts").is_some() {
            return None;
        }
        set_duration(child_mut(track, b"tkhd")?, true, duration)?;
        let media = child_mut(track, b"mdia")?;
        let mdhd = child_mut(media, b"mdhd")?;
        let scale_at = scale_index(mdhd)?;
        put(mdhd, scale_at, self.scale)?;
        set_duration(mdhd, false, self.frames.checked_mul(u64::from(self.delta))?)?;
        let stbl = child_mut(child_mut(media, b"minf")?, b"stbl")?;
        if mp4_child(stbl, b"cslg").is_some() {
            return None;
        }
        if u64::from(mp4_u32(mp4_child(stbl, b"stsz")?, 8)?) != self.frames {
            return None;
        }
        self.table(child_mut(stbl, b"stts")?, false)?;
        if mp4_child(stbl, b"ctts").is_some() {
            self.table(child_mut(stbl, b"ctts")?, true)?;
        }
        Some(())
    }
}

fn correct(index: &mut [u8], rate: Rate, frames: u64) -> Option<()> {
    let mut video = None;
    let mut longest = 0;
    let mut other_tracks = false;
    for b in mp4_boxes(index)? {
        if &b.kind == b"mvex" {
            return None;
        }
        if &b.kind != b"trak" {
            continue;
        }
        let whole = &index[b.start..b.start + b.len];
        let header = mp4_header(whole);
        let track = whole.get(header..)?;
        let media = mp4_child(track, b"mdia")?;
        let handler = mp4_child(media, b"hdlr")?.get(8..12)?;
        if handler == b"vide" {
            if video.is_some() {
                return None;
            }
            let mdhd = mp4_child(media, b"mdhd")?;
            let clock = Timing::new(frames, rate, mp4_u32(mdhd, scale_index(mdhd)?)?)?;
            video = Some((b.start + header..b.start + b.len, clock));
        } else {
            longest = longest.max(track_duration(track)?);
            other_tracks = true;
        }
    }
    let (track, clock) = video?;
    let movie = child_mut(index, b"mvhd")?;
    let at = scale_index(movie)?;
    if !other_tracks {
        put(movie, at, clock.scale)?;
    }
    let scale = mp4_u32(movie, at)?;
    if scale == 0 {
        return None;
    }
    let n = u128::from(rate.numerator());
    let ticks = u128::from(frames) * u128::from(rate.denominator()) * u128::from(scale);
    let duration = u64::try_from((ticks + n / 2) / n).ok()?;
    if duration == 0 {
        return None;
    }
    set_duration(movie, false, duration.max(longest))?;
    clock.rewrite(&mut index[track], duration)
}

/// Set the exact picture rate on a fresh constant-frame-rate MP4 from
/// Sue's system encoder, before relocating the index or adding edit lists.
/// Only the movie index is copied. Picture bytes, sound, offsets and box
/// lengths stay in place. This is not for imported or variable-rate media.
///
/// # Errors
/// Returns a rate error without altering the file if the system layout,
/// sample count, time scale or duration cannot represent the requested cut.
pub fn mp4_set_cadence(bytes: &mut [u8], rate: Rate, frames: u64) -> Result<(), MovieError> {
    let index = child_mut(bytes, b"moov").ok_or(MovieError::BadRate)?;
    let mut draft = index.to_vec();
    correct(&mut draft, rate, frames).ok_or(MovieError::BadRate)?;
    index.copy_from_slice(&draft);
    Ok(())
}

#[cfg(test)]
mod tests;
