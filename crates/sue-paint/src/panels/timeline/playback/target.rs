//! Keep the current drawing, the selected layer and the playhead in step.
//! A cel lock belongs to one open picture. It changes only the editor
//! view, never the timeline used for playback and export.

use super::{SuePaint, anim, doc, drawn_in};
use crate::three::world;
use sue_core::{Arena, EntityId};
use sue_model::picture;

/// A timeline selection follows timing edits, including an Undo that
/// removes a copied cel and a Redo that restores it. A manual layer
/// selection immediately releases this association.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimingTarget {
    folder: EntityId,
    selected: EntityId,
    frame: u32,
    revision: u64,
}

impl TimingTarget {
    fn new(
        arena: &Arena,
        picture: EntityId,
        folder: EntityId,
        selected: EntityId,
        frame: u32,
    ) -> Option<Self> {
        Some(Self {
            folder,
            selected,
            frame,
            revision: arena.get_by_id(picture).ok()?.revision(),
        })
    }

    pub(crate) fn refresh(self, arena: &Arena, doc: &mut crate::studio::Doc) -> Option<Self> {
        if doc.layer != Some(self.selected) || doc.frame != self.frame {
            return None;
        }
        let revision = arena.get_by_id(doc.picture).ok()?.revision();
        if self.revision == revision && arena.get_by_id(self.selected).is_ok() {
            return Some(self);
        }
        let seq = anim::timeline(arena, doc.picture)?;
        let track = anim::track_of(seq, self.folder)?;
        if picture::picture_of(arena, self.folder) != Some(doc.picture) {
            return None;
        }
        let locked = doc
            .cel_lock
            .filter(|&cel| anim::cel_folder(arena, cel) == Some(self.folder));
        let shown = locked.or_else(|| {
            if world::owner(arena, self.folder).is_some() {
                world::cels::held(arena, doc.picture, self.folder, doc.frame)
            } else {
                anim::cel_at(&seq.tracks[track], seq.rate, doc.frame)
                    .filter(|&cel| anim::may_show(arena, seq, track, cel))
            }
        });
        let selected = shown
            .map(|cel| drawn_in(arena, doc.picture, cel, doc.layer))
            .unwrap_or(self.folder);
        if doc.layer != Some(selected) {
            doc.layer = Some(selected);
            doc.picked.clear();
            doc.mask_edit = false;
            doc.show_lock = false;
        }
        doc.track = track;
        Some(Self {
            selected,
            revision,
            ..self
        })
    }
}

#[derive(Clone, Copy)]
enum Seek {
    Play,
    Scrub,
    Pick { track: usize, keys: bool },
}

impl SuePaint {
    pub(crate) fn locked_cel(&self, arena: &Arena) -> Option<EntityId> {
        let doc = self.doc()?;
        let cel = doc.cel_lock?;
        let folder = anim::cel_folder(arena, cel)?;
        let sequence = anim::timeline(arena, doc.picture)?;
        if picture::picture_of(arena, cel) != Some(doc.picture)
            || anim::track_of(sequence, folder).is_none()
        {
            return None;
        }
        Some(cel)
    }

    pub(crate) fn clear_cel_lock(&mut self) {
        if let Some(doc) = self.doc_mut() {
            doc.cel_lock = None;
            doc.show_lock = false;
        }
    }

    pub(crate) fn toggle_cel_lock(&mut self, arena: &Arena) {
        let next = if self.locked_cel(arena).is_some() {
            None
        } else {
            self.editing_cel(arena)
                .filter(|cel| anim::cel_folder(arena, *cel).is_some())
        };
        if let Some(doc) = self.doc_mut() {
            doc.cel_lock = next;
            let frame = doc.frame;
            self.go_to_frame(arena, i64::from(frame));
        }
    }

    /// Resolve a lock for the requested row, including a World plane.
    /// A different track can still be selected as a light table source.
    pub(crate) fn lock_in(&self, arena: &Arena, folder: EntityId) -> Option<EntityId> {
        self.locked_cel(arena)
            .filter(|cel| anim::cel_folder(arena, *cel) == Some(folder))
    }

    /// Unlike the playback clock, a manual seek stops transport and
    /// leaves the audio cursor on the requested frame.
    pub(crate) fn go_to_frame(&mut self, arena: &Arena, frame: i64) {
        self.seek_frame(arena, frame, Seek::Scrub);
    }

