//! Editing the timeline: what the palette's clicks, drags and menus ask
//! for ([`Action`]), and the timeline commands that do the same through
//! the registry (cut, copy, paste and delete of picked frames, clips,
//! labels, the playback range, keyframes, New Timeline and Change
//! Settings). Every change to the picture is one undo step.

use sue_core::txn::{DespawnEntity, SetProperty};
use sue_core::{EntityId, Time};
use sue_model::{Sequence, SequenceEdit};
use sue_wm::AppletContext;

use super::Edit;
use super::forms::{
    AssignManyForm, InsertForm, LabelForm, RepeatForm, TimelineForm, TrackNoteForm,
};
use crate::anim;
use crate::anim::audio::clips::{self, Op, Place};
use crate::anim::audio::mix::{Strip, strip_of};
use crate::anim::editing::range::{self, Operation};
use crate::anim::editing::{self, Selection, TrackLabel};
use crate::anim::motion::Ease;
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;

mod locks;

/// What the Timeline palette asked for in a frame, done once it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// Go to `frame` on track `track` (a click on a cell).
    Go { track: usize, frame: u32 },
    /// Pick the layer or folder that owns a transform mark, even if
    /// the same row also exposes a drawing here.
    GoKey { track: usize, frame: u32 },
    /// Show `cel` (or a blank, `None`) on `track` from `frame`.
    Assign {
        track: usize,
        frame: u32,
        cel: Option<EntityId>,
    },
    /// Pick frames on tracks.
    Select(Selection),
    /// Move what is picked to start at `frame`.
    MoveTo(u32),
    /// Alt-drag repeats the drawings, keeping their original assignments.
    CopyCelsTo(u32),
    /// Move the key of `track` that starts on `from` to start on `to`
    /// (a drag of a picked cel's first frame): the holds around it change.
    MoveKey { track: usize, from: u32, to: u32 },
    /// Move the keyframe of `layer` (a layer, folder or camera folder) on
    /// frame `from` to frame `to` (a drag of its mark).
    DragKeyframe {
        layer: EntityId,
        from: u32,
        to: u32,
        duplicate: bool,
    },
    /// Show or hide a track's layer or folder.
    Eye(usize, bool),
    /// Change one clip of a sound.
    Sound(Place, Op),
    /// Mute or unmute an audio track.
    AudioMute(usize),
    /// Take an audio track away.
    AudioDelete(usize),
    /// Audio Clip Settings of an audio track.
    AudioSettings(usize),
    /// Make the timeline kept aside in `Some(entity)` the one shown.
    Switch(EntityId),
    /// Open (`true`) or fold a folder's rows, as the Layer palette's fold
    /// arrow does (one undo step).
    Fold(EntityId, bool),
}

impl SuePaint {
    /// What is picked on the timeline now: the selection, else the frame
    /// shown on the current track.
    pub(crate) fn timeline_selection(
        &self,
        arena: &sue_core::Arena,
        sequence: &Sequence,
    ) -> Selection {
        if self.anim_ui.graph.open {
            let layers = self.timeline_key_layer(arena).and_then(|layer| {
                anim::setup::track_of_layer(sequence, layer)
                    .or_else(|| anim::track_of(sequence, layer))
            });
            let frame = self.doc().map_or(0, |doc| doc.frame);
            return Selection::dragged(layers.into_iter().collect(), frame, frame);
        }
        self.anim_ui
            .selection
            .clone()
            .filter(|selection| {
                self.anim_ui.selection_picture == self.picture()
                    && !selection.tracks.is_empty()
                    && selection
                        .tracks
                        .iter()
                        .all(|track| *track < sequence.tracks.len())
            })
            .unwrap_or_else(|| {
                let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
                let track = self
                    .layer()
                    .and_then(|layer| anim::setup::track_of_layer(sequence, layer))
                    .unwrap_or(track);
                Selection::dragged(vec![track], frame, frame)
            })
    }

