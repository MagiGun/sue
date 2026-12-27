//! Timeline notes belong to a track, drawing roles to a layer. Both use
//! paths so that even two folders with the same name stay distinct.

use std::collections::{HashMap, HashSet};

use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Time};
use sue_io::clip::{
    ClipAnnotation as Entry, ClipAnnotations, ClipContent, ClipDrawingRole as Role, ClipLayerPath,
    ClipTick as Tick, ClipTrackTarget as Target,
};
use sue_model::Sequence;

use super::{Edit, Line, Outcome, Parts, anim, setup};
use anim::cels::drawing;
use anim::editing::{self, TrackLabel};

#[cfg(test)]
mod tests;

pub(super) fn out(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    parts: &mut Parts,
    path_of: &HashMap<EntityId, &ClipLayerPath>,
    audio_slots: &HashMap<usize, u32>,
) {
    let length = anim::length(arena, picture);
    let mut lost = false;
    let mut entries = Vec::new();
    let mut add = |frame: u32, entry: Option<Entry>| {
        // Keep at most one over the limit. An oversized part is rejected
        // as a unit, independent of the layer map's iteration order.
        if let Some(entry) = entry
            && frame < length
            && entries.len() <= ClipAnnotations::LIMIT
            && entry.is_valid()
        {
            entries.push(entry);
        } else {
            lost = true;
        }
    };
    for label in setup::labels(arena, picture) {
        add(label.frame, Some(Entry::Label(label.frame, label.name)));
    }
    let path = |id| path_of.get(&id).map(|path| (*path).clone());
    for (index, track) in sequence.tracks.iter().enumerate() {
        let target = match track.kind.as_str() {
            anim::CELS => anim::track_folder(track).and_then(path).map(Target::Cels),
            setup::CAMERA => anim::track_folder(track).and_then(path).map(Target::Camera),
            setup::LAYER => setup::track_layer(track).and_then(path).map(Target::Layer),
            anim::AUDIO => audio_slots.get(&index).copied().map(Target::Audio),
            _ => None,
        };
        for (frame, label) in editing::track_labels(track) {
            let kind = match label {
                TrackLabel::InBetween => Tick::InBetween,
                TrackLabel::InBetweenDone => Tick::InBetweenDone,
                TrackLabel::ReverseSheet => Tick::ReverseSheet,
            };
            add(
                frame,
                target.clone().map(|track| Entry::Tick(track, frame, kind)),
            );
        }
        for note in editing::track_notes(track) {
            add(
                note.frame,
                target
                    .clone()
                    .map(|track| Entry::Note(track, note.frame, note.range, note.name)),
            );
        }
        if track.kind == anim::CELS {
            for (frame, name) in editing::wanted_cels(track, sequence.rate) {
                add(
                    frame,
                    match &target {
                        Some(Target::Cels(folder)) => {
                            Some(Entry::Wanted(folder.clone(), frame, name))
                        }
                        _ => None,
                    },
                );
            }
        }
    }
    // Include marked drawings even when no exposure currently shows them.
    let folders: HashSet<&[u32]> = parts
        .folders
        .iter()
        .filter_map(|(path, content)| {
            matches!(content, ClipContent::AnimationFolder(_)).then_some(path.0.as_slice())
        })
        .collect();
    for (layer, path) in path_of {
        let Some(role) = arena.get_by_id(*layer).ok().and_then(drawing::Role::of) else {
            continue;
        };
        let role = match role {
            drawing::Role::Key => Role::Key,
            drawing::Role::Breakdown => Role::Breakdown,
            drawing::Role::Between => Role::Between,
        };
        let parent = path.0.split_last().map(|(_, parent)| parent);
        add(
            0,
            parent
                .filter(|p| folders.contains(p))
                .map(|_| Entry::Drawing((*path).clone(), role)),
        );
    }
    if entries.is_empty() && !lost {
        return;
    }
    let outcome = match ClipAnnotations::try_from(entries) {
        Ok(notes) if !notes.is_empty() => {
            parts.annotations = Some(notes);
            Outcome::SueOnly
        }
        _ => {
            lost = true;
            Outcome::LeftOut
        }
    };
    parts
        .lines
        .push(Line::new(tr!("clip-report-annotations"), outcome).lost(lost));
}