    pub(super) fn play_frame(&mut self, arena: &Arena, frame: u32) {
        self.seek_frame(arena, i64::from(frame), Seek::Play);
    }

    pub(crate) fn pick_timing(&mut self, arena: &Arena, track: usize, frame: u32, keys: bool) {
        self.seek_frame(arena, i64::from(frame), Seek::Pick { track, keys });
    }

    fn seek_frame(&mut self, arena: &Arena, frame: i64, how: Seek) {
        let Some((picture, sequence, length)) = self.current_timeline(arena) else {
            return;
        };
        if self.world_stroke_active() {
            return;
        }
        let frame = frame.rem_euclid(i64::from(length)) as u32;
        let Some(doc) = self.doc() else { return };
        let current = doc.layer;
        let layer_track = current.and_then(|layer| anim::track_for_layer(arena, sequence, layer));
        let (track, pick, keys) = match how {
            Seek::Pick { track, keys } if track < sequence.tracks.len() => (track, true, keys),
            Seek::Pick { .. } => return,
            _ => (
                layer_track
                    .unwrap_or(doc.track)
                    .min(sequence.tracks.len().saturating_sub(1)),
                false,
                false,
            ),
        };
        let mut follow = None;
        let target = sequence
            .tracks
            .get(track)
            .and_then(|row| {
                if keys || row.kind != anim::CELS {
                    return anim::track_folder(row)
                        .or_else(|| anim::setup::track_layer(row))
                        .filter(|_| pick)
                        .map(Some);
                }
                let folder = anim::track_folder(row);
                let on_plane = folder.is_some_and(|f| world::owner(arena, f).is_some());
                if !pick && let Some(layer) = current {
                    let anchored = crate::camera::is_camera(arena, layer)
                        || arena.get_by_id(layer).is_ok_and(anim::motion::keyframes_on);
                    if (!on_plane && anchored)
                        || (folder.is_some() && layer_track != Some(track))
                        || (folder.is_none()
                            && !row.clips().iter().any(|clip| clip.source == layer))
                    {
                        return None;
                    }
                }
                follow = folder;
                let locked = folder
                    .filter(|_| self.timeline_on)
                    .and_then(|id| self.lock_in(arena, id));
                let at = if on_plane && !self.timeline_on {
                    0
                } else {
                    frame
                };
                let exposed = || match folder {
                    Some(f) if on_plane => world::cels::held(arena, picture, f, at),
                    _ => anim::cel_at(row, sequence.rate, at).filter(|cel| {
                        picture::picture_of(arena, *cel) == Some(picture)
                            && anim::may_show(arena, sequence, track, *cel)
                    }),
                };
                // A blank selects the folder (or nothing for an old unlinked
                // track). Never leave a previous drawing under the brush.
                Some(
                    locked
                        .or_else(exposed)
                        .map(|cel| drawn_in(arena, picture, cel, current))
                        .or(folder),
                )
            })
            .unwrap_or(current);
        if !matches!(how, Seek::Play) {
            self.cel_peek = None;
        }
        let linked = follow.zip(target).and_then(|(folder, selected)| {
            TimingTarget::new(arena, picture, folder, selected, frame)
        });
        let Some(doc) = self.doc_mut() else { return };
        doc.timing_target = linked;
        if !matches!(how, Seek::Play) {
            doc.playing = None;
        }
        doc.show_lock = false;
        doc.track = track;
        doc.frame = frame;
        if current != target {
            doc.layer = target;
            doc.picked.clear();
            doc.mask_edit = false;
            if let Some(old) = current
                && self.extras.world.projected == Some(old)
            {
                let plane = world::member(arena, old);
                self.extras.world.projected = target.filter(|t| world::member(arena, *t) == plane);
                self.extras.world.ink_map = None;
            }
        }
    }

