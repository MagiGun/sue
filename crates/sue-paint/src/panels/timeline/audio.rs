//! Audio Clip Settings, the waveform drawn on each audio clip and
//! File, Export Animation, Audio.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::studio::exports::{Done, What, before_writing};
use sue_core::{Arena, EntityId, PCMFloat1D};
use sue_model::{Clip, SequenceEdit};
use sue_wm::export::ExportDialog;
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest};

use super::forms::AudioClipForm;
use crate::anim;
use crate::anim::audio::mix::{self, Strip};
use crate::anim::audio::{Stem, Window};
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;

/// What a clip plays of its recording, and how. Its place and its
/// volume are not part of it.
pub(super) fn window_key(clip: &Clip, revision: u64) -> u64 {
    let mut hash = DefaultHasher::new();
    clip.source.hash(&mut hash);
    revision.hash(&mut hash);
    clip.source_in.hash(&mut hash);
    clip.duration.hash(&mut hash);
    anim::audio::fade_key(clip).hash(&mut hash);
    hash.finish()
}

/// All inputs used by the mix, including a fade or a slip that changes
/// neither the clip length nor the recording's revision.
pub(super) fn signature(clip: &Clip, revision: u64) -> u64 {
    let mut hash = DefaultHasher::new();
    window_key(clip, revision).hash(&mut hash);
    clip.id.hash(&mut hash);
    clip.enabled.hash(&mut hash);
    clip.start.hash(&mut hash);
    anim::volume_of(clip).to_bits().hash(&mut hash);
    hash.finish()
}

pub(super) fn clip_sound(arena: &Arena, source: EntityId) -> Option<(&PCMFloat1D, u64)> {
    let entity = arena.get_by_id(source).ok()?;
    let pcm = entity
        .component(sue_core::ComponentKind::PCMFloat1D)?
        .as_pcm()?;
    Some((pcm, entity.revision()))
}

/// A muted or empty timeline needs no audio stream. Checking for one
/// before opening the export dialog should not allocate a full mix.
pub(super) fn mix_signature(arena: &Arena, sequence: &sue_model::Sequence) -> Option<u64> {
    let mut hash = DefaultHasher::new();
    let mut any = false;
    for index in anim::audio_tracks(sequence) {
        if !Strip::Track(index).heard(sequence) {
            continue;
        }
        for clip in sequence.tracks[index]
            .clips()
            .iter()
            .filter(|clip| clip.enabled)
        {
            if let Some((pcm, revision)) = clip_sound(arena, clip.source)
                && Window::new(clip, pcm).frames() != 0
            {
                signature(clip, revision).hash(&mut hash);
                any = true;
            }
        }
    }
    any.then(|| {
        mix::revision(arena, sequence).hash(&mut hash);
        hash.finish()
    })
}

// Cache one peak per 64 sample frames of the recording, once for all its
// clips, so a trim or a fade never reads it again. At any zoom, take the
// maximum over whole blocks and read only the partial ones at either end.
const BLOCK: usize = 64;

pub(super) fn peak_blocks(pcm: &PCMFloat1D) -> Vec<f32> {
    let sound = Window::whole(pcm);
    (0..sound.frames())
        .step_by(BLOCK)
        .map(|first| sound.peak(first..first + BLOCK))
        .collect()
}

fn peak(sound: Window<'_>, blocks: &[f32], range: Range<usize>) -> f32 {
    let from = sound.first();
    let first = (from + range.start).div_ceil(BLOCK);
    let end = (from + range.end) / BLOCK;
    if first >= end || !sound.steady(range.clone()) {
        return sound.peak(range);
    }
    let head = sound.peak(range.start..first * BLOCK - from);
    let tail = sound.peak(end * BLOCK - from..range.end);
    blocks[first..end]
        .iter()
        .copied()
        .fold(head.max(tail), f32::max)
}

/// Clip-relative columns, anchored to the whole clip even when only
/// part of it is visible. No offscreen columns are produced.
pub(super) fn visible_peaks<'a>(
    sound: Window<'a>,
    blocks: &'a [f32],
    width: f32,
    visible: Range<f32>,
) -> impl Iterator<Item = (usize, f32)> + 'a {
    let first = visible.start.floor().max(0.0) as usize;
    let last = visible.end.min(width).ceil() as usize;
    let frames = sound.frames();
    let at = move |column: usize| {
        ((column as f64 * frames as f64 / f64::from(width)) as usize).min(frames)
    };
    (first..last).map(move |column| {
        let from = at(column);
        let end = at(column + 1).max(from + 1).min(frames);
        (column, peak(sound, blocks, from..end))
    })
}

