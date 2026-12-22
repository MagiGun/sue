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
    output: Range<u64>,
    hold: bool,
    reverse: bool,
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
        let mut frame = 0u32;
        for (i, panel) in self.panels.iter().enumerate() {
            let index = self.source(i)?;
            let source = &self.sources[index];
            if panel.duration == 0 || panel.first.max(panel.last) >= source.length {
                return None;
            }
            let sequence = timeline(arena, source.holder)?;
            let mix = mixers[index].get_or_insert_with(|| Mixer::new(arena, sequence));
            let start = sample_at(frame, self.rate);
            frame = frame.checked_add(panel.duration)?;
            let end = sample_at(frame, self.rate);
            let hold = panel.first == panel.last;
            let first = sample_at(panel.first.min(panel.last), source.rate);
            let last = if hold {
                first
                    .saturating_add(end - start)
                    .min(sample_at(source.length, source.rate))
            } else {
                sample_at(panel.first.max(panel.last).checked_add(1)?, source.rate)
            };
            if start < end && mix.intersects(first..last) {
                cuts.push(Cut {
                    mixer: index,
                    source: first..last,
                    output: start..end,
                    hold,
                    reverse: panel.first > panel.last,
                });
            }
        }
        (!cuts.is_empty()).then_some(Score {
            rate: self.rate,
            mixers,
            cuts,
            length: sample_at(frame, self.rate),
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
        let index = self.cuts.partition_point(|cut| cut.output.end <= first);
        for cut in self.cuts[index..]
            .iter()
            .take_while(|cut| cut.output.start < end)
        {
            let Some(mix) = &self.mixers[cut.mixer] else {
                continue;
            };
            let start = cut.output.start.max(first);
            let until = cut.output.end.min(end);
            let local = start - cut.output.start;
            let block = &mut out[(start - first) as usize * 2..(until - first) as usize * 2];
            let src = cut.source.end - cut.source.start;
            let dst = cut.output.end - cut.output.start;
            if cut.hold || (!cut.reverse && src == dst) {
                let size = (src.saturating_sub(local).min(until - start) as usize) * 2;
                mix.render(cut.source.start + local, &mut block[..size]);
                continue;
            }
            // Pin the endpoint samples just as the picture sampler pins
            // the endpoint drawings. Map an absolute offset each time so
            // the result is independent of the size of a render block.
            let scale = (src - 1) as f64 / dst.saturating_sub(1).max(1) as f64;
            mix.mapped(block, |i| {
                let offset = ((local + i as u64) as f64 * scale).clamp(0.0, (src - 1) as f64);
                if cut.reverse {
                    (cut.source.end - 1) as f64 - offset
                } else {
                    cut.source.start as f64 + offset
                }
            });
        }
    }
}