    /// Browsing frames shows their real exposure. On the first drawing
    /// press, show the held drawing until the next seek. This is separate
    /// from the user's persistent Show Edited Cel Only preference.
    pub(crate) fn begin_cel_drawing(&mut self, arena: &Arena) {
        if !self.timeline_on {
            return;
        }
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
        }
        self.cel_peek = None;
        let Some(cel) = self.locked_cel(arena) else {
            return;
        };
        let Some(layer) = self.layer() else { return };
        if cel != layer && !doc::folders_around(arena, layer).contains(&cel) {
            return;
        }
        let Some(doc) = self.doc_mut() else { return };
        if doc.show_lock {
            return;
        }
        doc.show_lock = true;
        if let Some(mut view) = doc.compositor.view().cloned() {
            show_target(arena, doc.picture, &mut view, cel);
            doc.compositor.set_view(Some(view));
            if self.extras.world.projected.is_some() {
                self.prepare_world_input(arena);
            }
        }
    }

    pub(crate) fn displayed_lock(&self, arena: &Arena) -> Option<EntityId> {
        self.doc()
            .filter(|doc| doc.playing.is_none() && (doc.show_lock || self.edited_cel_only))?;
        self.locked_cel(arena)
    }

    /// Layer palette and clipboard edits can select a different drawing
    /// without moving the playhead. Refuse ink on a hidden cel even then.
    pub(crate) fn drawing_exposed(&self, arena: &Arena, layer: EntityId) -> bool {
        let Some(doc) = self.doc().filter(|_| self.timeline_on) else {
            return true;
        };
        let Some(sequence) = anim::timeline(arena, doc.picture) else {
            return true;
        };
        for cel in std::iter::once(layer).chain(doc::folders_around(arena, layer)) {
            let Some(folder) = anim::cel_folder(arena, cel) else {
                continue;
            };
            let Some(track) = anim::track_of(sequence, folder) else {
                continue;
            };
            let shown = self
                .displayed_lock(arena)
                .filter(|c| anim::cel_folder(arena, *c) == Some(folder))
                .or_else(|| anim::cel_at(&sequence.tracks[track], sequence.rate, doc.frame));
            if shown != Some(cel) {
                return false;
            }
        }
        true
    }
}

