//! Export long stereo mixes a block at a time. The resampler sees the
//! same neighbouring source samples and absolute phase as transform_sound.

use super::{
    NO_SOUND_LEFT, SampleDepth, SoundOptions, aiff_header, aiff_samples, flac_samples, peak_level,
    resample, wav_header, wav_samples,
};
use std::io::Write;
use std::ops::Range;

const BLOCK: usize = 8192;
const TOO_LARGE: &str = "The sound is too long for this file format or available memory. Try a lower sample rate or fewer channels.";

#[derive(Clone, Copy, PartialEq)]
enum Container {
    Wav,
    Aiff,
    Flac,
}

struct Layout {
    rate: u32,
    channels: u16,
    depth: SampleDepth,
    input: Range<usize>,
    ratio: f64,
    frames: usize,
    block: usize,
}

impl Layout {
    fn new(
        options: &SoundOptions,
        format: Container,
        source_rate: u32,
        length: u64,
    ) -> Result<Self, String> {
        let channels = options.channels.unwrap_or(2);
        if !(1..=2).contains(&channels) || !(1_000..=384_000).contains(&source_rate) {
            return Err(crate::MovieError::BadSound.to_string());
        }
        let length = usize::try_from(length).map_err(|_| TOO_LARGE)?;
        let cut = |seconds: f32| (seconds.max(0.0) * source_rate as f32) as usize;
        let input = cut(options.trim_start)..length.saturating_sub(cut(options.trim_end));
        if input.is_empty() {
            return Err(NO_SOUND_LEFT.to_owned());
        }
        let rate = options
            .sample_rate
            .unwrap_or(source_rate)
            .clamp(1_000, 384_000);
        let ratio = f64::from(rate) / f64::from(source_rate);
        let frames = (input.len() as f64 * ratio).round().max(1.0) as usize;
        let depth = if options.depth == SampleDepth::Float32 && format != Container::Wav {
            SampleDepth::Int24
        } else {
            options.depth
        };
        let block = ((BLOCK as f64 * ratio).floor() as usize).clamp(1, BLOCK);
        Ok(Self {
            rate,
            channels,
            depth,
            input,
            ratio,
            frames,
            block,
        })
    }

    /// Include both wings of the filter, clipped at the actual trim
    /// boundaries. Never pull silence or samples from a discarded tail.
    fn needed(&self, output: Range<usize>) -> Range<usize> {
        if self.ratio == 1.0 {
            return output;
        }
        let taps = 8.0 / self.ratio.min(1.0);
        let first = (output.start as f64 / self.ratio - taps).floor() as usize;
        let last = ((output.end - 1) as f64 / self.ratio + taps).ceil() as usize;
        first..last.saturating_add(1).min(self.input.len())
    }

    fn header(&self, format: Container) -> Result<(Vec<u8>, bool), String> {
        let mut header = Vec::new();
        let data = self
            .frames
            .checked_mul(usize::from(self.channels))
            .and_then(|n| n.checked_mul(usize::from(self.depth.bits() / 8)))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(TOO_LARGE)?;
        let overhead = if format == Container::Wav { 36 } else { 46 };
        let size = data.checked_add(overhead + data % 2).ok_or(TOO_LARGE)?;
        usize::try_from(u64::from(size) + 8).map_err(|_| TOO_LARGE)?;
        match format {
            Container::Wav => wav_header(&mut header, self.rate, self.channels, self.depth, data),
            Container::Aiff => aiff_header(
                &mut header,
                self.rate,
                self.channels,
                self.depth,
                self.frames as u32,
                data,
            ),
            Container::Flac => return Ok((Vec::new(), false)),
        }
        Ok((header, data % 2 == 1))
    }
}

impl SoundOptions {
    /// Write a stereo mix to WAV, AIFF or FLAC with the same processing
    /// as [`crate::transform_sound`]. The callback receives the absolute
    /// source frame, interleaved stereo samples to fill and progress in
    /// 0..1. Normalization measures peaks in a first pass. WAV and AIFF
    /// use bounded buffers. FLAC keeps the encoder's integer input.
    ///
    /// # Errors
    /// An unsupported rate, channel count or format, an empty cut, an
    /// output that would overflow its header, cancellation or I/O errors.
    pub fn write_stereo(
        &self,
        mut out: impl Write,
        extension: &str,
        source_rate: u32,
        length: u64,
        mut render: impl FnMut(u64, &mut [f32], f32) -> Result<(), String>,
    ) -> Result<usize, String> {
        let format = match extension
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "wav" | "wave" => Container::Wav,
            "aiff" | "aif" => Container::Aiff,
            "flac" => Container::Flac,
            other => return Err(format!("Sue cannot write .{other} sounds")),
        };
        let layout = Layout::new(self, format, source_rate, length)?;
        let channels = usize::from(layout.channels);
        let mut written = 0;
        let mut write = |bytes: &[u8]| -> Result<(), String> {
            out.write_all(bytes).map_err(|error| error.to_string())?;
            written += bytes.len();
            Ok(())
        };
        let mut integers = Vec::new();
        let padding = if format == Container::Flac {
            let count = layout.frames.checked_mul(channels).ok_or(TOO_LARGE)?;
            integers.try_reserve_exact(count).map_err(|_| TOO_LARGE)?;
            false
        } else {
            let (header, padding) = layout.header(format)?;
            write(&header)?;
            padding
        };
        let mut bytes = Vec::new();
        let mut samples = Vec::new();
        let mut peak = 0.0_f32;
        let passes = if self.normalize { 2 } else { 1 };
        for pass in 0..passes {
            for first in (0..layout.frames).step_by(layout.block) {
                let output = first..first.saturating_add(layout.block).min(layout.frames);
                let input = layout.needed(output.clone());
                let progress = (pass as f32 + first as f32 / layout.frames as f32) / passes as f32;
                samples.resize(input.len() * 2, 0.0);
                render(
                    (layout.input.start + input.start) as u64,
                    &mut samples,
                    progress,
                )?;
                if channels == 1 {
                    for i in 0..input.len() {
                        samples[i] = (samples[2 * i] + samples[2 * i + 1]) / 2.0;
                    }
                    samples.truncate(input.len());
                }
                let mut converted;
                let block = if layout.ratio == 1.0 {
                    &mut samples
                } else {
                    converted = resample(&samples, channels, layout.ratio, input.start, output);
                    &mut converted
                };
                if pass + 1 < passes {
                    peak = peak.max(peak_level(block));
                    continue;
                }
                self.levels(block, channels, layout.rate, first, layout.frames, peak);
                bytes.clear();
                match format {
                    Container::Wav => wav_samples(&mut bytes, block, layout.depth),
                    Container::Aiff => aiff_samples(&mut bytes, block, layout.depth),
                    Container::Flac => {
                        integers.extend(block.iter().map(|&s| layout.depth.integer(s)));
                        continue;
                    }
                }
                write(&bytes)?;
            }
        }
        if padding {
            write(&[0])?;
        }
        if format == Container::Flac {
            write(&flac_samples(
                &integers,
                layout.channels,
                layout.rate,
                layout.depth,
            )?)?;
        }
        out.flush().map_err(|error| error.to_string())?;
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{transform_sound, write_sound};
    use sue_core::PCMFloat1D;