    /// Does what the palette asked for.
    pub(crate) fn timeline_action(&mut self, cx: &mut AppletContext<'_>, action: Action) {
        let Some((picture, sequence, length)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        match action {
            Action::Go { track, frame } | Action::GoKey { track, frame }
                if sequence
                    .tracks
                    .get(track)
                    .is_some_and(|track| track.kind == anim::AUDIO) =>
            {
                let arena = &cx.world.arena;
                self.anim_ui.clips.choose(picture, None);
                self.go_to_frame(arena, i64::from(frame));
                self.pick_strip(arena, Strip::Track(track));
            }
            Action::Go { track, frame } | Action::GoKey { track, frame } => {
                self.anim_ui.mixer.let_go();
                self.anim_ui.clips.choose(picture, None);
                self.pick_timing(
                    &cx.world.arena,
                    track,
                    frame,
                    matches!(action, Action::GoKey { .. }),
                );
            }
            Action::Assign { track, frame, cel } => {
                let arena = &cx.world.arena;
                let editable = match cel {
                    Some(cel) => self.cel_placement_editable(arena, track, frame, cel),
                    None => self.timing_editable(arena, track, frame..frame.saturating_add(1)),
                };
                if !editable {
                    cx.fail(tr!("timeline-locked-rows"));
                    return;
                }
                if let Some(doc) = self.doc_mut() {
                    doc.track = track;
                }
                if cel.is_some_and(|cel| !anim::may_show(&cx.world.arena, &sequence, track, cel)) {
                    cx.notify(tr!("only-cels-of-this-animation-folder"));
                } else {
                    let changed = anim::assign(&sequence, track, frame, cel, picture, length);
                    Self::apply(cx, anim::set(picture, changed, &tr!("specify-cels")));
                }
                self.pick_timing(&cx.world.arena, track, frame, false);
            }
            Action::Select(selection) => {
                self.anim_ui.mixer.let_go();
                self.anim_ui.clips.choose(picture, None);
                self.anim_ui.selection_picture = Some(picture);
                if let Some(track) = selection.tracks.first().copied()
                    && let Some(doc) = self.doc_mut()
                {
                    doc.track = track;
                }
                self.anim_ui.selection = Some(selection);
            }
            Action::MoveTo(to) | Action::CopyCelsTo(to) => {
                let selection = self.timeline_selection(&cx.world.arena, &sequence);
                let copying = matches!(action, Action::CopyCelsTo(_));
                let operation = if copying {
                    Operation::CopyCels(to)
                } else {
                    Operation::Move(to)
                };
                if Self::apply_frame_range(cx, picture, &selection, operation) {
                    self.anim_ui.selection = Some(Selection {
                        tracks: selection.tracks.clone(),
                        start: to,
                        end: to + selection.span(),
                    });
                    if copying {
                        self.pick_timing(&cx.world.arena, selection.tracks[0], to, false);
                    } else {
                        self.go_to_frame(&cx.world.arena, i64::from(to));
                    }
                }
            }
            Action::MoveKey { track, from, to } => {
                // Dragging either direction resizes both adjacent holds.
                let affected = from.saturating_sub(1)..from.saturating_add(1);
                if !self.timing_editable(&cx.world.arena, track, affected) {
                    cx.fail(tr!("timeline-locked-rows"));
                    return;
                }
                // Kept between the keys around it, as the drag showed.
                let Some(range) = editing::key_moves(&sequence, track, from, length) else {
                    return;
                };
                let to = to.clamp(*range.start(), *range.end());
                let Some(moved) = editing::move_key(&sequence, track, from, to, length) else {
                    return;
                };
                if Self::apply(cx, anim::set(picture, moved, &tr!("move-cels"))) {
                    self.anim_ui.selection = Some(Selection::dragged(vec![track], to, to));
                    self.timeline_action(cx, Action::Go { track, frame: to });
                }
            }
            Action::DragKeyframe {
                layer,
                from,
                to,
                duplicate,
            } => {
                let strip = strip_of(&sequence, layer);
                let track = match strip {
                    Some(Strip::Track(track)) => Some(track),
                    _ => anim::setup::track_of_layer(&sequence, layer)
                        .or_else(|| anim::track_of(&sequence, layer)),
                };
                let Some(track) = track else {
                    return;
                };
                let keys = &self.anim_ui.picked_keys;
                if !keys.contains(&(layer, from)) {
                    return;
                }
                let offset = i64::from(to) - i64::from(from);
                match range::drag_keyframes(&cx.world.arena, picture, keys, offset, duplicate) {
                    Ok(Some(edit)) => {
                        if Self::apply(cx, edit) {
                            self.anim_ui.picked_keys =
                                range::shifted_keys(keys, length, offset, duplicate)
                                    .unwrap_or_default();
                            self.anim_ui.selection = Some(Selection::dragged(vec![track], to, to));
                            self.timeline_action(cx, Action::GoKey { track, frame: to });
                        }
                    }
                    Ok(None) => {}
                    Err(reason) => cx.fail(reason),
                }
            }
            Action::Eye(track, visible) => {
                match sequence.tracks.get(track).and_then(|row| {
                    anim::track_folder(row).or_else(|| anim::setup::track_layer(row))
                }) {
                    Some(layer) => {
                        Self::apply(
                            cx,
                            crate::doc::set(layer, sue_model::picture::VISIBLE, visible),
                        );
                    }
                    None => {
                        let mut toggled = sequence.clone();
                        toggled.tracks[track].muted = !visible;
                        Self::apply(
                            cx,
                            anim::set(picture, toggled, &tr!("show-or-hide-the-animation-folder")),
                        );
                    }
                }
            }
            Action::Sound(place, op) => {
                let Some((after, chosen)) = clips::change(&cx.world.arena, &sequence, place, op)
                else {
                    if let Some(track) = sequence.tracks.get(place.0).filter(|row| row.locked) {
                        cx.fail(tr!("is-locked", name = &track.name));
                    }
                    return;
                };
                let label = match op {
                    Op::Move { .. } => tr!("move-audio"),
                    Op::Start(_) | Op::End(_) => tr!("trim-audio"),
                    Op::Fades(_) => tr!("fade-audio"),
                    Op::Split(_) => tr!("split-clip"),
                    Op::Delete => tr!("delete-audio-clip"),
                };
                if let Some(edit) = SequenceEdit::between(picture, label, &sequence, &after)
                    && Self::apply(cx, edit)
                {
                    self.anim_ui.clips.choose(picture, chosen);
                    self.anim_ui.audio_track = Some(chosen.map_or(place.0, |place| place.0));
                }
            }
            Action::AudioMute(track) => {
                let mut toggled = sequence.clone();
                let muted = toggled.tracks[track].muted;
                toggled.tracks[track].muted = !muted;
                let label = if muted {
                    tr!("unmute-audio")
                } else {
                    tr!("mute-audio")
                };
                Self::apply(cx, anim::set(picture, toggled, &label));
            }
            Action::AudioDelete(track) => {
                self.anim_ui.clips.choose(picture, None);
                self.anim_ui.mixer.let_go();
                let mut edit = anim::set(
                    picture,
                    anim::without_track(&sequence, track),
                    &tr!("delete-audio-track"),
                );
                // Its level and pan go with it.
                if let Some(strip) = Strip::Track(track)
                    .entity(&sequence)
                    .filter(|id| cx.world.arena.get_by_id(*id).is_ok())
                {
                    edit = edit.then(DespawnEntity::new(strip));
                }
                Self::apply(cx, edit);
            }
            Action::AudioSettings(track) => {
                self.anim_ui.audio_track = Some(track);
                self.ask_audio_clip(cx, track);
            }
            Action::Fold(folder, open) => {
                Self::apply(cx, crate::doc::set(folder, crate::doc::OPEN, open));
            }
            Action::Switch(aside) => {
                if let Some(edit) = anim::setup::switch_timeline(&cx.world.arena, picture, aside) {
                    Self::apply(cx, edit);
                    self.anim_ui.selection = None;
                    self.anim_ui.clips.choose(picture, None);
                    self.go_to_frame(&cx.world.arena, 0);
                }
            }
        }
    }

    fn apply_frame_range(
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        selection: &Selection,
        operation: Operation<'_>,
    ) -> bool {
        match range::change(&cx.world.arena, picture, selection, operation) {
            Ok(Some(edit)) => Self::apply(cx, edit),
            Ok(None) => false,
            Err(reason) => {
                cx.fail(reason);
                false
            }
        }
    }

    /// Timeline clipboard commands work on one row per selected track.
    /// Never replace a good clipboard with a rejected cut.
    pub(crate) fn timeline_clipboard(&mut self, cx: &mut AppletContext<'_>, what: &str) {
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            return;
        };
        let Some(sequence) = anim::timeline(arena, picture) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let selection = self.timeline_selection(arena, sequence);
        match what {
            "copy" | "cut" => {
                let frames = match range::copy(arena, picture, &selection) {
                    Ok(frames) => frames,
                    Err(reason) => {
                        cx.fail(reason);
                        return;
                    }
                };
                if what == "copy"
                    || Self::apply_frame_range(cx, picture, &selection, Operation::Cut)
                {
                    self.anim_ui.clipboard = frames;
                }
            }
            "delete" => {
                Self::apply_frame_range(cx, picture, &selection, Operation::Delete);
            }
            "paste" | "paste_copies" => {
                let at = self.doc().map_or(selection.start, |doc| doc.frame);
                let op = if what == "paste_copies" {
                    Operation::PasteCopies(at, &self.anim_ui.clipboard)
                } else {
                    Operation::Paste(at, &self.anim_ui.clipboard)
                };
                if Self::apply_frame_range(cx, picture, &selection, op)
                    && let Some(&track) = selection.tracks.first()
                {
                    if what == "paste_copies" {
                        self.clear_cel_lock();
                    }
                    self.pick_timing(&cx.world.arena, track, at, false);
                }
            }
            "repeat" => {
                if let Err(reason) = range::can_repeat(arena, picture, &selection) {
                    cx.fail(reason);
                    return;
                }
                let length = anim::length(arena, picture);
                let mut cycle = range::Cycle {
                    copies: 1,
                    ping_pong: false,
                };
                if length.saturating_add(selection.span()) > 100_000 {
                    cycle.ping_pong = true;
                }
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Repeat(RepeatForm {
                    picture,
                    selection,
                    length,
                    cycle,
                    revision: arena
                        .get_by_id(picture)
                        .map_or(0, sue_core::Entity::revision),
                }))));
            }
            _ => {}
        }
    }

    pub(crate) fn repeat_frames(&mut self, cx: &mut AppletContext<'_>, form: &RepeatForm) {
        if self.picture() != Some(form.picture)
            || !cx
                .world
                .arena
                .get_by_id(form.picture)
                .is_ok_and(|entity| entity.revision() == form.revision)
        {
            cx.fail(tr!("timeline-select-frames"));
            return;
        }
        if Self::apply_frame_range(
            cx,
            form.picture,
            &form.selection,
            Operation::Repeat(form.cycle),
        ) {
            let start = form.selection.end;
            self.anim_ui.selection_picture = Some(form.picture);
            self.anim_ui.selection = Some(Selection {
                tracks: form.selection.tracks.clone(),
                start,
                end: start + form.cycle.extra(form.selection.span()),
            });
            self.go_to_frame(&cx.world.arena, i64::from(start));
        }
    }

    /// Split Clip, Merge Clips, Set as First and Last Displayed Frame
    /// (`what`) on the current track at the frame shown (Merge: over the
    /// frames picked).
    pub(crate) fn timeline_clip(&mut self, cx: &mut AppletContext<'_>, what: &str) {
        let Some((picture, sequence, length)) = self.current_timeline(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        if !self.clip_editable(&cx.world.arena, what) {
            return cx.fail(tr!("timeline-locked-rows"));
        }
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let (changed, label) = match what {
            "split" => (
                editing::split_clip(sequence, track, frame, length),
                tr!("split-clip"),
            ),
            "merge" => {
                let selection = self.timeline_selection(&cx.world.arena, sequence);
                (
                    editing::merge_clips(
                        sequence,
                        track,
                        selection.start,
                        selection.end,
                        length,
                        picture,
                    ),
                    tr!("merge-clips"),
                )
            }
            "first" => (
                editing::set_first_displayed(sequence, track, frame, length, picture),
                tr!("set-as-first-displayed-frame"),
            ),
            _ => (
                editing::set_last_displayed(sequence, track, frame, length, picture),
                tr!("set-as-last-displayed-frame"),
            ),
        };
        match changed {
            Some(changed) => {
                Self::apply(cx, anim::set(picture, changed, &label));
            }
            None => cx.notify(tr!("nothing-to-change-here")),
        }
    }

    /// A track label (`kind`: `inbetween`, `inbetween-done`,
    /// `reverse-sheet`, or `none` to take it away) on the current track at
    /// the frame shown.
    pub(crate) fn timeline_track_label(&mut self, cx: &mut AppletContext<'_>, kind: &str) {
        let Some((picture, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let label = TrackLabel::from_name(kind);
        let mut changed = editing::with_track_label(&sequence, track, frame, label);
        // No Track Label takes a named one there away too.
        if label.is_none() {
            changed = editing::with_track_note(&changed, track, frame, None);
        }
        if changed != sequence {
            Self::apply(cx, anim::set(picture, changed, &tr!("track-label")));
        }
    }

    /// Opens a named track label at the frame shown on the current track
    /// (Create Track Label): its name and its range.
    pub(crate) fn ask_track_note(&mut self, cx: &mut AppletContext<'_>) {
        let Some((_, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let note = sequence.tracks.get(track).and_then(|row| {
            editing::track_notes(row)
                .into_iter()
                .find(|note| note.frame == frame)
        });
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::TrackNote(
            TrackNoteForm {
                track,
                frame,
                name: note
                    .as_ref()
                    .map(|note| note.name.clone())
                    .unwrap_or_default(),
                range: note.as_ref().is_some_and(|note| note.range > 1),
                frames: note.map_or(1, |note| note.range),
            },
        ))));
    }

    /// Keeps a named track label; an empty name takes it away.
    pub(crate) fn track_note_ok(&mut self, cx: &mut AppletContext<'_>, form: &TrackNoteForm) {
        let Some((picture, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let range = if form.range { form.frames.max(1) } else { 1 };
        let changed =
            editing::with_track_note(&sequence, form.track, form.frame, Some((&form.name, range)));
        if changed != sequence {
            Self::apply(cx, anim::set(picture, changed, &tr!("track-label")));
        }
    }

    /// Asks which cels the picked animation folder's track shows from the
    /// frame shown on, and how (Assign Multiple Cels).
    pub(crate) fn ask_assign_many(&mut self, cx: &mut AppletContext<'_>) {
        let Some((picture, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let arena = &cx.world.arena;
        let Some(folder) = sequence.tracks.get(track).and_then(anim::track_folder) else {
            cx.fail(tr!("pick-animation-folder-track"));
            return;
        };
        let name_of = |id: sue_core::EntityId| {
            arena
                .get_by_id(id)
                .map(|entity| entity.name().to_owned())
                .unwrap_or_default()
        };
        let known: Vec<String> = anim::cels(arena, picture, folder)
            .into_iter()
            .map(name_of)
            .collect();
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::AssignMany(
            AssignManyForm {
                track,
                folder: name_of(folder),
                cels: known.join(", "),
                known,
                start: frame,
                each: 1,
                times: 1,
            },
        ))));
    }

    /// Shows the cels Assign Multiple Cels named, one after another, as
    /// one step; names with no cel yet are kept for Create All Supported
    /// Cels.
    pub(crate) fn assign_many_ok(&mut self, cx: &mut AppletContext<'_>, form: &AssignManyForm) {
        let Some((picture, sequence, length)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let arena = &cx.world.arena;
        let Some(folder) = sequence.tracks.get(form.track).and_then(anim::track_folder) else {
            return;
        };
        let cels: Vec<(String, sue_core::EntityId)> = anim::cels(arena, picture, folder)
            .into_iter()
            .filter_map(|cel| Some((arena.get_by_id(cel).ok()?.name().to_owned(), cel)))
            .collect();
        let names: Vec<String> = cels.iter().map(|(name, _)| name.clone()).collect();
        let picks: Vec<editing::CelPick> = editing::cel_list(&form.cels, &names)
            .into_iter()
            .map(|name| match cels.iter().find(|(known, _)| *known == name) {
                Some((_, cel)) => editing::CelPick::Cel(*cel),
                None => editing::CelPick::Wanted(name),
            })
            .collect();
        let changed = editing::assign_many(
            &sequence,
            form.track,
            (form.start, form.each, form.times),
            &picks,
            picture,
            length,
        );
        if changed == sequence {
            return;
        }
        let wanted = editing::wanted_cels(&changed.tracks[form.track], changed.rate)
            .into_iter()
            .map(|(_, name)| name)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        Self::apply(
            cx,
            anim::set(picture, changed, &tr!("assign-multiple-cels")),
        );
        if wanted > 0 {
            cx.notify(tr!("cels-wanted-count", count = wanted));
        }
    }

    /// Makes every cel a frame names that has no layer yet (Create All
    /// Supported Cels), as one step.
    pub(crate) fn create_supported_cels(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        match anim::cels::create_supported_cels(&cx.world.arena, picture) {
            Ok(Some(edit)) => {
                Self::apply(cx, edit);
            }
            Ok(None) => cx.notify(tr!("no-cels-to-make")),
            Err(error) => cx.fail(error),
        }
    }

    /// Opens a timeline label's name at the frame shown.
    pub(crate) fn ask_label(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let name = anim::setup::labels(&cx.world.arena, picture)
            .into_iter()
            .find(|label| label.frame == frame)
            .map(|label| label.name)
            .unwrap_or_default();
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Label(LabelForm {
            frame,
            name,
        }))));
    }

    /// Insert Frame asks how many frames, on which tracks and how.
    pub(crate) fn ask_insert_frames(&mut self, cx: &mut AppletContext<'_>) {
        if self.timeline_here(&cx.world.arena).is_none() {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        }
        let frame = self.doc().map_or(0, |doc| doc.frame);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Insert(InsertForm {
            frame,
            count: 1,
            selected_only: false,
            split: false,
            preview: true,
        }))));
    }

    /// Inserts the frames `form` asks for, one undo step: the keys after
    /// its frame move on, on every track or the picked ones; with Split
    /// Clip the new frames are blank and the cel showing at the frame
    /// shows again after them.
    pub(crate) fn insert_frames(&mut self, cx: &mut AppletContext<'_>, form: &InsertForm) {
        let (picture, out, new_length) = match self.inserted(&cx.world.arena, form) {
            Ok(change) => change,
            Err(error) => return cx.fail(error),
        };
        let edit = Edit::new(tr!("insert-frame"))
            .then(sue_core::txn::SetExtension::set(picture, out))
            .then(SetProperty::new(
                picture,
                anim::LENGTH,
                i64::from(new_length),
            ));
        Self::apply(cx, edit);
    }

    /// The timeline as Insert Frame with `form` leaves it: its picture,
    /// the new timeline and its length (what the dialog's Preview shows).
    pub(crate) fn inserted(
        &self,
        arena: &sue_core::Arena,
        form: &InsertForm,
    ) -> Result<(EntityId, Sequence, u32), String> {
        let (picture, sequence, length) = self
            .timeline_here(arena)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
        let count = form.count.max(1);
        let new_length = length.saturating_add(count);
        let picked = form
            .selected_only
            .then(|| self.timeline_selection(arena, &sequence).tracks);
        let mut out = editing::try_shift_tracks(
            &sequence,
            form.frame,
            i64::from(count),
            new_length,
            picked.as_deref(),
        )?;
        if form.split {
            let tracks: Vec<usize> = picked.clone().unwrap_or_else(|| anim::folders(&sequence));
            for track in tracks {
                let Some(row) = sequence
                    .tracks
                    .get(track)
                    .filter(|row| row.kind == anim::CELS)
                else {
                    continue;
                };
                let Some(cel) = anim::cel_at(row, sequence.rate, form.frame) else {
                    continue;
                };
                let after = form.frame + 1;
                let next_key = anim::keys(&out.tracks[track], out.rate)
                    .into_iter()
                    .any(|(at, _)| at == after + count);
                out = anim::assign(&out, track, after, None, picture, new_length);
                if !next_key && after + count < new_length {
                    out = anim::assign(&out, track, after + count, Some(cel), picture, new_length);
                }
            }
        }
        Ok((picture, out, new_length))
    }

    /// The timeline the palette shows: the one there, or while the Insert
    /// Frame dialog previews, the one it would leave.
    pub(crate) fn timeline_shown<'a>(
        &self,
        arena: &'a sue_core::Arena,
    ) -> Option<(EntityId, std::borrow::Cow<'a, Sequence>, u32, bool)> {
        if let Some(crate::dialogs::Dialog::Anim(dialog)) = &self.dialog
            && let crate::dialogs::AnimDialog::Insert(form) = dialog.as_ref()
            && form.preview
            && let Ok((picture, sequence, length)) = self.inserted(arena, form)
        {
            return Some((picture, std::borrow::Cow::Owned(sequence), length, true));
        }
        self.current_timeline(arena)
            .map(|(picture, sequence, length)| {
                (picture, std::borrow::Cow::Borrowed(sequence), length, false)
            })
    }

    /// The frames Insert Frame's Preview adds: the first, and how many.
    pub(crate) fn insert_preview(&self) -> Option<(u32, u32)> {
        match &self.dialog {
            Some(crate::dialogs::Dialog::Anim(dialog)) => match dialog.as_ref() {
                crate::dialogs::AnimDialog::Insert(form) if form.preview => {
                    Some((form.frame + 1, form.count.max(1)))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Keeps a timeline label's name; an empty one takes it away.
    pub(crate) fn label_ok(&mut self, cx: &mut AppletContext<'_>, form: &LabelForm) {
        let Some(picture) = self.picture() else {
            return;
        };
        let name = form.name.trim();
        if let Some(edit) = anim::setup::set_label(
            &cx.world.arena,
            picture,
            form.frame,
            (!name.is_empty()).then_some(name),
        ) {
            Self::apply(cx, edit);
        }
    }

    /// The playback range starts (`start`) or ends here, or covers every
    /// frame again (`clear`).
    pub(crate) fn timeline_play_range(&mut self, cx: &mut AppletContext<'_>, what: &str) {
        let Some(picture) = self.picture() else {
            return;
        };
        let Some((_, _, length)) = self.current_timeline(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let mut settings = anim::setup::Settings::of(&cx.world.arena, picture);
        let (start, end) = settings.range(length);
        match what {
            "start" => {
                settings.start = frame;
                settings.end = (end.max(frame) < length - 1).then_some(end.max(frame));
            }
            "end" => {
                settings.start = start.min(frame);
                settings.end = (frame < length - 1).then_some(frame);
            }
            _ => {
                settings.start = 0;
                settings.end = None;
            }
        }
        if settings != anim::setup::Settings::of(&cx.world.arena, picture) {
            Self::apply(cx, settings.apply(picture));
        }
    }

    /// Moves a playback marker by a drag: the start (`true`) or the end to
    /// `frame`.
    pub(crate) fn drag_play_marker(&mut self, cx: &mut AppletContext<'_>, start: bool, frame: u32) {
        let Some((picture, _, length)) = self.current_timeline(&cx.world.arena) else {
            return;
        };
        let mut settings = anim::setup::Settings::of(&cx.world.arena, picture);
        let (first, last) = settings.range(length);
        let frame = frame.min(length.saturating_sub(1));
        if start {
            settings.start = frame.min(last);
        } else {
            let end = frame.max(first);
            settings.end = (end < length - 1).then_some(end);
        }
        let now = anim::setup::Settings::of(&cx.world.arena, picture);
        if settings != now {
            // Shown at once while the drag goes on; kept as one step when it
            // ends (end_play_marker).
            let mut edit = settings.apply(picture);
            if sue_core::ReversibleTransaction::apply(&mut edit, &mut cx.world.arena).is_ok() {
                self.anim_ui.marker_live.push(edit);
            }
        }
    }

    /// Keeps where a playback marker was dragged to as one undo step.
    pub(crate) fn end_play_marker(&mut self, cx: &mut AppletContext<'_>) {
        let live = std::mem::take(&mut self.anim_ui.marker_live);
        let Some(picture) = self.picture().filter(|_| !live.is_empty()) else {
            return;
        };
        let to = anim::setup::Settings::of(&cx.world.arena, picture);
        for mut edit in live.into_iter().rev() {
            let _ = sue_core::ReversibleTransaction::revert(&mut edit, &mut cx.world.arena);
        }
        if to != anim::setup::Settings::of(&cx.world.arena, picture) {
            Self::apply(cx, to.apply(picture));
        }
    }

    /// New Timeline (a dialog) or Change Settings (`new` false).
    pub(crate) fn ask_timeline_form(&mut self, cx: &mut AppletContext<'_>, new: bool) {
        let Some(picture) = self.picture() else {
            return;
        };
        let form = if new {
            Some(TimelineForm::new_timeline(&cx.world.arena, picture))
        } else {
            TimelineForm::of(&cx.world.arena, picture)
        };
        match form {
            Some(form) => {
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Timeline(form))));
            }
            None => cx.fail(tr!("make-timeline-first-animation-timeline-new")),
        }
    }

    /// Check command and dialog submissions before creating a picture or
    /// applying timeline metadata. The fields use the same limits.
    pub(crate) fn check_timeline_length(cx: &mut AppletContext<'_>, length: u32) -> bool {
        if (1..=anim::MAX_TIMELINE_FRAMES).contains(&length) {
            return true;
        }
        cx.fail(tr!(
            "timeline-length-range",
            limit = anim::MAX_TIMELINE_FRAMES
        ));
        false
    }

    /// Keeps New Timeline or Change Settings, as one undo step. A new
    /// timeline gives every layer a track and makes no folder; one there
    /// already stays one pick away in the timeline list.
    pub(crate) fn timeline_form_ok(&mut self, cx: &mut AppletContext<'_>, form: &TimelineForm) {
        let Some(picture) = self.picture() else {
            return;
        };
        if !Self::check_timeline_length(cx, form.length) {
            return;
        }
        let settings = form.settings();
        let edit = if form.new {
            anim::setup::create_timeline_at_rate(
                &cx.world.arena,
                picture,
                form.rate,
                form.length,
                &settings,
            )
        } else {
            if form.length < anim::length(&cx.world.arena, picture)
                && let Some(sequence) = anim::timeline(&cx.world.arena, picture)
                && let Err(error) = anim::xdts::check_duration(sequence, form.length)
            {
                return cx.fail(error);
            }
            let mut edit = Edit::new(tr!("change-settings")).then(settings.apply(picture));
            if let Some(retimed) =
                anim::edit_timeline_at_rate(&cx.world.arena, picture, form.rate, form.length)
            {
                edit = edit.then(retimed);
            }
            edit
        };
        if Self::apply(cx, edit) {
            if form.new {
                self.show_timeline();
                self.anim_ui.selection = None;
                self.anim_ui.clips.choose(picture, None);
                if let Some(doc) = self.doc_mut() {
                    doc.track = 0;
                    doc.frame = 0;
                }
            }
            self.go_to_frame(&cx.world.arena, 0);
        }
    }

    /// Keys the current layer at the frame shown: its pose there, with the selected interpolation.
    /// Keyframes are switched on for it first when they were off.
    pub(crate) fn key_layer_here(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(strip) = self.mixer_strip(&cx.world.arena) {
            self.key_strip_here(cx, strip);
            return;
        }
        let (Some(picture), Some(layer)) =
            (self.picture(), self.writable_key_layer(&cx.world.arena))
        else {
            return;
        };
        let Some((_, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        // The 2D camera picked: its key, of the camera as it stands.
        if crate::camera::is_camera(&cx.world.arena, layer) {
            let camera = self.camera_now(&cx.world.arena, layer);
            let (_, time) = self.frame_time(&cx.world.arena);
            Self::apply(
                cx,
                crate::camera::key_new(
                    &cx.world.arena,
                    layer,
                    time,
                    camera,
                    self.creation_ease(&cx.world.arena),
                ),
            );
            self.discard_camera_edit();
            return;
        }
        let arena = &cx.world.arena;
        let size = arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size)
            .unwrap_or([0, 0]);
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let time = Time::from_frames(i64::from(frame), sequence.rate);
        let pose = anim::motion::pose(arena, layer, time, size)
            .unwrap_or_else(|| anim::motion::Pose::still(size));
        let key = anim::motion::key_pose(arena, layer, time, &pose, self.creation_ease(arena));
        if !key.is_empty() {
            let edit = anim::setup::with_layer_track(arena, picture, layer, key);
            Self::apply(cx, edit);
        }
    }

    /// How the current layer's key at the frame shown moves on.
    pub(crate) fn ease_here(&mut self, cx: &mut AppletContext<'_>, ease: &str) {
        let (Some(layer), Some(ease)) = (
            self.writable_key_layer(&cx.world.arena),
            Ease::from_name(ease),
        ) else {
            return;
        };
        let Some((_, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let time = Time::from_frames(i64::from(frame), sequence.rate);
        let edit = if crate::camera::is_camera(&cx.world.arena, layer) {
            crate::camera::set_ease(&cx.world.arena, layer, time, ease)
        } else {
            anim::motion::set_ease(&cx.world.arena, layer, &[time], ease)
        };
        match edit {
            Some(edit) => {
                Self::apply(cx, edit);
            }
            None => cx.notify(tr!("no-keyframe-on-this-frame")),
        }
    }

    /// Takes the current layer's key (or the 2D camera's) at the frame
    /// shown away.
    pub(crate) fn delete_key_here(&mut self, cx: &mut AppletContext<'_>) {
        let Some(layer) = self.writable_key_layer(&cx.world.arena) else {
            return;
        };
        let Some((_, sequence, _)) = self.timeline_here(&cx.world.arena) else {
            return;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let time = Time::from_frames(i64::from(frame), sequence.rate);
        let arena = &cx.world.arena;
        let edit = if crate::camera::is_camera(arena, layer) {
            crate::camera::delete_key(arena, layer, time)
        } else {
            anim::motion::delete_key(arena, layer, time, None)
        };
        match edit {
            Some(edit) => {
                Self::apply(cx, edit);
                self.discard_camera_edit();
            }
            None => cx.notify(tr!("no-keyframe-on-this-frame")),
        }
    }

    /// Switches keyframes on or off for the current layer.
    pub(crate) fn toggle_keyframes(&mut self, cx: &mut AppletContext<'_>) {
        let Some(layer) = self.writable_key_layer(&cx.world.arena) else {
            return;
        };
        let on = cx
            .world
            .arena
            .get_by_id(layer)
            .is_ok_and(anim::motion::keyframes_on);
        Self::apply(cx, anim::motion::enable_keyframes(layer, !on));
    }
}