#[derive(Default)]
struct Marks {
    ticks: Vec<String>,
    notes: Vec<String>,
}

pub(super) fn restore(
    annotations: &ClipAnnotations,
    picture: EntityId,
    sequence: &mut Sequence,
    length: u32,
    id_of: &HashMap<&ClipLayerPath, EntityId>,
    audio_tracks: &HashMap<u32, usize>,
    mut edit: Edit,
) -> (Edit, Line) {
    let mut labels = Vec::new();
    let mut rows: HashMap<usize, Marks> = HashMap::new();
    let mut lost = false;
    let tracks: HashMap<_, _> = sequence
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(index, track)| {
            let id = anim::track_folder(track).or_else(|| setup::track_layer(track))?;
            Some((id, (index, track.kind.clone())))
        })
        .collect();
    let linked = |path: &ClipLayerPath, kind: &str| {
        let (index, actual) = tracks.get(id_of.get(path)?)?;
        (kind == actual.as_str()).then_some(*index)
    };
    let index = |target: &Target| match target {
        Target::Cels(folder) => linked(folder, anim::CELS),
        Target::Camera(folder) => linked(folder, setup::CAMERA),
        Target::Layer(layer) => linked(layer, setup::LAYER),
        Target::Audio(slot) => audio_tracks.get(slot).copied(),
    };
    for entry in annotations.entries() {
        match entry {
            Entry::Label(frame, name) if *frame < length => {
                labels.push(format!("{frame}:{name}"));
            }
            Entry::Tick(target, frame, kind) if *frame < length => {
                let Some(row) = index(target) else {
                    lost = true;
                    continue;
                };
                let label = match kind {
                    Tick::InBetween => TrackLabel::InBetween,
                    Tick::InBetweenDone => TrackLabel::InBetweenDone,
                    Tick::ReverseSheet => TrackLabel::ReverseSheet,
                };
                rows.entry(row)
                    .or_default()
                    .ticks
                    .push(format!("{frame}:{}", label.name()));
            }
            Entry::Note(target, frame, range, name) if *frame < length => {
                let Some(row) = index(target) else {
                    lost = true;
                    continue;
                };
                rows.entry(row)
                    .or_default()
                    .notes
                    .push(format!("{frame}\t{range}\t{name}"));
            }
            Entry::Wanted(folder, frame, name) if *frame < length => {
                let Some(row) = linked(folder, anim::CELS) else {
                    lost = true;
                    continue;
                };
                // exposure_track uses the folder itself as the source
                // of a blank. A held blank is not a key at this frame.
                let at = Time::from_frames(i64::from(*frame), sequence.rate);
                let clips = sequence.tracks[row].clips_mut();
                let Ok(i) = clips.binary_search_by_key(&at, |clip| clip.start) else {
                    lost = true;
                    continue;
                };
                if id_of.get(folder) == Some(&clips[i].source) {
                    clips[i].properties.set(editing::WANTED_CEL, name.clone());
                } else {
                    lost = true;
                }
            }
            Entry::Drawing(path, role) => {
                let Some(id) = id_of.get(path) else {
                    lost = true;
                    continue;
                };
                let mut parent = path.clone();
                parent.0.pop();
                if linked(&parent, anim::CELS).is_none() {
                    lost = true;
                    continue;
                }
                let role = match role {
                    Role::Key => drawing::Role::Key,
                    Role::Breakdown => drawing::Role::Breakdown,
                    Role::Between => drawing::Role::Between,
                };
                edit = edit.then(SetProperty::new(*id, drawing::PROPERTY, role.name()));
            }
            _ => lost = true,
        }
    }
    if !labels.is_empty() {
        edit = edit.then(SetProperty::new(picture, setup::LABELS, labels.join("\n")));
    }
    for (index, marks) in rows {
        let properties = &mut sequence.tracks[index].properties;
        if !marks.ticks.is_empty() {
            properties.set(editing::TRACK_LABELS, marks.ticks.join(";"));
        }
        if !marks.notes.is_empty() {
            properties.set(editing::TRACK_NOTES, marks.notes.join("\n"));
        }
    }
    (
        edit,
        Line::new(tr!("clip-report-annotations"), Outcome::Exact).lost(lost),
    )
}