/// A folder drawing is shown as a unit, including all its child layers.
/// Keep any opacity, camera and motion channels in the frame intact.
pub(crate) fn show_target(
    arena: &Arena,
    picture: EntityId,
    view: &mut crate::composite::FrameView,
    cel: EntityId,
) {
    let Some(folder) = anim::cel_folder(arena, cel) else {
        return;
    };
    if view.hidden.contains(&folder) {
        return;
    }
    for member in doc::members(arena, picture, folder) {
        if member == cel || doc::folders_around(arena, member).contains(&cel) {
            view.hidden.remove(&member);
        } else {
            view.hidden.insert(member);
        }
    }
    view.onion
        .retain(|s| s.cel != cel && !doc::folders_around(arena, s.cel).contains(&cel));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera, canvas::with_test_layers};
    use sue_core::Time;

    fn sample() -> (Vec<u8>, bool) {
        (vec![120; 80 * 40 * 4], false)
    }

    #[test]
    fn locked_folder_cel_follows_only_its_picture_and_recovers_on_unlock() {
        with_test_layers(vec![sample(), sample(), sample()], |paint, cx, layers| {
            let pic = paint.picture().unwrap();
            let (create, folder, track) = anim::add_folder(&cx.world.arena, pic, None);
            assert!(SuePaint::apply(cx, create));
            let (group, cel) = doc::new_folder(&cx.world.arena, pic, None, false);
            assert!(SuePaint::apply(cx, group));
            for (child, parent) in [
                (cel, folder),
                (layers[0], cel),
                (layers[1], cel),
                (layers[2], folder),
            ] {
                let edit = doc::set_folder(&cx.world.arena, child, Some(parent)).unwrap();
                assert!(SuePaint::apply(cx, edit));
            }
            let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
            for (frame, id) in [(0, Some(cel)), (4, Some(layers[2])), (8, None)] {
                seq = anim::assign(&seq, track, frame, id, pic, 24);
            }
            assert!(SuePaint::apply(cx, anim::set(pic, seq, "exposures")));
            paint.timeline_on = true;
            let arena = &cx.world.arena;
            paint.doc_mut().unwrap().layer = Some(layers[0]);
            paint.pick_timing(arena, track, 0, false);
            assert_eq!(paint.layer(), Some(layers[0]), "keep the chosen child");
            paint.toggle_cel_lock(arena);
            paint.go_to_frame(arena, 4);
            assert_eq!(paint.editing_cel(arena), Some(cel));
            assert_eq!(paint.layer(), Some(layers[0]));
            assert!(!paint.drawing_exposed(arena, layers[0]));
            paint.begin_cel_drawing(arena);
            assert!(paint.drawing_exposed(arena, layers[0]));
            let mut view = anim::frame_view(arena, pic, 4, None, None).unwrap();
            show_target(arena, pic, &mut view, cel);
            assert!(view.hidden.contains(&layers[2]));
            for id in [cel, layers[0], layers[1]] {
                assert!(!view.hidden.contains(&id));
            }
            paint.go_to_frame(arena, 8);
            assert!(paint.displayed_lock(arena).is_none());
            assert_eq!(paint.layer(), Some(layers[0]));
            let (new, other) = doc::create(&doc::NewPicture {
                name: "other".into(),
                width: 40,
                height: 40,
                ..doc::NewPicture::default()
            })
            .unwrap();
            assert!(SuePaint::apply(cx, new));
            let arena = &cx.world.arena;
            paint.activate(arena, other);
            assert!(paint.editing_cel(arena).is_none());
            paint.activate(arena, pic);
            assert_eq!(paint.locked_cel(arena), Some(cel));
            let doc = paint.doc_mut().unwrap();
            doc.picked.push(layers[0]);
            doc.mask_edit = true;
            paint.toggle_cel_lock(arena);
            assert_eq!(paint.layer(), Some(folder), "blank after release");
            assert!(paint.doc().unwrap().picked.is_empty());
            assert!(!paint.doc().unwrap().mask_edit);
            paint.go_to_frame(arena, 4);
            assert_eq!(paint.layer(), Some(layers[2]));
            assert!(!paint.drawing_exposed(arena, layers[0]));
        });
    }

    #[test]
    fn manual_seek_stops_play_and_leaves_a_camera_selected() {
        with_test_layers(vec![sample()], |paint, cx, ids| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 24, 24);
            assert!(SuePaint::apply(cx, timeline));
            let (create, cam) = camera::new_camera(&cx.world.arena, pic, Some(ids[0]));
            assert!(SuePaint::apply(cx, create));
            let arena = &cx.world.arena;
            let doc = paint.doc_mut().unwrap();
            doc.layer = Some(cam);
            doc.playing = Some((cx.view.now, 0));
            paint.play_frame(arena, 3);
            assert!(paint.doc().unwrap().playing.is_some());
            paint.go_to_frame(arena, -1);
            assert_eq!(paint.doc().unwrap().frame, 23);
            assert_eq!(paint.layer(), Some(cam));
            assert!(paint.doc().unwrap().playing.is_none());
        });
    }

    #[test]
    fn camera_fades_use_the_same_frame_in_the_canvas_and_export() {
        with_test_layers(vec![sample()], |paint, cx, ids| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 24, 24);
            assert!(SuePaint::apply(cx, timeline));
            let (create, cam) = camera::new_camera(&cx.world.arena, pic, Some(ids[0]));
            assert!(SuePaint::apply(cx, create));
            let rate = anim::timeline(&cx.world.arena, pic).unwrap().rate;
            for (index, alpha) in [(0, 1.), (12, 0.)] {
                let edit = camera::key_value(
                    &cx.world.arena,
                    cam,
                    camera::OPACITY,
                    Time::from_frames(index, rate),
                    alpha,
                    anim::motion::Ease::Linear,
                );
                assert!(SuePaint::apply(cx, edit));
            }
            paint.toolbox.pick(crate::tools::Tool::Pen);
            paint.timeline_on = true;
            let ctx = egui::Context::default();
            for render_camera in [true, false] {
                let set = anim::setup::Playback {
                    render_camera,
                    ..anim::setup::Playback::default()
                };
                assert!(SuePaint::apply(cx, set.apply(pic)));
                for (index, alpha) in [(0, 1.), (6, 0.5), (12, 0.)] {
                    paint.go_to_frame(&cx.world.arena, i64::from(index));
                    paint.animate(cx, &ctx, None);
                    let current = paint.doc().unwrap().compositor.view().unwrap();
                    let saved = anim::frame_view(&cx.world.arena, pic, index, None, None).unwrap();
                    let opacity = |view: &crate::composite::FrameView| {
                        view.opacities
                            .iter()
                            .find(|(id, _)| *id == cam)
                            .map(|(_, a)| *a)
                    };
                    assert_eq!(opacity(&saved), render_camera.then_some(alpha));
                    assert_eq!(opacity(current), opacity(&saved));
                    assert_eq!(current.cameras, saved.cameras);
                }
            }
        });
    }
}
