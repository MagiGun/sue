//! Sample-accurate cuts through each panel's own timeline. A hold keeps
//! the drawing still while its dialogue runs at normal speed.

use super::{Board, timeline};
use crate::anim::audio::{Mixer, sample_at};
use std::ops::Range;
use sue_core::{Arena, Rate};

#[cfg(test)]
mod tests;

struct Cut {
    mixer: usize,
    source: Range<u64>,
    // Keep the picture mapping fixed while moving either sound edge.
    picture: Range<u64>,
    output: Range<u64>,
    hold: bool,
    reverse: bool,
}

impl Cut {
    fn position(&self, at: u64) -> f64 {
        let from = self.source.start;
        let last = self.source.end - 1;
        let local = i128::from(at) - i128::from(self.picture.start);
        let span = self.picture.end - self.picture.start;
        let step = if self.hold {
            1.0
        } else {
            (last - from) as f64 / span.saturating_sub(1).max(1) as f64
        };
        let mut offset = local as f64 * step;
        if !self.hold && self.picture.contains(&at) {
            offset = offset.clamp(0.0, (last - from) as f64);
        }
        if self.reverse {
            last as f64 - offset
        } else {
            from as f64 + offset
        }
    }

    // Extend at the same speed into available source handles. A hold's
    // sound runs normally, including any pre-roll or tail. Leave silence
    // wherever the source runs out instead of repeating a boundary sample.
    fn trim_to_source(&mut self, length: u64) {
        if self.hold {
            self.output.start = self
                .output
                .start
                .max(self.picture.start.saturating_sub(self.source.start));
            self.output.end = self.output.end.min(
                self.picture
                    .start
                    .saturating_add(length.saturating_sub(self.source.start)),
            );
            return;
        }
        let src = self.source.end - self.source.start;
        let dst = self.picture.end - self.picture.start;
        let handle = |samples: u64| {
            let count = u128::from(samples) * u128::from(dst - 1) / u128::from((src - 1).max(1));
            u64::try_from(count).unwrap_or(u64::MAX)
        };
        let lead = handle(self.source.start);
        let tail = handle(length.saturating_sub(self.source.end));
        let (before, after) = if self.reverse {
            (tail, lead)
        } else {
            (lead, tail)
        };
        self.output.start = self
            .output
            .start
            .max(self.picture.start.saturating_sub(before));
        self.output.end = self.output.end.min(self.picture.end.saturating_add(after));
    }

    fn render(&self, mix: &Mixer, at: u64, out: &mut [f32]) {
        if self.hold
            || (!self.reverse
                && self.source.end - self.source.start == self.picture.end - self.picture.start)
        {
            let start =
                i128::from(self.source.start) + i128::from(at) - i128::from(self.picture.start);
            mix.render(start as u64, out);
        } else {
            mix.mapped(out, |i| self.position(at + i as u64));
        }
    }
}

/// A board's audible intervals, sharing the snapshot's recordings.
/// The same mapping drives preview and movie export.
pub struct Score {
    rate: Rate,
    mixers: Vec<Option<Mixer>>,
    cuts: Vec<Cut>,
    length: u64,
}

impl Board {
    /// Whether this picture has any audio tracks in the timeline picker.
    #[must_use]
    pub fn has_audio_tracks(&self, arena: &Arena) -> bool {
        self.sources.iter().any(|source| {
            timeline(arena, source.holder).is_some_and(|sequence| {
                sequence
                    .tracks
                    .iter()
                    .any(|track| track.kind == crate::anim::AUDIO)
            })
        })
    }

    /// Build a mix plan from the same snapshot used to render the board.
    /// There is no sound stream when every panel is silent or muted.
    #[must_use]
    pub fn score(&self, arena: &Arena) -> Option<Score> {
        let mut mixers: Vec<Option<Mixer>> = self.sources.iter().map(|_| None).collect();
        let mut cuts = Vec::new();
        let frames = self.frames();
        self.validate_timing().ok()?;
        for (i, panel) in self.panels.iter().enumerate() {
            let index = self.source(i)?;
            let source = &self.sources[index];
            if panel.duration == 0 || panel.first.max(panel.last) >= source.length {
                return None;
            }
            let sequence = timeline(arena, source.holder)?;
            let mix = mixers[index].get_or_insert_with(|| Mixer::new(arena, sequence));
            let start = self.start(i);
            let end = start.checked_add(panel.duration)?;
            let at = |frame: u32| sample_at(frame.min(frames), self.rate);
            let picture = at(start)..at(end);
            let output = at(start.saturating_add_signed(panel.sound_in))
                ..at(end.saturating_add_signed(panel.sound_out));
            let hold = panel.first == panel.last;
            let first = sample_at(panel.first.min(panel.last), source.rate);
            let last = sample_at(panel.first.max(panel.last).checked_add(1)?, source.rate);
            if picture.is_empty() || output.is_empty() || first >= last {
                continue;
            }
            let mut cut = Cut {
                mixer: index,
                source: first..last,
                picture,
                output,
                hold,
                reverse: panel.first > panel.last,
            };
            cut.trim_to_source(sample_at(source.length, source.rate));
            if !cut.output.is_empty() {
                let a = cut.position(cut.output.start) as u64;
                let b = cut.position(cut.output.end - 1) as u64;
                if mix.intersects(a.min(b)..a.max(b).saturating_add(1)) {
                    cuts.push(cut);
                }
            }
        }
        // Sound can start before another shot or outlast it. The ends
        // are no longer ordered, so searches may only assume sorted starts.
        cuts.sort_by_key(|cut| cut.output.start);
        (!cuts.is_empty()).then_some(Score {
            rate: self.rate,
            mixers,
            cuts,
            length: sample_at(frames, self.rate),
        })
    }
}

impl Score {
    /// Total length in stereo sample frames, including gaps.
    #[must_use]
    pub fn samples(&self) -> u64 {
        self.length
    }

    /// First sample of a storyboard frame.
    #[must_use]
    pub fn at(&self, frame: u32) -> u64 {
        sample_at(frame, self.rate).min(self.length)
    }

    /// Write any portion of the board into an interleaved stereo buffer
    /// at the timeline mix rate. Never read past a cut for interpolation.
    pub fn render(&self, first: u64, out: &mut [f32]) {
        let end = first.saturating_add((out.len() / 2) as u64);
        out.fill(0.0);
        let mut written = first;
        let mut mixed = false;
        for cut in self
            .cuts
            .iter()
            .take_while(|cut| cut.output.start < end)
            .filter(|cut| cut.output.end > first)
        {
            let Some(mix) = &self.mixers[cut.mixer] else {
                continue;
            };
            let start = cut.output.start.max(first);
            let until = cut.output.end.min(end);
            let block = &mut out[(start - first) as usize * 2..(until - first) as usize * 2];
            if start < written {
                mixed = true;
                let mut scratch = [0.0; 2048];
                for (i, chunk) in block.chunks_mut(scratch.len()).enumerate() {
                    let extra = &mut scratch[..chunk.len()];
                    cut.render(mix, start + i as u64 * 1024, extra);
                    for (dst, value) in chunk.iter_mut().zip(extra) {
                        *dst += *value;
                    }
                }
            } else {
                cut.render(mix, start, block);
            }
            written = written.max(until);
        }
        if mixed {
            for value in out {
                *value = value.clamp(-1.0, 1.0);
            }
        }
    }
}