impl SuePaint {
    /// Opens Audio Clip Settings for the clip chosen on audio track
    /// `track` of the timeline, or its first.
    pub(crate) fn ask_audio_clip(&mut self, cx: &mut AppletContext<'_>, track: usize) {
        let Some((picture, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let chosen = self.chosen_sound(&sequence);
        let Some(clip) = chosen
            .filter(|(place, _)| place.0 == track)
            .map(|(_, clip)| clip)
            .or_else(|| {
                let track = sequence.tracks.get(track)?;
                track.clips().first().filter(|_| track.kind == anim::AUDIO)
            })
        else {
            cx.fail(tr!("pick-an-audio-clip-first"));
            return;
        };
        if sequence.tracks[track].locked {
            cx.fail(tr!("is-locked", name = &sequence.tracks[track].name));
            return;
        }
        let Some((pcm, revision)) = clip_sound(&cx.world.arena, clip.source) else {
            cx.fail(tr!("pick-an-audio-clip-first"));
            return;
        };
        let [cut_start, cut_end] = Window::new(clip, pcm).cuts();
        let [fade_in, fade_out] = anim::audio::fades(clip);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::AudioClip(
            AudioClipForm {
                lips: Default::default(),
                picture,
                signature: signature(clip, revision),
                track,
                clip: clip.id,
                volume_db: AudioClipForm::decibels(anim::volume_of(clip)),
                cut_start,
                cut_end,
                fade_in,
                fade_out,
                seconds: pcm.duration_seconds(),
            },
        ))));
    }

    /// Opens Audio Clip Settings for the audio clip the timeline points
    /// at: the current track when it is an audio track, else the first.
    pub(crate) fn ask_audio_clip_here(&mut self, cx: &mut AppletContext<'_>) {
        let Some((_, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let audio = anim::audio_tracks(&sequence);
        let current = self
            .anim_ui
            .audio_track
            .filter(|track| audio.contains(track));
        match current.or_else(|| audio.first().copied()) {
            Some(track) => self.ask_audio_clip(cx, track),
            None => cx.fail(tr!("pick-an-audio-clip-first")),
        }
    }

    /// Keep the audio changes and optional mouth track in one undo.
    /// The recording may also belong to another clip or another studio.
    pub(crate) fn audio_clip_ok(&mut self, cx: &mut AppletContext<'_>, form: &AudioClipForm) {
        let arena = &cx.world.arena;
        let Some(before) =
            anim::timeline(arena, form.picture).filter(|_| self.picture() == Some(form.picture))
        else {
            cx.fail(tr!("audio-clip-changed"));
            return;
        };
        let mut after = before.clone();
        let Some(clip) = after
            .tracks
            .get_mut(form.track)
            .filter(|track| track.kind == anim::AUDIO && !track.locked)
            .and_then(|track| track.clip_mut(form.clip))
        else {
            cx.fail(tr!("audio-clip-changed"));
            return;
        };
        let Some((pcm, _)) = clip_sound(arena, clip.source)
            .filter(|(_, revision)| signature(clip, *revision) == form.signature)
        else {
            cx.fail(tr!("audio-clip-changed"));
            return;
        };
        if !form.apply(clip, pcm) {
            cx.fail(tr!("audio-empty-cut"));
            return;
        }
        if let Err(error) = form.apply_lips(arena, &mut after) {
            cx.fail(error);
            return;
        }
        if let Some(edit) =
            SequenceEdit::between(form.picture, tr!("audio-clip-settings"), before, &after)
        {
            Self::apply(cx, edit);
        }
    }

    /// File, Export Animation, Audio: the timeline's sound mixed, through
    /// the export dialog's sound page.
    pub(crate) fn ask_export_audio(&mut self, cx: &mut AppletContext<'_>) {
        let Some((_, sequence, _)) = self.current_timeline(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        if mix_signature(&cx.world.arena, sequence).is_none() {
            cx.fail(tr!("the-timeline-has-no-sound"));
            return;
        }
        let settings = self.anim_ui.sound_settings.clone().unwrap_or_default();
        let mut dialog = ExportDialog::for_sound(tr!("export-animation-audio"), settings);
        dialog.stems = mix::Group::used(sequence).then(|| {
            let direct: Vec<&str> = anim::audio_tracks(sequence)
                .into_iter()
                .filter(|track| {
                    mix::Group::of(sequence, *track).is_none()
                        && Strip::Track(*track).heard(sequence)
                })
                .map(|track| sequence.tracks[track].name.as_str())
                .collect();
            if direct.is_empty() {
                String::new()
            } else {
                tr!("mixer-stems-direct", tracks = direct.join(", "))
            }
        });
        self.anim_ui.sound_export = Some(dialog);
    }

    /// Shows the sound export dialog while it is open; Export asks where
    /// the file goes.
    pub(crate) fn sound_export_ui(&mut self, cx: &mut AppletContext<'_>, ctx: &egui::Context) {
        let Some(dialog) = self.anim_ui.sound_export.as_mut() else {
            return;
        };
        let theme = cx.theme.clone();
        let Some(answer) = dialog.show(ctx, &theme) else {
            return;
        };
        let Some(dialog) = self.anim_ui.sound_export.take() else {
            return;
        };
        if answer != sue_wm::ui::Answer::Accept {
            return;
        }
        let extension = dialog.extension();
        self.anim_ui.sound_settings = Some(dialog.sound);
        let name = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .map_or_else(|| tr!("animation"), |entity| entity.name().to_owned());
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
                "anim-sound",
                &tr!("export-animation-audio"),
                &format!("{name}.{extension}"),
            )
            .types(vec![FileType::new(
                &extension.to_ascii_uppercase(),
                &[extension],
            )])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Writes the timeline's sound to `path` with the sound page's
    /// settings.
    pub(crate) fn write_audio(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((_, sequence, _)) = self.current_timeline(&cx.world.arena) else {
            return;
        };
        let mix = anim::audio::Mixer::new(&cx.world.arena, sequence);
        let Some(length) = mix.end() else {
            cx.fail(tr!("the-timeline-has-no-sound"));
            return;
        };
        let mut settings = self.anim_ui.sound_settings.clone().unwrap_or_default();
        let mut files = vec![(path.to_path_buf(), Stem::Master)];
        if settings.stems && mix::Group::used(sequence) {
            // Files that add up to the mix keep the levels they have in it.
            settings.normalize = false;
            files.extend(mix::Group::ALL.map(|group| (stem_path(path, group), Stem::Group(group))));
        }
        // The file dialog asked about replacing the mix only.
        if !sue_platform::fs::exists(path)
            && let Some((taken, _)) = files
                .iter()
                .find(|(file, _)| sue_platform::fs::exists(file))
        {
            cx.fail(tr!("animation-file-exists", name = taken.display()));
            return;
        }
        self.run_export(cx, What::Sound, path, move |steps| {
            let mut bytes = 0;
            let count = files.len();
            let mut written = Vec::new();
            for (index, (target, stem)) in files.into_iter().enumerate() {
                let done = sue_platform::fs::write_atomic_seekable(&target, |writer| {
                    bytes += settings
                        .options()
                        .write_stereo(
                            writer,
                            settings.extension(),
                            anim::MIX_RATE,
                            length,
                            |first, samples, progress| {
                                steps.go_on()?;
                                steps.set((index as f32 + progress * 0.95) / count as f32);
                                mix.stem(stem, first, samples);
                                Ok(())
                            },
                        )
                        .map_err(std::io::Error::other)?;
                    before_writing(&target, steps).map_err(std::io::Error::other)
                });
                if let Err(error) = done {
                    // Leave no half of a set behind.
                    for file in written {
                        let _ = sue_platform::fs::remove_file(&file);
                    }
                    return Err(error.to_string());
                }
                written.push(target);
            }
            Ok(Done {
                files: count,
                bytes,
                ..Done::default()
            })
        });
    }
}

/// Where a group's file goes beside the mix.
fn stem_path(path: &Path, group: mix::Group) -> PathBuf {
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map_or_else(String::new, |part| part.to_string_lossy().into_owned())
    };
    path.with_file_name(format!(
        "{} {}.{}",
        part(path.file_stem()),
        super::mixer::group_name(group),
        part(path.extension())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Entity, Rate, Time};
    use sue_model::{Sequence, Track};

    fn full(pcm: &PCMFloat1D) -> Clip {
        Clip::new(
            EntityId::new(),
            Time::ZERO,
            Time::from_samples(pcm.frames() as i64, pcm.sample_rate()),
        )
    }

    #[test]
    fn peaks_take_the_loudest_sample_of_each_stretch() {
        let pcm = PCMFloat1D::new(8, 2, vec![0.1, -0.5, 0.2, 0.0, -0.9, 0.3, 0.0, 0.0]).unwrap();
        let window = Window::new(&full(&pcm), &pcm);
        let blocks = peak_blocks(&pcm);
        assert_eq!(
            visible_peaks(window, &blocks, 2.0, 0.0..2.0).collect::<Vec<_>>(),
            [(0, 0.5), (1, 0.9)]
        );
        assert_eq!(visible_peaks(window, &blocks, 4.0, 0.0..4.0).count(), 4);
    }

    #[test]
    fn waveform_panning_crops_the_full_waveform_and_preserves_single_sample_peaks() {
        let mut samples = vec![0.0; 8_192];
        for (frame, value) in [(3, -0.5), (2051, 0.75), (2458, -1.0), (8191, 0.25)] {
            samples[frame] = value;
        }
        let pcm = PCMFloat1D::new(8_192, 1, samples).unwrap();
        let sound = Window::new(&full(&pcm), &pcm);
        let blocks = peak_blocks(&pcm);
        let peaks = |width, range| visible_peaks(sound, &blocks, width, range).collect::<Vec<_>>();
        assert_eq!(peaks(8.0, 2.0..4.0), [(2, 1.0), (3, 0.0)]);
        assert_eq!(peaks(8.0, 2.2..3.9), peaks(8.0, 0.0..8.0)[2..4]);
        assert_eq!(peaks(8.0, 7.0..8.0), [(7, 0.25)]);
        assert_eq!(
            peaks(8_192.0, 2050.0..2053.0),
            [(2050, 0.0), (2051, 0.75), (2052, 0.0)]
        );
        assert!(peaks(8.0, 9.0..10.0).is_empty());
        assert_eq!(peaks(1_000_000.0, 2000.0..2064.0).len(), 64);
    }

    #[test]
    fn waveform_partial_blocks_match_the_faded_samples_after_a_trim() {
        let pcm = PCMFloat1D::new(1000, 1, vec![1.0; 1200]).unwrap();
        let mut clip = full(&pcm);
        assert!(anim::audio::set_timing(
            &mut clip,
            &pcm,
            [0.1; 2],
            [0.25, 0.45]
        ));
        let sound = Window::new(&clip, &pcm);
        let blocks = peak_blocks(&pcm);
        let rendered = sound.rendered().unwrap();
        for width in [1, 3, 9, 64, 97, 1000] {
            for (column, shown) in visible_peaks(sound, &blocks, width as f32, 0.0..width as f32) {
                let start = column * 1000 / width;
                let end = (column + 1) * 1000 / width;
                let heard = rendered.samples()[start..end]
                    .iter()
                    .copied()
                    .fold(0.0_f32, f32::max);
                assert_eq!(shown, heard, "column {column} of {width}");
            }
        }
    }

    #[test]
    fn audio_edits_invalidate_playback_even_when_the_length_is_unchanged() {
        let mut arena = Arena::new();
        let pcm = PCMFloat1D::new(1000, 1, vec![0.25; 1000]).unwrap();
        let entity = Entity::new("Tone", pcm);
        let id = entity.id();
        arena.insert(entity);
        let (pcm, revision) = clip_sound(&arena, id).unwrap();
        let mut track = Track::new("Tone", anim::AUDIO);
        track.insert(Clip::new(id, Time::ZERO, Time::SECOND));
        let mut sequence = Sequence::new(Rate::FPS_24, anim::MIX_RATE);
        sequence.tracks.push(track);
        let key = |sequence: &Sequence| mix_signature(&arena, sequence).unwrap();
        let original = key(&sequence);
        let edit = |sequence: &mut Sequence, cuts, fades| {
            assert!(anim::audio::set_timing(
                &mut sequence.tracks[0].clips_mut()[0],
                pcm,
                cuts,
                fades
            ));
        };
        edit(&mut sequence, [0.0; 2], [0.2, 0.0]);
        assert_ne!(key(&sequence), original);
        edit(&mut sequence, [0.2, 0.0], [0.0; 2]);
        let head = key(&sequence);
        edit(&mut sequence, [0.0, 0.2], [0.0; 2]);
        assert_ne!(key(&sequence), head);
        edit(&mut sequence, [0.0; 2], [0.0; 2]);
        assert_eq!(key(&sequence), original);
        let clip = &sequence.tracks[0].clips()[0];
        assert_ne!(signature(clip, revision), signature(clip, revision + 1));
        let mut moved = clip.clone();
        moved.start = Time::SECOND;
        anim::audio::set_volume(&mut moved, 0.5);
        assert_eq!(window_key(clip, revision), window_key(&moved, revision));
        assert_ne!(signature(clip, revision), signature(&moved, revision));
        sequence.tracks[0].muted = true;
        assert_eq!(mix_signature(&arena, &sequence), None);
    }
}
