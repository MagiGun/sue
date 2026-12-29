//! Finish one constant-rate export from the Windows sink. The video sets
//! the length of the movie. The sound can end earlier, even in the first
//! AAC packet. Its start is always zero, including any leading silence.

use super::super::{
    MovieSettings, MovieSound, mp4_add_edit, mp4_index_first, mp4_index_with_edits, mp4_reindex,
    mp4_wrap,
};
use super::{
    MovieError, Rate, child_mut, correct, mp4_boxes, mp4_child, mp4_header, mp4_set_cadence,
    mp4_u32, put, scale_index, set_duration,
};

impl MovieSettings {
    /// Finish a fresh MP4 from Sue's system sink with `frames` pictures
    /// and `samples` complete PCM frames handed to the AAC encoder.
    /// Do not use on imported files or media with its own edit lists.
    ///
    /// # Errors
    /// The encoder's index, packet count or clocks cannot represent the cut.
    pub fn finish_mp4(
        &self,
        mut bytes: Vec<u8>,
        frames: usize,
        samples: u64,
    ) -> Result<Vec<u8>, MovieError> {
        let (n, d) = self.rate;
        if frames == 0 {
            return Err(MovieError::NoFrames);
        }
        if n == 0 || d == 0 {
            return Err(MovieError::BadRate);
        }
        let rate = Rate::new(n, d);
        if samples == 0 {
            if d != 1 {
                mp4_set_cadence(&mut bytes, rate, frames as u64)?;
            }
            return Ok(mp4_index_first(&bytes).unwrap_or(bytes));
        }
        let sound = self.sound.ok_or(MovieError::NoSoundTrack)?;
        if samples > self.sound_frames(frames)
            || !matches!(sound.rate, 44_100 | 48_000)
            || !matches!(sound.channels, 1 | 2)
        {
            return Err(MovieError::BadSound);
        }
        let failed = || MovieError::Encoder("the MP4 sound timing cannot be written".to_owned());
        let boxes = mp4_boxes(&bytes).ok_or_else(failed)?;
        let mut indices = boxes.iter().filter(|b| &b.kind == b"moov");
        let moov = indices.next().ok_or_else(failed)?;
        if indices.next().is_some()
            || !boxes.iter().any(|b| &b.kind == b"mdat")
            || boxes.iter().any(|b| &b.kind == b"moof")
        {
            return Err(failed());
        }
        let whole = &bytes[moov.start..moov.start + moov.len];
        let mut index = whole.get(mp4_header(whole)..).ok_or_else(failed)?.to_vec();
        correct(&mut index, rate, frames as u64).ok_or(MovieError::BadRate)?;
        let edited = cut(&mut index, rate, frames as u64, sound, samples).ok_or_else(failed)?;
        let edited = mp4_index_with_edits(&edited);
        // Near 4 GiB moving the index could overflow 32-bit chunk offsets.
        // The sink writes it last, so we can replace it there instead.
        if moov.start + moov.len == bytes.len()
            && moov.start.saturating_add(edited.len()) > u32::MAX as usize
        {
            bytes.truncate(moov.start);
            bytes.extend_from_slice(&edited);
            return Ok(bytes);
        }
        mp4_reindex(&bytes, Some(edited))
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

// Prefer an exact movie time scale for both endpoints. A long cut or
// unusual custom rate can exceed the version-zero headers. In that case
// keep the audio sample clock and round the movie to its nearest tick.
fn clock(rate: Rate, frames: u64, hz: u32, samples: u64) -> Option<(u32, u64, u64)> {
    let n = u64::from(rate.numerator());
    let video = n / gcd(n, frames);
    let audio = u64::from(hz);
    let common = |a| video / gcd(video, a) * a;
    let full = u128::from(frames) * u128::from(rate.denominator());
    for scale in [common(audio), common(audio / gcd(audio, samples)), audio] {
        if scale > i32::MAX as u64 {
            continue;
        }
        let duration = (full * u128::from(scale) + u128::from(n / 2)) / u128::from(n);
        if duration >= u128::from(u32::MAX) && scale != audio {
            continue;
        }
        let sound = u128::from(samples) * u128::from(scale) / u128::from(audio);
        return Some((
            u32::try_from(scale).ok()?,
            u64::try_from(duration).ok()?,
            u64::try_from(sound).ok()?,
        ));
    }
    None
}

fn cut(
    index: &mut [u8],
    rate: Rate,
    frames: u64,
    sound: MovieSound,
    samples: u64,
) -> Option<Vec<u8>> {
    let mut video = None;
    let mut audio = None;
    for b in mp4_boxes(index)? {
        if &b.kind != b"trak" {
            continue;
        }
        let body = &index[b.start..b.start + b.len];
        let media = mp4_child(body.get(mp4_header(body)..)?, b"mdia")?;
        match mp4_child(media, b"hdlr")?.get(8..12)? {
            b"vide" if video.is_none() => {
                let table = mp4_child(mp4_child(media, b"minf")?, b"stbl")?;
                let desc = mp4_child(table, b"stsd")?;
                if mp4_u32(desc, 4)? != 1 || desc.get(12..16)? != b"avc1" {
                    return None;
                }
                video = Some(b);
            }
            b"soun" if audio.is_none() => audio = Some(b),
            _ => return None,
        }
    }
    let (video, audio) = (video?, audio?);
    let (scale, duration, played) = clock(rate, frames, sound.rate, samples)?;
    let mvhd = child_mut(index, b"mvhd")?;
    let at = scale_index(mvhd)?;
    put(mvhd, at, scale)?;
    set_duration(mvhd, false, duration)?;
    let track = &mut index[video.start..video.start + video.len];
    let header = mp4_header(track);
    set_duration(child_mut(&mut track[header..], b"tkhd")?, true, duration)?;
    let end = audio.start + audio.len;
    let track = &mut index[audio.start..end];
    let header = mp4_header(track);
    let body = &mut track[header..];
    set_duration(child_mut(body, b"tkhd")?, true, played)?;
    let mdia = child_mut(body, b"mdia")?;
    let mdhd = child_mut(mdia, b"mdhd")?;
    if mp4_u32(mdhd, scale_index(mdhd)?)? != sound.rate {
        return None;
    }
    set_duration(mdhd, false, samples)?;
    let stbl = child_mut(child_mut(mdia, b"minf")?, b"stbl")?;
    let table = packet_timing(stbl, sound, samples)?;
    let updated = replace(body, &[b"mdia", b"minf", b"stbl", b"stts"], &table)?;
    let edited = mp4_add_edit(&updated, played, 0)?;
    let inner = [&index[..audio.start], &edited, &index[end..]].concat();
    Some(mp4_wrap(b"moov", &inner))
}

// The sink writes AAC-LC in complete blocks of 1024 samples. Never infer
// the PCM count from mdhd, which Windows can round down by one sample.
fn packet_timing(stbl: &mut [u8], sound: MovieSound, samples: u64) -> Option<Vec<u8>> {
    let count = u32::try_from(samples.div_ceil(1024)).ok()?;
    let desc = child_mut(stbl, b"stsd")?;
    if mp4_u32(desc, 4)? != 1 {
        return None;
    }
    let entry = child_mut(desc.get_mut(8..)?, b"mp4a")?;
    if mp4_u32(entry, 24)? != sound.rate << 16 {
        return None;
    }
    let sizes = child_mut(stbl, b"stsz")?;
    let entries = if mp4_u32(sizes, 4)? == 0 { count } else { 0 };
    if mp4_u32(sizes, 8)? != count
        || sizes.len() != 12_usize.checked_add((entries as usize).checked_mul(4)?)?
        || mp4_child(stbl, b"cslg").is_some()
    {
        return None;
    }
    if mp4_child(stbl, b"ctts").is_some() {
        let offsets = child_mut(stbl, b"ctts")?;
        if offsets.len() != 16
            || mp4_u32(offsets, 0)? != 0
            || mp4_u32(offsets, 4)? != 1
            || mp4_u32(offsets, 8)? != count
            || mp4_u32(offsets, 12)? != 0
        {
            return None;
        }
    }
    let times = child_mut(stbl, b"stts")?;
    // Media Foundation can leave the duration at zero when there is
    // only one AAC packet. In this case there is no second timestamp
    // to infer a delta from. Use the exact submitted count, including
    // a full single block. Multiple packets must use the normal clock.
    let delta = mp4_u32(times, 12)?;
    if times.len() != 16
        || mp4_u32(times, 0)? != 0
        || mp4_u32(times, 4)? != 1
        || mp4_u32(times, 8)? != count
        || !(delta == 1024 || count == 1 && delta == 0)
    {
        return None;
    }
    let tail = u32::try_from(samples % 1024).ok()?;
    let mut out = times.to_vec();
    if count == 1 {
        put(&mut out, 12, u32::try_from(samples).ok()?)?;
    } else if tail != 0 {
        put(&mut out, 4, 2)?;
        put(&mut out, 8, count - 1)?;
        out.extend_from_slice(&1_u32.to_be_bytes());
        out.extend_from_slice(&tail.to_be_bytes());
    }
    Some(out)
}

// Rewrap only the boxes leading to the last packet's timing entry.
fn replace(body: &[u8], path: &[&[u8; 4]], new: &[u8]) -> Option<Vec<u8>> {
    let (kind, rest) = path.split_first()?;
    let b = mp4_boxes(body)?.into_iter().find(|b| &b.kind == *kind)?;
    let end = b.start + b.len;
    let item = if rest.is_empty() {
        mp4_wrap(kind, new)
    } else {
        let whole = &body[b.start..end];
        mp4_wrap(kind, &replace(whole.get(mp4_header(whole)..)?, rest, new)?)
    };
    Some([&body[..b.start], &item, &body[end..]].concat())
}

#[cfg(test)]
mod tests;
