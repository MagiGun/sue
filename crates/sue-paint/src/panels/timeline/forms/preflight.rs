//! Read only the audio windows and exact clock that the writer will use.
//! Keep codec discovery and gathering tracks out of the dialog redraw path.

use super::{MovieForm, MovieFormat, Range, Rate, anim, retimed};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct MoviePlan {
    length: u32,
    rate: Rate,
    played: (u32, u32),
    mix: Arc<anim::audio::Mixer>,
    aac: bool,
}

impl std::fmt::Debug for MoviePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MoviePlan")
            .field("length", &self.length)
            .field("rate", &self.rate)
            .field("played", &self.played)
            .field("aac", &self.aac)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Output {
    pub start: u32,
    pub end: u32,
    pub frames: usize,
    pub duration: String,
    pub size: [u32; 2],
    pub sound: bool,
    pub needs_aac: bool,
}

pub(crate) fn duration(count: usize, rate: Rate) -> String {
    let ticks = count as u128 * u128::from(rate.denominator()) * 1000;
    let per_second = u128::from(rate.numerator());
    let ms = (ticks + per_second / 2) / per_second;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn default_video(formats: &[MovieFormat], sound: bool, aac: bool) -> usize {
    // When the recording matters, default to a format that can include it.
    if sound && !aac {
        formats
            .iter()
            .position(|f| *f == MovieFormat::MjpegAvi)
            .unwrap_or(0)
    } else {
        0
    }
}

impl MoviePlan {
    pub(crate) fn new(
        length: u32,
        rate: Rate,
        played: (u32, u32),
        mix: anim::audio::Mixer,
        aac: bool,
    ) -> Self {
        Self {
            length,
            rate,
            played,
            mix: Arc::new(mix),
            aac,
        }
    }

    pub(crate) fn has_audio(&self, selection: Range) -> bool {
        let range = selection.frames(self.length, self.played);
        let at = |frame| anim::audio::sample_at(frame, self.rate);
        self.mix.intersects(at(range.start)..at(range.end))
    }

    pub(crate) fn initial_format(&self, selection: Range, formats: &[MovieFormat]) -> usize {
        default_video(formats, self.has_audio(selection), self.aac)
    }

    pub(crate) fn review(&self, form: &MovieForm) -> Output {
        let range = form.range.frames(self.length, self.played);
        let frames = retimed(range.len() as u32, self.rate, form.rate).len();
        let settings = form.settings();
        let format = form.chosen();
        let sound = settings.sound.is_some() && self.has_audio(form.range);
        let (w, h) = settings.encoded_size(format);
        Output {
            start: range.start + 1,
            end: range.end,
            frames,
            duration: duration(frames, form.rate),
            size: [w, h],
            sound,
            needs_aac: sound && !self.aac && format == MovieFormat::Mp4H264,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_rounds_only_at_the_end_of_the_output_range() {
        assert_eq!(duration(1, Rate::FPS_24), "00:00:00.042");
        assert_eq!(duration(41, Rate::new(60, 1)), "00:00:00.683");
        assert_eq!(duration(24_000, Rate::FPS_23_976), "00:16:41.000");
        assert_eq!(duration(180_000, Rate::FPS_29_97), "01:40:06.000");
        assert_eq!(duration(121, Rate::new(121, 5)), "00:00:05.000");
    }

    #[test]
    fn silent_video_support_does_not_cost_the_default_export_its_voice() {
        let both = &[MovieFormat::Mp4H264, MovieFormat::MjpegAvi];
        assert_eq!(default_video(both, false, false), 0);
        assert_eq!(default_video(both, true, true), 0);
        assert_eq!(default_video(both, true, false), 1);
        assert_eq!(default_video(&[MovieFormat::MjpegAvi], true, false), 0);
    }
}