    #[test]
    fn streamed_sound_matches_the_full_mix_across_filter_boundaries_and_normalization() {
        let mut data: Vec<f32> = (0..18_347 * 2)
            .map(|i| ((i * 53 % 251) as f32 - 120.0) / 512.0)
            .collect();
        // High peaks straddle filter boundaries and exercise the prepass.
        for index in [8191, 8192, 8193, 16_384] {
            data[2 * index] = -0.97;
        }
        let pcm = PCMFloat1D::new(48_000, 2, data).unwrap();
        use SampleDepth::{Float32, Int16, Int24};
        for (extension, rate, count, depth, normalize) in [
            ("wav", 48_000, 2, Int16, false),
            ("wav", 44_100, 1, Int24, true),
            ("wav", 96_000, 2, Float32, true),
            ("aiff", 8_000, 2, Int16, true),
            ("aiff", 48_000, 1, Int24, false),
            ("flac", 44_100, 2, Int24, false),
        ] {
            let options = SoundOptions {
                sample_rate: Some(rate),
                channels: Some(count),
                depth,
                normalize,
                trim_start: 0.001,
                trim_end: 0.004,
                fade_in: 0.15,
                fade_out: 0.23,
                gain_db: -3.0,
            };
            let changed = transform_sound(&pcm, &options).unwrap();
            let expected = write_sound(&changed, extension, depth).unwrap();
            let mut actual = Vec::new();
            let mut progress = 0.0;
            let mut calls = 0;
            let size = options
                .write_stereo(
                    &mut actual,
                    extension,
                    pcm.sample_rate(),
                    pcm.frames() as u64,
                    |first, out, next| {
                        assert!(next >= progress && next < 1.0);
                        progress = next;
                        calls += 1;
                        let from = first as usize * 2;
                        let to = from + out.len();
                        assert!(from >= 2 * 48);
                        assert!(to <= 2 * (pcm.frames() - 192));
                        out.copy_from_slice(&pcm.samples()[from..to]);
                        Ok(())
                    },
                )
                .unwrap();
            assert!(calls >= if normalize { 6 } else { 3 });
            assert_eq!(size, expected.len());
            assert!(actual == expected, "{extension} at {rate} Hz, {depth:?}");
        }
    }

    #[test]
    fn hour_long_exports_have_bounded_reads_and_cancel_before_the_next_block() {
        let length = 48_000 * 3600;
        for format in [Container::Wav, Container::Aiff] {
            for rate in [8_000, 44_100, 48_000, 96_000] {
                let options = SoundOptions {
                    sample_rate: Some(rate),
                    ..SoundOptions::default()
                };
                let layout = Layout::new(&options, format, 48_000, length).unwrap();
                let mut reached = 0;
                for first in (0..layout.frames).step_by(layout.block) {
                    let range = layout.needed(first..(first + layout.block).min(layout.frames));
                    assert!(range.start <= reached);
                    assert!(range.len() <= BLOCK + 100);
                    reached = range.end;
                }
                assert_eq!(reached as u64, length);
                let mut calls = 0;
                let extension = if format == Container::Wav {
                    "wav"
                } else {
                    "aiff"
                };
                let error = options
                    .write_stereo(std::io::sink(), extension, 48_000, length, |_, out, _| {
                        calls += 1;
                        assert!(out.len() <= 2 * (BLOCK + 100));
                        if calls == 2 {
                            Err("cancelled".into())
                        } else {
                            Ok(())
                        }
                    })
                    .unwrap_err();
                assert_eq!(error, "cancelled");
                assert_eq!(calls, 2);
            }
        }
    }

    #[test]
    fn pcm_container_overflow_is_rejected_before_rendering_or_writing() {
        for extension in ["wav", "aiff"] {
            let mut out = Vec::new();
            let error = SoundOptions::default()
                .write_stereo(
                    &mut out,
                    extension,
                    48_000,
                    u64::from(u32::MAX) / 4,
                    |_, _, _| panic!("rendered an oversized sound"),
                )
                .unwrap_err();
            assert_eq!(error, TOO_LARGE);
            assert!(out.is_empty());
        }
    }
}
