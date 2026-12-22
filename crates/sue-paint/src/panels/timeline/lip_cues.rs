//! Optional mouth timing guides on an animation folder. Audio Clip Settings
//! previews the same edit it accepts. A cue is an ordinary ranged track
//! label, so it never changes exposures or needs its own project format.

use super::{audio, forms::AudioClipForm};
use crate::anim::{self, audio::Window, editing};
use std::fmt::Write;
use std::sync::Arc;
use sue_core::{Arena, EntityId, PCMFloat1D, Rate, Value};
use sue_model::{Clip, Sequence, Track};
use sue_wm::{Theme, ui as wm};

const FRAME_LIMIT: usize = 8192;
const SAMPLE_LIMIT: usize = 8_000_000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LipCues {
    folder: Option<(usize, EntityId)>,
    threshold: f64,
    // The clip's original signature is checked before each preview and OK.
    // Cache only the derived envelope, never the source recording.
    peaks: Option<Arc<Peaks>>,
}

impl Default for LipCues {
    fn default() -> Self {
        Self {
            folder: None,
            threshold: -24.0,
            peaks: None,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Peaks {
    key: (u64, Rate, u32),
    first: u32,
    values: Vec<f32>,
}

impl Peaks {
    fn read(clip: &Clip, pcm: &PCMFloat1D, key: (u64, Rate, u32)) -> Result<Self, String> {
        let (_, rate, length) = key;
        let sound = Window::new(clip, pcm);
        // As in Mixer, anchor the clip and each absolute frame boundary
        // in mix samples. Convert back to source samples without accumulating
        // rounding error at fractional frame rates.
        let start = clip.start.sample(anim::MIX_RATE).max(0) as u64;
        let at = |frame| {
            let offset = anim::audio::sample_at(frame, rate).saturating_sub(start);
            let sample = (u128::from(offset) * u128::from(pcm.sample_rate()))
                .div_ceil(u128::from(anim::MIX_RATE));
            sample.min(sound.frames() as u128) as usize
        };
        if at(length).saturating_mul(usize::from(pcm.channels())) > SAMPLE_LIMIT {
            return Err(tr!("lip-limit"));
        }
        let mut bounds = Vec::new();
        let mut first = 0;

        for frame in 0..length {
            let end = at(frame + 1);
            if end == 0 {
                continue;
            }
            if bounds.len() == FRAME_LIMIT {
                return Err(tr!("lip-limit"));
            }
            if bounds.is_empty() {
                first = frame;
            }
            bounds.push(end);
            if end == sound.frames() {
                break;
            }
        }
        if bounds.is_empty() {
            return Err(tr!("lip-outside"));
        }
        let mut from = 0;
        let values = bounds
            .into_iter()
            .map(|end| {
                let value = sound.peak(from..end);
                from = end;
                value
            })
            .collect();
        Ok(Self { key, first, values })
    }

    fn runs(&self, track: &Track, gain: f32, threshold: f32) -> Vec<Run> {
        let mut taken = vec![false; self.values.len()];
        for (frame, _) in editing::track_labels(track) {
            if let Some(index) = frame.checked_sub(self.first)
                && let Some(slot) = taken.get_mut(index as usize)
            {
                *slot = true;
            }
        }
        // Notes are sorted. Visit overlapping ranges only once.
        let mut past = 0;
        for note in editing::track_notes(track) {
            let index = |frame: u32| (frame.saturating_sub(self.first) as usize).min(taken.len());
            let start = index(note.frame).max(past);
            let end = index(note.frame.saturating_add(note.range)).max(start);
            taken[start..end].fill(true);
            past = end;
        }
        let mut open = false;
        let mut runs: Vec<Run> = Vec::new();
        for (i, &peak) in self.values.iter().enumerate() {
            // Close about 6 dB below the opening threshold to avoid flicker.
            open = peak * gain >= if open { threshold * 0.5 } else { threshold };
            if taken[i] {
                continue;
            }
            let frame = self.first + i as u32;
            if let Some(last) = runs.last_mut()
                && last.open == open
                && last.frame + last.length == frame
            {
                last.length += 1;
            } else {
                runs.push(Run {
                    frame,
                    length: 1,
                    open,
                });
            }
        }
        runs
    }
}

#[derive(Debug, PartialEq)]
struct Run {
    frame: u32,
    length: u32,
    open: bool,
}

fn destination(arena: &Arena, track: &Track) -> Option<EntityId> {
    let folder = anim::track_folder(track)?;
    let entity = arena.get_by_id(folder).ok()?;
    let locked = entity
        .property(sue_model::picture::LOCKED)
        .and_then(Value::as_bool)
        == Some(true);
    (track.kind == anim::CELS
        && !track.locked
        && !locked
        && anim::is_animation_folder(arena, folder))
    .then_some(folder)
}

impl AudioClipForm {
    pub(crate) fn lip_controls(&mut self, ui: &mut egui::Ui, theme: &Theme, arena: &Arena) -> bool {
        let Some(sequence) = anim::timeline(arena, self.picture) else {
            return self.lips.folder.is_none();
        };
        let mut names = vec![tr!("off")];
        let mut targets = vec![None];
        for (i, track) in sequence.tracks.iter().enumerate() {
            if let Some(folder) = destination(arena, track) {
                names.push(format!("{}. {}", i + 1, anim::track_name(arena, track)));
                targets.push(Some((i, folder)));
            }
        }
        if targets.len() == 1 && self.lips.folder.is_none() {
            return true;
        }
        let mut selected = targets
            .iter()
            .position(|&id| id == self.lips.folder)
            .unwrap_or(0);
        wm::form_grid(ui, "lip-controls", theme, |grid| {
            grid.row(&tr!("lip-folder"), |ui| {
                wm::dropdown("lip-target", &mut selected, &names).show(ui, theme);
                self.lips.folder = targets[selected];
            });
            if self.lips.folder.is_some() {
                grid.row(&tr!("lip-threshold"), |ui| {
                    wm::number_field("lip-level", &mut self.lips.threshold)
                        .range(-54.0..=0.0)
                        .decimals(0)
                        .step(1.0)
                        .suffix(" dB")
                        .show(ui, theme);
                });
            }
        });
        if self.lips.folder.is_none() {
            return true;
        }
        let preview = self.preview_lips(arena, sequence);
        let valid = preview.is_ok();
        let text = preview.unwrap_or_else(|error| error);
        ui.label(
            egui::RichText::new(text)
                .font(theme.text_font(wm::TextRole::Caption))
                .color(theme.text_muted()),
        );
        valid
    }

    fn preview_lips(&mut self, arena: &Arena, sequence: &Sequence) -> Result<String, String> {
        let mut clip = sequence
            .tracks
            .get(self.track)
            .filter(|track| track.kind == anim::AUDIO && !track.locked && !track.muted)
            .and_then(|track| track.clips().first())
            .filter(|clip| clip.enabled)
            .ok_or_else(|| tr!("lip-muted"))?
            .clone();
        let (pcm, revision) = audio::clip_sound(arena, clip.source)
            .filter(|(_, revision)| audio::signature(&clip, *revision) == self.signature)
            .ok_or_else(|| tr!("audio-clip-changed"))?;
        if !self.apply(&mut clip, pcm) {
            return Err(tr!("audio-empty-cut"));
        }
        let key = (
            audio::waveform_key(&clip, revision),
            sequence.rate,
            anim::length(arena, self.picture),
        );
        if self.lips.peaks.as_ref().is_none_or(|p| p.key != key) {
            self.lips.peaks = Some(Arc::new(Peaks::read(&clip, pcm, key)?));
        }
        let (_, runs) = self.lips.plan(arena, sequence, &clip, key)?;
        let open = tr!("lip-open");
        let closed = tr!("lip-closed");
        let example = runs
            .iter()
            .take(5)
            .map(|r| format!("{} {}", r.frame + 1, if r.open { &open } else { &closed }))
            .collect::<Vec<_>>()
            .join(", ");
        Ok(tr!(
            "lip-preview",
            count = runs.len(),
            example = example,
            open = open,
            closed = closed
        ))
    }
}

impl LipCues {
    fn plan(
        &self,
        arena: &Arena,
        sequence: &Sequence,
        clip: &Clip,
        key: (u64, Rate, u32),
    ) -> Result<(usize, Vec<Run>), String> {
        let (index, id) = self.folder.ok_or_else(|| tr!("lip-changed"))?;
        let track = sequence
            .tracks
            .get(index)
            .filter(|t| destination(arena, t) == Some(id))
            .ok_or_else(|| tr!("lip-changed"))?;
        if track
            .properties
            .get(editing::TRACK_NOTES)
            .is_some_and(|v| v.as_str().is_none())
        {
            return Err(tr!("lip-changed"));
        }
        let gain = anim::volume_of(clip);
        if gain == 0.0 || !clip.enabled {
            return Err(tr!("lip-muted"));
        }
        let peaks = self
            .peaks
            .as_ref()
            .filter(|p| p.key == key)
            .ok_or_else(|| tr!("lip-changed"))?;
        let runs = peaks.runs(track, gain, AudioClipForm::factor(self.threshold));
        if runs.is_empty() {
            return Err(tr!("lip-full"));
        }
        Ok((index, runs))
    }
}

impl AudioClipForm {
    pub(super) fn apply_lips(&self, arena: &Arena, sequence: &mut Sequence) -> Result<(), String> {
        if self.lips.folder.is_none() {
            return Ok(());
        }
        let clip = sequence
            .tracks
            .get(self.track)
            .filter(|source| source.kind == anim::AUDIO && !source.muted && !source.locked)
            .and_then(|source| source.clips().first())
            .ok_or_else(|| tr!("lip-muted"))?;
        let (_, revision) =
            audio::clip_sound(arena, clip.source).ok_or_else(|| tr!("audio-clip-changed"))?;
        let key = (
            audio::waveform_key(clip, revision),
            sequence.rate,
            anim::length(arena, self.picture),
        );
        let (index, runs) = self.lips.plan(arena, sequence, clip, key)?;
        // Append in one pass. Repeated with_track_note would copy the sequence
        // for every cue and reserialize the artist's existing rows.
        let properties = &mut sequence.tracks[index].properties;
        let mut text = properties
            .get(editing::TRACK_NOTES)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let open = tr!("lip-open").replace(char::is_control, " ");
        let closed = tr!("lip-closed").replace(char::is_control, " ");
        for run in runs {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let label = if run.open { &open } else { &closed };
            let _ = write!(text, "{}\t{}\t{}", run.frame, run.length, label);
        }
        properties.set(editing::TRACK_NOTES, text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Entity, Time, UndoStack};
    use sue_model::SequenceEdit;

    #[test]
    fn trimmed_faded_stereo_uses_absolute_frames_and_stops_at_the_timeline_end() {
        let samples = [1.0, 0.4, 0.9, 0.3, 0.7, 0.6, 0.1, 1.0]
            .into_iter()
            .flat_map(|x| [0.0, -x])
            .collect();
        let pcm = PCMFloat1D::new(8, 2, samples).unwrap();
        let mut clip = Clip::new(EntityId::new(), Time::from_samples(3, 8), Time::SECOND);
        assert!(anim::audio::set_timing(
            &mut clip, &pcm, [0.125; 2], [0.25; 2]
        ));
        let read = |frames| Peaks::read(&clip, &pcm, (0, Rate::new(4, 1), frames));
        assert!(read(1).is_err());
        let all = read(12).unwrap();
        assert_eq!(all.first, 1);
        assert_eq!(all.values, [0.0, 0.9, 0.7, 0.0]);
        assert_eq!(read(3).unwrap().values, [0.0, 0.9]);
    }

    #[test]
    fn a_dip_inside_a_word_must_clear_the_lower_threshold_to_close() {
        let peaks = Peaks {
            key: (0, Rate::FPS_24, 6),
            first: 3,
            values: vec![0.0, 0.12, 0.08, 0.04, 0.09, 0.1],
        };
        let runs = peaks.runs(&Track::default(), 1.0, 0.1);
        assert_eq!(
            runs.iter()
                .map(|r| (r.frame, r.length, r.open))
                .collect::<Vec<_>>(),
            [(3, 1, false), (4, 2, true), (6, 2, false), (8, 1, true)]
        );
    }

    #[test]
    fn long_recordings_are_limited_by_visible_overlap_without_partial_output() {
        let pcm = PCMFloat1D::new(24, 1, vec![0.0; FRAME_LIMIT + 1]).unwrap();
        let clip = Clip::new(EntityId::new(), Time::ZERO, Time::from_seconds(500.0));
        let read = |frames| Peaks::read(&clip, &pcm, (0, Rate::FPS_24, frames));
        assert!(read(FRAME_LIMIT as u32 + 1).is_err());
        assert_eq!(read(10).unwrap().values, [0.0; 10]);
    }

    #[test]
    fn sound_and_cues_undo_together_without_replacing_cels_or_manual_ranges() {
        let mut arena = Arena::new();
        let folder =
            Entity::empty("Mouth", sue_model::class::FOLDER).with_property(anim::ANIMATION, true);
        let id = folder.id();
        arena.insert(folder);
        let pcm = PCMFloat1D::new(8, 1, vec![0.0, 0.4, 0.15, 0.14, 0.04, 0.08, 0.09, 0.0]).unwrap();
        let voice = Entity::new("Voice", pcm);
        let sound = voice.id();
        arena.insert(voice);
        let mut before =
            anim::with_linked_folder(&Sequence::new(Rate::new(8, 1), anim::MIX_RATE), "Mouth", id);
        let folder = &mut before.tracks[0];
        folder.insert(Clip::new(EntityId::new(), Time::ZERO, Time::SECOND));
        let manual = "2\t2\tAccent\nunknown row";
        folder.properties.set(editing::TRACK_NOTES, manual);
        folder.properties.set(editing::TRACK_LABELS, "5:inbetween");
        let mut audio = Track::new("Voice", anim::AUDIO);
        audio.insert(Clip::new(sound, Time::ZERO, Time::SECOND));
        before.tracks.push(audio);
        let entity = Entity::empty("Shot", "sue.picture").with_ext(before.clone());
        let picture = entity.id();
        arena.insert(entity);
        let (pcm, revision) = audio::clip_sound(&arena, sound).unwrap();
        let mut form = AudioClipForm {
            picture,
            signature: audio::signature(&before.tracks[1].clips()[0], revision),
            track: 1,
            volume_db: -6.0,
            cut_start: 0.0,
            cut_end: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            seconds: 1.0,
            lips: LipCues::default(),
        };
        let mut after = before.clone();
        form.apply_lips(&arena, &mut after).unwrap();
        assert_eq!(before, after);
        form.lips.folder = Some((0, id));
        form.preview_lips(&arena, &before).unwrap();
        assert!(form.apply(&mut after.tracks[1].clips_mut()[0], pcm));
        after.tracks[0].locked = true;
        assert!(form.apply_lips(&arena, &mut after).is_err());
        after.tracks[0].locked = false;
        form.apply_lips(&arena, &mut after).unwrap();
        let folder = &after.tracks[0];
        assert_eq!(folder.clips(), before.tracks[0].clips());
        assert!(
            folder
                .properties
                .get(editing::TRACK_NOTES)
                .unwrap()
                .as_str()
                .unwrap()
                .starts_with(manual)
        );
        let notes = editing::track_notes(folder);
        assert_eq!(
            notes.iter().map(|n| (n.frame, n.range)).collect::<Vec<_>>(),
            [(0, 1), (1, 1), (2, 2), (4, 1), (6, 2)]
        );
        assert_eq!(notes[1].name, tr!("lip-open"));
        assert_eq!(notes[4].name, tr!("lip-closed"));
        assert!(
            form.apply_lips(&arena, &mut after).is_err(),
            "no duplicates"
        );
        let edit = SequenceEdit::between(picture, "Lip cues", &before, &after).unwrap();
        assert_eq!(edit.tracks_held(), 2);
        let mut undo = UndoStack::new();
        undo.apply(&mut arena, edit).unwrap();
        undo.undo(&mut arena).unwrap();
        assert_eq!(anim::timeline(&arena, picture), Some(&before));
        undo.redo(&mut arena).unwrap();
        assert_eq!(anim::timeline(&arena, picture), Some(&after));
    }
}
