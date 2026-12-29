//! The Animation menu's commands, and those of the timeline, the cels
//! and the light table palettes: one registry entry each, with its own
//! run and its own state.
//!
//! The studio runs these before the registry (`run` in `mod.rs` and the
//! Timeline palette's buttons call [`SuePaint::anim_command`]), so the
//! entries are found by name here as well as through the registry.

use sue_core::txn::{Relate, SetProperty};
use sue_core::{Arena, EntityId, Time};
use sue_model::Sequence;
use sue_wm::{AppletContext, Call, Command, Facts, FilePick, Flags, ItemState, ShellRequest};

use super::{doc_open, flag};
use crate::anim;
use crate::anim::audio::clips::Op;
use crate::panels::cels::Table;
use crate::panels::timeline::Edit;
use crate::panels::tool_property::world::CelAction;
use crate::studio::{Doc, SuePaint};
use crate::three::world;

/// Where an Animation command acts: the open picture, its timeline with
/// its length (when it has one), and the frame and track shown.
struct Here {
    picture: EntityId,
    timeline: Option<(Sequence, u32)>,
    frame: u32,
    track: usize,
}

impl SuePaint {
    /// Where an Animation command acts now; `None` with no canvas open,
    /// when no Animation command does anything.
    fn here(&self, arena: &Arena) -> Option<Here> {
        let picture = self.picture()?;
        let timeline = self
            .timeline_here(arena)
            .map(|(_, sequence, length)| (sequence, length));
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        Some(Here {
            picture,
            timeline,
            frame,
            track,
        })
    }

    /// Runs an Animation command by its name; `false` if `command` is not
    /// one.
    pub(crate) fn anim_command(&mut self, command: &str, cx: &mut AppletContext<'_>) -> bool {
        if let Some(entry) = COMMANDS.iter().find(|entry| entry.name == command) {
            (entry.run)(
                self,
                cx,
                Call {
                    name: command,
                    arg: "",
                },
            );
            return true;
        }
        // A family (`anim.thumbnails.small`): the entry whose prefix it
        // starts with, the rest its argument.
        if let Some((entry, arg)) = COMMANDS.iter().find_map(|entry| {
            command
                .strip_prefix(entry.name)
                .filter(|arg| entry.flags.has(Flags::FAMILY) && !arg.is_empty())
                .map(|arg| (entry, arg))
        }) {
            (entry.run)(self, cx, Call { name: command, arg });
            return true;
        }
        false
    }
}

// ----- Run: the timeline ----------------------------------------------------

/// New Timeline: a dialog for its name, frame rate, length and the rest
/// (Clip Studio Paint's New timeline). It makes no folder: every layer
/// gets a track. A canvas with a timeline keeps it one pick away.
fn timeline_new(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_timeline_form(cx, true);
}

/// Edit Timeline: its frame rate and length, in a dialog.
fn timeline_edit(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    if let Some((sequence, length)) = &here.timeline {
        paint.dialog = Some(crate::dialogs::Dialog::Timeline(sequence.rate, *length));
    } else {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
    }
}

/// The exposure sheet, in a dialog.
fn exposure_sheet(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    if here.timeline.is_some() {
        paint.dialog = Some(crate::dialogs::Dialog::Exposure);
    } else {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
    }
}

fn storyboard(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.storyboard_command(cx, call.name);
}

fn pins(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.open_pins(cx);
}

fn graph(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint
        .picture()
        .and_then(|picture| anim::timeline(&cx.world.arena, picture))
        .is_none()
    {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
        return;
    }
    let palette = crate::dock::Palette::Timeline;
    let open = !paint.anim_ui.graph.open || !paint.palette_showing(palette);
    paint.end_play_marker(cx);
    paint.anim_ui.marker = None;
    paint.anim_ui.press = None;
    paint.anim_ui.graph.set_open(open);
    if open {
        paint.show_palette(palette);
    }
}

fn graph_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let enabled = paint
        .picture()
        .and_then(|picture| anim::timeline(facts.arena, picture))
        .is_some();
    ItemState {
        enabled,
        checked: Some(
            enabled
                && paint.anim_ui.graph.open
                && paint.palette_showing(crate::dock::Palette::Timeline),
        ),
    }
}

/// Enable Timeline: switches the timeline on and off.
fn timeline_enable(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.timeline_on = !paint.timeline_on;
        if !paint.timeline_on {
            paint.light_tool = false;
        }
        // A still shows the first exposure. Keep the timeline playhead
        // parked so enabling it again returns to the same drawing.
        let arena = &cx.world.arena;
        if let Some(folder) = paint.key_target_layer(arena)
            && anim::is_animation_folder(arena, folder)
            && crate::three::world::owner(arena, folder).is_some()
            && let Some(doc) = paint.doc()
        {
            paint.go_to_frame(arena, i64::from(doc.frame));
        }
    }
}

// ----- Run: new animation layers ---------------------------------------------

/// New Animation Folder: a layer folder holding its cels, with its
/// timeline track, right above the current layer (Clip Studio Paint's
/// New Animation Folder).
fn layer_folder(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let opened = here.timeline.is_none();
    let (edit, folder, track) = anim::add_folder(&cx.world.arena, here.picture, paint.layer());
    if SuePaint::apply(cx, edit) {
        if opened {
            paint.panels.timeline = true;
        }
        if let Some(doc) = paint.doc_mut() {
            doc.track = track;
            doc.layer = Some(folder);
        }
    }
}

/// Choose the camera name and, for the first camera, the output frame.
fn layer_camera(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_camera_folder(&cx.world.arena);
}

// ----- Run: cels and keys ----------------------------------------------------

/// New Animation Cel: into the animation folder picked (or the one the
/// picked cel is in, or the timeline's current one), as its top cel; with
/// no folder, into a new one.
fn cel_new(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if let Some((camera, folder)) = paint.world_cel_target(&cx.world.arena) {
        paint.world_cel_action(cx, camera, folder, CelAction::New);
        return;
    }
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let folder = here
        .timeline
        .as_ref()
        .and_then(|(sequence, _)| paint.cel_target(&cx.world.arena, sequence, here.track));
    let folder = match folder {
        Some(folder) => folder,
        None => {
            let opened = here.timeline.is_none();
            let (edit, folder, _) = anim::add_folder(&cx.world.arena, here.picture, paint.layer());
            if !SuePaint::apply(cx, edit) {
                return;
            }
            if opened {
                paint.panels.timeline = true;
            }
            folder
        }
    };
    match anim::cels::new_cel_with_frame(&cx.world.arena, here.picture, folder, here.frame) {
        Ok((edit, cel, frame)) => {
            if SuePaint::apply(cx, edit) {
                // A continued pose looks identical until the artist moves it.
                if crate::three::is_3d(&cx.world.arena, cel) {
                    paint.clean.insert(here.picture, u64::MAX);
                }
                let track = anim::timeline(&cx.world.arena, here.picture)
                    .and_then(|sequence| anim::track_of(sequence, folder));
                // The old range must not keep targeting a different cel.
                paint.anim_ui.selection = None;
                if let Some(doc) = paint.doc_mut() {
                    doc.playing = None;
                    doc.cel_lock = None;
                    doc.show_lock = false;
                    doc.layer = Some(cel);
                    doc.frame = frame;
                    doc.track = track.unwrap_or(doc.track);
                    doc.picked.clear();
                    doc.mask_edit = false;
                }
            }
        }
        Err(error) => cx.fail(error),
    }
}

/// Resolve the inspector, the selected drawing (even inside a folder
/// cel), or the current row. A copy must never guess another folder.
fn drawing_target(paint: &SuePaint, arena: &Arena) -> Option<(EntityId, usize, u32)> {
    let doc = paint.doc()?;
    let sequence = anim::timeline(arena, doc.picture)?;
    let track = if let Some((_, folder)) = paint.world_cel_target(arena) {
        anim::track_of(sequence, folder)?
    } else if paint.layer().is_some_and(|id| world::is_world(arena, id)) {
        return None;
    } else {
        paint
            .layer()
            .and_then(|id| anim::track_for_layer(arena, sequence, id))
            .unwrap_or(doc.track)
    };
    let row = sequence
        .tracks
        .get(track)
        .filter(|row| row.kind == anim::CELS)?;
    let folder = anim::track_folder(row)?;
    let frame = if world::owner(arena, folder).is_some() {
        paint.world_frame()
    } else {
        doc.frame
    };
    Some((folder, track, frame))
}

fn current_drawing<'a>(paint: &SuePaint, arena: &'a Arena) -> Option<&'a sue_core::Entity> {
    let (_, track, frame) = drawing_target(paint, arena)?;
    anim::cels::drawing::target(arena, paint.picture()?, track, frame)
}

fn role_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    use anim::cels::drawing::Role;
    let Some(cel) = current_drawing(paint, facts.arena) else {
        return ItemState::off();
    };
    let name = call.name.trim_start_matches("anim.drawing.");
    let role = Role::of(cel);
    if name == "clear" {
        super::when(role.is_some())
    } else {
        flag(role == Role::parse(name))
    }
}

fn mark_drawing(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    use anim::cels::drawing::{self, Role};
    let arena = &cx.world.arena;
    let Some((_, track, frame)) = drawing_target(paint, arena) else {
        return;
    };
    let Some(picture) = paint.picture() else {
        return;
    };
    let name = call.name.trim_start_matches("anim.drawing.");
    let role = Role::parse(name);
    if (role.is_some() || name == "clear")
        && let Some(edit) = drawing::mark(arena, picture, track, frame, role)
        && SuePaint::apply(cx, edit)
    {
        paint.clean.insert(picture, u64::MAX);
    }
}

fn key_drawing_near(paint: &SuePaint, arena: &Arena, name: &str) -> Option<(usize, u32)> {
    let (_, track, frame) = drawing_target(paint, arena)?;
    let sequence = anim::timeline(arena, paint.picture()?)?;
    Some((
        track,
        anim::cels::drawing::jump(arena, sequence, track, frame, name == "anim.drawing.prev")?,
    ))
}

fn key_drawing_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    super::when(key_drawing_near(paint, facts.arena, call.name).is_some())
}

fn go_key_drawing(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some((track, frame)) = key_drawing_near(paint, &cx.world.arena, call.name) {
        paint.clear_cel_lock();
        paint.cel_peek = None;
        paint.timeline_on = true;
        paint.timeline_action(cx, crate::panels::timeline::Action::Go { track, frame });
    }
}

fn can_duplicate(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let arena = facts.arena;
    let Some((folder, track, frame)) = drawing_target(paint, arena) else {
        return ItemState::off();
    };
    let Some(sequence) = paint.picture().and_then(|pic| anim::timeline(arena, pic)) else {
        return ItemState::off();
    };
    let row = &sequence.tracks[track];
    super::when(
        anim::editing::range::editable(arena, row)
            && anim::cel_at(row, sequence.rate, frame).and_then(|id| anim::cel_folder(arena, id))
                == Some(folder),
    )
}

fn cel_duplicate(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.gesture.is_some() || paint.transform.is_some() || paint.warp.is_some() {
        return;
    }
    let arena = &cx.world.arena;
    let Some(picture) = paint.picture() else {
        return;
    };
    let Some((folder, track, frame)) = drawing_target(paint, arena) else {
        return cx.fail(tr!("duplicate-cel-no-drawing"));
    };
    if let Some(camera) = world::owner(arena, folder) {
        return paint.world_cel_action(cx, camera, folder, CelAction::Duplicate);
    }
    let (edit, _, frame) = match anim::cels::duplicate_cel(arena, picture, folder, frame) {
        Ok(copy) => copy,
        Err(error) => return cx.fail(error),
    };
    if SuePaint::apply(cx, edit) {
        // The image can look identical despite the new layer and key.
        paint.clean.insert(picture, u64::MAX);
        paint.timeline_on = true;
        paint.clear_cel_lock();
        paint.cel_peek = None;
        paint.anim_ui.selection = None;
        paint.anim_ui.press = None;
        paint.anim_ui.graph.set_open(false);
        if let Some(doc) = paint.doc_mut() {
            doc.playing = None;
            doc.picked.clear();
            doc.mask_edit = false;
        }
        // Use the same layer selection as a timeline click. A folder
        // copy opens on a drawing inside it, ready for the next stroke.
        paint.timeline_action(cx, crate::panels::timeline::Action::Go { track, frame });
    }
}

/// A valid exposure row at the current frame. Read the live document for
/// both menu queries and direct commands, without cloning the timeline.
fn cel_slot<'a>(paint: &'a SuePaint, arena: &'a Arena) -> Option<(&'a Doc, &'a Sequence)> {
    let doc = paint.doc()?;
    let sequence = anim::timeline(arena, doc.picture)?;
    (sequence.tracks.get(doc.track)?.kind == anim::CELS
        && doc.frame < anim::length(arena, doc.picture))
    .then_some((doc, sequence))
}

/// A folder cannot be placed in itself or any of its descendants.
fn may_place(arena: &Arena, seq: &Sequence, track: usize, layer: EntityId) -> bool {
    anim::track_folder(&seq.tracks[track]).is_none_or(|folder| {
        folder != layer && !crate::doc::folders_around(arena, folder).contains(&layer)
    })
}

fn cel_choice_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let arena = facts.arena;
    let Some((doc, sequence)) = cel_slot(paint, arena) else {
        return ItemState::off();
    };
    let (track, frame) = (doc.track, doc.frame);
    if call.name == "anim.cel.show.blank" {
        return super::when(paint.timing_editable(arena, track, frame..frame + 1));
    }
    let layer = match call.name {
        "anim.cel.assign" | "anim.key.add" => doc.layer,
        _ => call.arg.parse::<EntityId>().ok(),
    };
    let Some(layer) = layer else {
        return ItemState::off();
    };
    let compatible = if call.name.starts_with("anim.cel.place.") {
        may_place(arena, sequence, track, layer)
    } else {
        anim::may_show(arena, sequence, track, layer)
    };
    super::when(compatible && paint.cel_placement_editable(arena, track, frame, layer))
}

/// Assign Animation Cel and Add Keyframe: the current track shows the
/// current layer from the current frame on.
fn cel_assign(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let arena = &cx.world.arena;
    let (Some((doc, sequence)), Some(layer)) = (cel_slot(paint, arena), paint.layer()) else {
        return cx.fail(tr!("make-timeline-pick-layer-first"));
    };
    if !anim::may_show(arena, sequence, doc.track, layer) {
        return cx.notify(tr!("only-cels-of-this-animation-folder"));
    }
    if !paint.cel_placement_editable(arena, doc.track, doc.frame, layer) {
        return cx.fail(tr!("timeline-locked-rows"));
    }
    let picture = doc.picture;
    let sequence = anim::assign(
        sequence,
        doc.track,
        doc.frame,
        Some(layer),
        picture,
        anim::length(arena, picture),
    );
    // The undo step reads as the menu item that made it.
    let label = if call.name == "anim.key.add" {
        tr!("add-keyframe")
    } else {
        tr!("assign-animation-cel")
    };
    SuePaint::apply(cx, anim::set(picture, sequence, &label));
}

/// Deleting a key extends the preceding hold. A planned cel and an
/// explicit blank both have a key even though neither exposes a layer.
fn key_to_delete<'a>(
    paint: &'a SuePaint,
    arena: &'a Arena,
) -> Option<(&'a Doc, &'a Sequence, bool)> {
    let (doc, sequence) = cel_slot(paint, arena)?;
    let at = Time::from_frames(i64::from(doc.frame), sequence.rate);
    sequence.tracks[doc.track]
        .clips()
        .binary_search_by_key(&at, |clip| clip.start)
        .ok()?;
    let touched = doc.frame.saturating_sub(1)..doc.frame + 1;
    Some((
        doc,
        sequence,
        paint.timing_editable(arena, doc.track, touched),
    ))
}

fn key_delete_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    super::when(key_to_delete(paint, facts.arena).is_some_and(|(_, _, editable)| editable))
}

/// Remove a cel assignment. Without a key here the preceding hold simply
/// continues. A held drawing has no key to remove at the playhead.
fn key_delete(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some((doc, sequence, editable)) = key_to_delete(paint, &cx.world.arena) else {
        return;
    };
    if !editable {
        return cx.fail(tr!("timeline-locked-rows"));
    }
    let (picture, track, frame) = (doc.picture, doc.track, doc.frame);
    let length = anim::length(&cx.world.arena, picture);
    let changed = anim::unassign(sequence, track, frame, length);
    if SuePaint::apply(
        cx,
        anim::set(picture, changed, &tr!("delete-cel-assignment")),
    ) {
        paint.timeline_action(cx, crate::panels::timeline::Action::Go { track, frame });
    }
}

/// Insert Frame and Delete Frame: every track moves by one frame from the
/// current one, and the timeline grows or shrinks with it.
fn frame_insert_delete(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let Some((sequence, length)) = here.timeline else {
        return;
    };
    // Insert Frame asks how many first (panels/timeline/edit.rs).
    if call.name == "anim.frame.insert" {
        paint.ask_insert_frames(cx);
        return;
    }
    let (by, new_length) = (-1, length.saturating_sub(1).max(1));
    let sequence =
        match anim::editing::try_shift_tracks(&sequence, here.frame, by, new_length, None) {
            Ok(shifted) => shifted,
            Err(error) => return cx.fail(error),
        };
    let edit = Edit::new(if by > 0 {
        tr!("insert-frame")
    } else {
        tr!("delete-frame")
    })
    .then(sue_core::txn::SetExtension::set(here.picture, sequence))
    .then(SetProperty::new(
        here.picture,
        anim::LENGTH,
        i64::from(new_length),
    ));
    SuePaint::apply(cx, edit);
}

/// Select Previous Cel and Select Next Cel: to the current track's key
/// before or after the current frame.
fn cel_step(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    if let Some((sequence, _)) = &here.timeline
        && let Some(doc) = paint.doc()
        && let Some(track) = sequence.tracks.get(doc.track)
    {
        let keys = anim::keys(track, sequence.rate);
        let at = doc.frame;
        let to = if call.name == "anim.cel.prev" {
            keys.iter().rev().find(|(key, _)| *key < at)
        } else {
            keys.iter().find(|(key, _)| *key > at)
        };
        if let Some((frame, _)) = to {
            paint.clear_cel_lock();
            paint.go_to_frame(&cx.world.arena, i64::from(*frame));
        }
    }
}

/// Lock Current Animation Cel as Editing Target, and back.
fn cel_lock(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    paint.toggle_cel_lock(&cx.world.arena);
}

// ----- Run: the 2D camera ----------------------------------------------------

fn camera_edit_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    super::when(paint.writable_camera(facts.arena).is_some())
}

/// A camera key at the current frame, from the camera as it is shown.
fn camera_key(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if let Some(folder) = paint.writable_camera(&cx.world.arena) {
        let camera = paint.camera_now(&cx.world.arena, folder);
        let (_, time) = paint.frame_time(&cx.world.arena);
        let edit = crate::camera::key_new(
            &cx.world.arena,
            folder,
            time,
            camera,
            paint.creation_ease(&cx.world.arena),
        );
        SuePaint::apply(cx, edit);
    }
    paint.discard_camera_edit();
}

/// The camera key at the current frame goes.
fn camera_unkey(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if let Some(folder) = paint.writable_camera(&cx.world.arena) {
        let (_, time) = paint.frame_time(&cx.world.arena);
        if let Some(edit) = crate::camera::delete_key(&cx.world.arena, folder, time) {
            SuePaint::apply(cx, edit);
        }
    }
    paint.discard_camera_edit();
}

/// The camera value Tool Property set: keyed alone at its frame, as one
/// step, with the ease the camera's keys there have (Linear when none).
fn camera_value_set(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some((folder, frame, channel, value)) = paint.camera_value.take() else {
        return;
    };
    paint.camera_pending = None;
    let arena = &cx.world.arena;
    if paint.writable_camera(arena) != Some(folder)
        || paint.doc().is_none_or(|doc| doc.frame != frame)
    {
        return;
    }
    let (_, time) = paint.frame_time(arena);
    let ease =
        anim::motion::ease_at(arena, folder, time).unwrap_or_else(|| paint.creation_ease(arena));
    let edit = crate::camera::key_value(arena, folder, channel, time, value, ease);
    SuePaint::apply(cx, edit);
}

/// The key button of one camera value (the argument is its channel, one
/// of `camera::VALUES`): keys it alone at the frame shown as it stands,
/// or takes its key there away.
fn camera_value_key(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(channel) = crate::camera::VALUES
        .iter()
        .copied()
        .find(|channel| *channel == call.arg)
    else {
        return;
    };
    let Some(folder) = paint.writable_camera(&cx.world.arena) else {
        paint.discard_camera_edit();
        return;
    };
    let arena = &cx.world.arena;
    let (frame, time) = paint.frame_time(arena);
    let edit = if crate::camera::keyed(arena, folder, channel, time) {
        crate::camera::delete_value_key(arena, folder, channel, time)
    } else {
        let size = paint
            .picture()
            .and_then(|picture| arena.get_by_id(picture).ok())
            .and_then(sue_model::picture::size)
            .unwrap_or([0, 0]);
        let mut values = crate::camera::values(arena, folder, Some(time), size);
        // What is shown: a value being set, else a camera being moved.
        if let Some((pending, at, camera)) = paint.camera_pending
            && pending == folder
            && at == frame
        {
            let center = crate::camera::unswung_at(arena, folder, time, &camera);
            values[..4].copy_from_slice(&[
                f64::from(center[0]),
                f64::from(center[1]),
                f64::from(camera.scale),
                f64::from(camera.angle),
            ]);
        }
        if let Some((pending, at, was, value)) = paint.camera_value
            && pending == folder
            && at == frame
            && let Some(index) = crate::camera::VALUES.iter().position(|key| *key == was)
        {
            values[index] = value;
        }
        let index = crate::camera::VALUES
            .iter()
            .position(|key| *key == channel)
            .unwrap_or(0);
        let ease = anim::motion::ease_at(arena, folder, time)
            .unwrap_or_else(|| paint.creation_ease(arena));
        Some(crate::camera::key_value(
            arena,
            folder,
            channel,
            time,
            values[index],
            ease,
        ))
    };
    if let Some(edit) = edit {
        SuePaint::apply(cx, edit);
    }
    paint.discard_camera_edit();
}

// ----- Run: onion skin and playback ----------------------------------------

/// Enable Onion Skin, and back.
fn onion(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.onion = !paint.onion;
    }
}

/// Onion Skin Settings, in a dialog.
fn onion_settings(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if let Some(here) = paint.here(&cx.world.arena) {
        paint.dialog = Some(crate::dialogs::Dialog::Onion(anim::Onion::of(
            &cx.world.arena,
            here.picture,
        )));
    }
}

/// Play, and Stop while it plays.
fn play(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    paint.toggle_playback(cx);
}

/// Loop playback, and back.
fn looping(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.looping = !paint.looping;
    }
}

fn goto_frame(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_goto_frame(&cx.world.arena);
}

/// Go to Start, Go to End, Previous Frame and Next Frame.
fn go(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let to = match call.name {
        "anim.first" => 0,
        "anim.last" => -1,
        "anim.prev" => i64::from(here.frame) - 1,
        _ => i64::from(here.frame) + 1,
    };
    paint.go_to_frame(&cx.world.arena, to);
}

// ----- Run: the light table --------------------------------------------------

/// Enable Light Table, and back.
fn light_table(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.light_table = !paint.light_table;
        if !paint.light_table {
            paint.light_tool = false;
        }
    }
}

/// Register once, or show the existing entry with its color and opacity
/// intact. Repeatedly switching handles between neighbors adds no undo.
fn register_trace(
    paint: &mut SuePaint,
    cx: &mut AppletContext<'_>,
    cel: EntityId,
    layer: EntityId,
) -> bool {
    let arena = &cx.world.arena;
    let edit = if arena
        .relations()
        .get(cel, anim::LIGHT_TABLE, layer)
        .is_some()
    {
        let mut entry = anim::entry(arena, cel, anim::LIGHT_TABLE, layer);
        entry.shown = true;
        anim::set_entry(arena, cel, anim::LIGHT_TABLE, layer, entry)
    } else {
        let order = arena.relations().next_order(cel, anim::LIGHT_TABLE);
        Some(
            Edit::new(tr!("register-to-light-table"))
                .then(Relate::new(anim::light_link(cel, layer).ordered(order))),
        )
    };
    if edit.is_some_and(|edit| !SuePaint::apply(cx, edit)) {
        return false;
    }
    paint.light_table = true;
    paint.light_cel = true;
    paint.pick_light(Some((
        Table {
            from: cel,
            general: false,
        },
        layer,
    )));
    true
}

fn shift_on(paint: &mut SuePaint) {
    paint.timeline_on = true;
    paint.cel_peek = None;
    if let Some(doc) = paint.doc_mut() {
        doc.playing = None;
    }
    paint.light_table = true;
    paint.light_tool = true;
}

/// Bring a neighbor onto the editing cel's table without changing the
/// playhead, the picked drawing layer, its transform or its animation.
fn trace_neighbor(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let next = call.name == "anim.light_table.next";
    let Some((cel, layer)) = paint.trace_neighbor(&cx.world.arena, next) else {
        cx.notify(tr!("trace-no-neighbor"));
        return;
    };
    if register_trace(paint, cx, cel, layer) {
        shift_on(paint);
        cx.notify(tr!("trace-position-help"));
    }
}

fn trace_all(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if !paint.can_shift_all(&cx.world.arena) {
        cx.notify(tr!("light-table-nothing-to-move"));
        return;
    }
    paint.pick_light(None);
    shift_on(paint);
    cx.notify(tr!("trace-position-help"));
}

/// The picked layer goes on the light table of the cel being drawn.
fn light_register(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    let (Some(cel), Some(layer)) = (paint.editing_cel(&cx.world.arena), paint.layer()) else {
        cx.notify(tr!("go-frame-cel-give-light-table"));
        return;
    };
    if cel == layer {
        cx.notify(tr!("pick-layer-trace-layer-palette-then"));
    } else if anim::light_table(&cx.world.arena, cel).contains(&layer) {
        cx.notify(tr!("layer-cels-light-table-already"));
    } else {
        register_trace(paint, cx, cel, layer);
    }
}

/// The light table's layers in the reverse order.
fn light_reverse(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    if let Some(cel) = paint.editing_cel(&cx.world.arena)
        && anim::light_table(&cx.world.arena, cel).len() > 1
    {
        SuePaint::apply(cx, anim::reversed(&cx.world.arena, cel));
    }
}

/// The light table's color mode, and back.
fn light_color(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.light_color = !paint.light_color;
    }
}

/// Show the general light table, and back; showing it turns the light
/// table on.
fn light_general(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    paint.light_general = !paint.light_general;
    if paint.light_general {
        paint.light_table = true;
    }
}

/// Switch Opacity Target, and back.
fn light_opacity_target(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.opacity_general = !paint.opacity_general;
    }
}

/// The Light Table tool, and back.
fn light_tool(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.light_tool {
        paint.light_tool = false;
    } else if paint
        .picture()
        .and_then(|picture| anim::timeline(&cx.world.arena, picture))
        .is_some()
    {
        shift_on(paint);
        cx.notify(tr!("light-table-tool-handles"));
    } else {
        cx.notify(tr!("edit-timeline-needs-a-timeline"));
    }
}

/// The handles' targets back on peg, or the whole of both light tables.
fn light_reset(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let layers = paint.light_placements(&cx.world.arena, call.name == "anim.light_table.reset_all");
    let edit = anim::shift_places(
        &cx.world.arena,
        &layers,
        &tr!("reset-position-layers-light-table"),
        |_| anim::Place::default(),
    );
    paint.light_centre = [0.0; 2];
    if !edit.is_empty() {
        SuePaint::apply(cx, edit);
    }
}

/// The picked layer goes on the general light table.
fn light_register_general(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let Some(layer) = paint.layer() else {
        cx.notify(tr!("pick-layer-trace-layer-palette-then"));
        return;
    };
    if anim::general_light_table(&cx.world.arena, here.picture).contains(&layer) {
        cx.notify(tr!("layer-cels-light-table-already"));
    } else if SuePaint::apply(cx, anim::register_general(here.picture, layer)) {
        paint.light_table = true;
        paint.light_general = true;
        paint.pick_light(Some((
            Table {
                from: here.picture,
                general: true,
            },
            layer,
        )));
    }
}

/// Select and Register File: a picture file picked to go on the light
/// table of the cel being drawn.
fn light_file(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    if paint.editing_cel(&cx.world.arena).is_none() {
        cx.notify(tr!("go-frame-cel-see-light-table"));
        return;
    }
    let start = paint
        .last_dir
        .clone()
        .or_else(|| cx.catalog.folders.get("home").cloned());
    cx.request(ShellRequest::PickFile(
        FilePick::open(
            Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
            "light-table-file",
            &tr!("select-and-register-file"),
        )
        .extensions(&["png", "jpg", "jpeg", "webp", "jxl", "bmp", "tif", "tiff"])
        .starting_in(start),
    ));
}

/// Show the cel's light table, and back.
fn light_cel(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.light_cel = !paint.light_cel;
    }
}

/// The picked layer leaves the light table of the cel being drawn.
fn light_deregister(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    if let Some((table, layer)) = paint.picked_light(&cx.world.arena) {
        let edit = if table.general {
            anim::deregister_general(table.from, &[layer])
        } else {
            anim::deregister(table.from, &[layer])
        };
        if SuePaint::apply(cx, edit) {
            paint.pick_light(None);
        }
    } else if let (Some(cel), Some(layer)) = (paint.editing_cel(&cx.world.arena), paint.layer())
        && anim::light_table(&cx.world.arena, cel).contains(&layer)
    {
        SuePaint::apply(cx, anim::deregister(cel, &[layer]));
    } else {
        cx.notify(tr!("pick-registered-layer-to-deregister"));
    }
}

/// Every layer leaves the light table of the cel being drawn.
fn light_clear(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_none() {
        return;
    }
    if let Some(cel) = paint.editing_cel(&cx.world.arena) {
        let layers = anim::light_table(&cx.world.arena, cel);
        if !layers.is_empty() {
            SuePaint::apply(cx, anim::deregister(cel, &layers));
        }
    }
}

// ----- Run: naming cels --------------------------------------------------------

/// The cels of `folder` in timeline order: those its track shows, in the
/// order they first show, then the ones it does not show, bottom first.
fn in_timeline_order(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    folder: EntityId,
) -> Vec<EntityId> {
    let cels = anim::cels(arena, picture, folder);
    let mut order: Vec<EntityId> = Vec::with_capacity(cels.len());
    if let Some(track) = anim::track_of(sequence, folder) {
        for (_, cel) in anim::keys(&sequence.tracks[track], sequence.rate) {
            if let Some(cel) = cel
                && cels.contains(&cel)
                && !order.contains(&cel)
            {
                order.push(cel);
            }
        }
    }
    let unshown: Vec<EntityId> = cels
        .into_iter()
        .filter(|cel| !order.contains(cel))
        .collect();
    order.extend(unshown);
    order
}

/// The edit that names `cels` 1, 2, 3 and so on in their order, leaving
/// alone a cel that already has its number; empty when every one has.
fn numbered(arena: &Arena, cels: &[EntityId], label: &str) -> Edit {
    let mut edit = Edit::new(label);
    for (index, cel) in cels.iter().enumerate() {
        let name = (index + 1).to_string();
        if arena
            .get_by_id(*cel)
            .is_ok_and(|entity| entity.name() != name)
        {
            edit = edit.then(sue_core::txn::Rename::new(*cel, name));
        }
    }
    edit
}

/// Rename in Timeline Order and Rename in Layer Order: the cels of the
/// animation folder picked (or of the current track's) are named 1, 2, 3
/// and so on, as one undo step. In timeline order the cels the track
/// shows come first, in the order they first show; in layer order the
/// bottom cel is 1.
fn rename_cels(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let Some((sequence, _)) = &here.timeline else {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
        return;
    };
    let arena = &cx.world.arena;
    let Some(folder) = paint.cel_target(arena, sequence, here.track) else {
        cx.notify(tr!("no-animation-folder-to-rename-cels"));
        return;
    };
    let (cels, label) = if call.name == "anim.cel.rename_layer" {
        (
            anim::cels(arena, here.picture, folder),
            tr!("rename-in-layer-order"),
        )
    } else {
        (
            in_timeline_order(arena, here.picture, sequence, folder),
            tr!("rename-in-timeline-order"),
        )
    };
    let edit = numbered(arena, &cels, &label);
    if !edit.is_empty() {
        SuePaint::apply(cx, edit);
    }
}

// ----- State -----------------------------------------------------------------

/// Works while the canvas has a timeline.
fn on_timeline(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    super::when(
        paint
            .picture()
            .and_then(|picture| anim::timeline(facts.arena, picture))
            .is_some(),
    )
}

/// Checked while the timeline is on.
fn timeline_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.timeline_on)
}

/// Checked while onion skin is on.
fn onion_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.onion)
}

/// Checked while playback loops.
fn loop_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.looping)
}

/// Checked while the light table is on.
fn light_table_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.light_table)
}

/// Checked in the light table's color mode.
fn light_color_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.light_color)
}

/// Checked while the cel's light table shows.
fn light_cel_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.light_cel)
}

/// Checked while the general light table shows.
fn light_general_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.light_general)
}

/// Checked while the opacity acts on the general light table.
fn opacity_general_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.opacity_general)
}

/// Checked while the Light Table tool is on.
fn light_tool_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.light_tool)
}

fn can_trace(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    ItemState {
        enabled: paint
            .trace_neighbor(facts.arena, call.name == "anim.light_table.next")
            .is_some(),
        checked: None,
    }
}

fn tracing_all(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    ItemState {
        enabled: paint.can_shift_all(facts.arena),
        checked: Some(paint.light_tool && paint.picked_light(facts.arena).is_none()),
    }
}

/// Checked while a cel is locked as the editing target.
fn cel_locked(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let active = paint.locked_cel(facts.arena).is_some();
    ItemState {
        checked: Some(active),
        enabled: active
            || paint
                .editing_cel(facts.arena)
                .is_some_and(|cel| anim::cel_folder(facts.arena, cel).is_some()),
    }
}

// ----- Run: the Timeline palette's own (P4-7) --------------------------------

/// Change Settings: the timeline's name, rate, length, playback range,
/// scene, shot and division line.
fn timeline_settings(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_timeline_form(cx, false);
}

/// Shows the timeline kept aside in the entity named by the argument.
fn timeline_switch(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if let Ok(aside) = call.arg.parse::<EntityId>() {
        paint.timeline_action(cx, crate::panels::timeline::Action::Switch(aside));
    }
}

/// Zooms the frames in or out.
fn zoom(paint: &mut SuePaint, _: &mut AppletContext<'_>, call: Call<'_>) {
    let factor = if call.name == "anim.zoom_in" {
        1.25
    } else {
        1.0 / 1.25
    };
    if paint.anim_ui.graph.open {
        paint.anim_ui.graph.zoom(factor);
        return;
    }
    let view = &mut paint.timeline_view;
    let step = view.step.or(view.fitted).unwrap_or(15.0);
    view.zoom_at(step, 0.0, factor);
}

/// Cut, copy, paste, delete or repeat the frames picked on the timeline.
fn edit_frames(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let what = call.name.trim_start_matches("anim.edit.");
    paint.timeline_clipboard(cx, what);
}

fn motion_presets(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_motion(cx);
}

/// Match the editing operations' boundaries without building a tentative
/// sequence per menu item. Layer clips have real ends. Exposure holds run
/// to the next key, including a blank or a drawing planned by name.
fn clip_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let arena = facts.arena;
    let what = call.name.trim_start_matches("anim.clip.");
    let Some(doc) = paint.doc() else {
        return ItemState::off();
    };
    let Some(seq) = anim::timeline(arena, doc.picture) else {
        return ItemState::off();
    };
    let length = anim::length(arena, doc.picture);
    let frame = doc.frame;
    if let Some((place, clip)) = paint.chosen_sound(seq) {
        let at = Time::from_frames(i64::from(frame), seq.rate);
        let inside = clip.start < at && at < clip.end();
        return super::when(what == "split" && inside && !seq.tracks[place.0].locked);
    }
    if frame >= length || !paint.clip_editable(arena, what) {
        return ItemState::off();
    }
    let row = &seq.tracks[doc.track];
    let rate = seq.rate;
    if what == "merge" {
        let selection = paint.timeline_selection(arena, seq);
        let (start, end) = (selection.start, selection.end);
        if row.kind == anim::setup::LAYER {
            return super::when(
                row.clips()
                    .iter()
                    .filter(|clip| {
                        anim::frame_index(clip.start, rate) < i64::from(end)
                            && anim::frame_index(clip.end(), rate) > i64::from(start)
                    })
                    .nth(1)
                    .is_some(),
            );
        }
        let mut keys = anim::visible_keys(row, rate, start..end);
        return super::when(
            keys.next()
                .is_some_and(|(first, _, _)| first <= start && keys.any(|(at, _, _)| at > first)),
        );
    }
    if row.kind == anim::setup::LAYER {
        let at = Time::from_frames(i64::from(frame), rate);
        let clip = row
            .clips()
            .iter()
            .find(|clip| clip.start <= at && at < clip.end());
        return super::when(clip.is_some_and(|clip| match what {
            "split" => {
                anim::frame_index(clip.start, rate) < i64::from(frame)
                    && i64::from(frame) < anim::frame_index(clip.end(), rate)
            }
            "first" => clip.start != at,
            "last" => clip.end() != at + Time::from_frames(1, rate),
            _ => false,
        }));
    }
    let next = frame + 1;
    let Some((start, cel, _)) = anim::visible_keys(row, rate, frame..next).last() else {
        return ItemState::off();
    };
    super::when(match what {
        "split" => start < frame,
        "first" => start < frame && cel.is_some(),
        "last" => {
            cel.is_some()
                && next < length
                && !anim::visible_keys(row, rate, next..next + 1).any(|(at, _, _)| at == next)
        }
        _ => false,
    })
}

/// Split Clip, Merge Clips, Set as First and Last Displayed Frame.
fn clip(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if paint
        .doc()
        .is_some_and(|doc| doc.frame >= anim::length(&cx.world.arena, doc.picture))
    {
        return;
    }
    let what = call.name.trim_start_matches("anim.clip.");
    if let Some((_, sequence, _)) = paint.timeline_here(&cx.world.arena)
        && let Some((place, _)) = paint.chosen_sound(&sequence)
    {
        if what == "split" {
            let frame = paint.doc().map_or(0, |doc| i64::from(doc.frame));
            let at = Time::from_frames(frame, sequence.rate);
            let action = crate::panels::timeline::Action::Sound(place, Op::Split(at));
            paint.timeline_action(cx, action);
        }
        return;
    }
    paint.timeline_clip(cx, what);
}

/// A timeline label at the frame shown, in a dialog.
fn label(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.timeline_here(&cx.world.arena).is_some() {
        paint.ask_label(cx);
    } else {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
    }
}

/// A named label on the current track at the frame shown, in a dialog.
fn track_note(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_track_note(cx);
}

/// Assign Multiple Cels: asks which cels show from the frame shown on.
fn cel_assign_many(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_assign_many(cx);
}

/// Create All Supported Cels: the cels the frames name, made.
fn cel_create_supported(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.timeline_here(&cx.world.arena).is_some() {
        paint.create_supported_cels(cx);
    }
}

/// Edit Layers with Active Keyframes, and back.
fn key_edit_keyed(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.here(&cx.world.arena).is_some() {
        paint.edit_keyed = !paint.edit_keyed;
    }
}

/// Checked while layers with keyframes on take strokes.
fn edit_keyed_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.edit_keyed)
}

/// A track label at the frame shown (the argument names its kind).
fn track_label(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.timeline_track_label(cx, call.name.trim_start_matches("anim.track_label."));
}

/// The playback range starts or ends at the frame shown, or is cleared.
fn play_range(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let what = call.name.trim_start_matches("anim.play_range.");
    paint.timeline_play_range(cx, what);
}

/// How big the cels' pictures are on the timeline.
fn thumbnails(paint: &mut SuePaint, _: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some(size) =
        crate::panels::timeline::Thumbs::from_name(call.name.trim_start_matches("anim.thumbnails."))
    {
        paint.anim_ui.thumbs = size;
    }
}

fn thumbnails_state(paint: &SuePaint, _: &Facts<'_>, call: Call<'_>) -> ItemState {
    let size = crate::panels::timeline::Thumbs::from_name(
        call.name.trim_start_matches("anim.thumbnails."),
    );
    flag(size == Some(paint.anim_ui.thumbs))
}

/// How times read on the timeline.
fn time_unit(paint: &mut SuePaint, _: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some(unit) = crate::panels::timeline::TimeUnit::from_name(
        call.name.trim_start_matches("anim.time_unit."),
    ) {
        paint.anim_ui.unit = unit;
    }
}

fn time_unit_state(paint: &SuePaint, _: &Facts<'_>, call: Call<'_>) -> ItemState {
    let unit = crate::panels::timeline::TimeUnit::from_name(
        call.name.trim_start_matches("anim.time_unit."),
    );
    flag(unit == Some(paint.anim_ui.unit))
}

/// Shows a cel (by its id) or a blank on the current track from the frame
/// shown: the cel names of the timeline's right-click menu.
fn cel_show(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some((doc, sequence)) = cel_slot(paint, &cx.world.arena) else {
        return;
    };
    let (track, frame) = (doc.track, doc.frame);
    let cel = if call.arg == "blank" {
        None
    } else {
        match call.arg.parse::<EntityId>() {
            Ok(cel) if anim::may_show(&cx.world.arena, sequence, track, cel) => Some(cel),
            Ok(_) => return cx.notify(tr!("only-cels-of-this-animation-folder")),
            Err(_) => return,
        }
    };
    paint.timeline_action(
        cx,
        crate::panels::timeline::Action::Assign { track, frame, cel },
    );
}

/// Place Layer Here: the layer named by the command's end shows on the
/// current track from the current frame on, going into the track's
/// animation folder first when it is not one of its cels.
fn cel_place(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let (Some((doc, sequence)), Ok(layer)) = (
        cel_slot(paint, &cx.world.arena),
        call.arg.parse::<EntityId>(),
    ) else {
        return;
    };
    let (track, frame) = (doc.track, doc.frame);
    if may_place(&cx.world.arena, sequence, track, layer) {
        paint.place_layer_on_cel(cx, track, frame, layer);
    }
}

/// Keys the current layer at the frame shown.
fn key_layer(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.key_layer_here(cx);
}

/// How the current layer's key at the frame shown moves on.
fn new_key_ease(paint: &mut SuePaint, _: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some(ease) = anim::motion::Ease::from_name(call.name.trim_start_matches("anim.key.new."))
    {
        paint.anim_ui.new_key_ease = Some(ease);
    }
}

fn new_key_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let selected = paint.creation_ease(facts.arena);
    let mut state = flag(selected.name() == call.name.trim_start_matches("anim.key.new."));
    state.enabled = paint
        .picture()
        .and_then(|p| anim::timeline(facts.arena, p))
        .is_some();
    state
}

fn key_ease(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.ease_here(cx, call.name.trim_start_matches("anim.key.ease."));
}

/// Every key of the current layer taken away (Delete all keyframes).
fn key_delete_all(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if let Some(layer) = paint.writable_key_layer(&cx.world.arena)
        && let Some(edit) = crate::anim::motion::delete_all_keys(&cx.world.arena, layer)
    {
        SuePaint::apply(cx, edit);
    }
}

/// Keyframes on or off for the current layer.
fn keyframes(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.toggle_keyframes(cx);
}

fn keyframe_edit_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    super::when(
        on_timeline(paint, facts, call).enabled && paint.writable_key_layer(facts.arena).is_some(),
    )
}

fn keyframes_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let mut state = flag(paint.timeline_key_layer(facts.arena).is_some_and(|layer| {
        facts
            .arena
            .get_by_id(layer)
            .is_ok_and(anim::motion::keyframes_on)
    }));
    state.enabled = paint.writable_key_layer(facts.arena).is_some();
    state
}

/// Audio Clip Settings of the audio clip picked.
fn audio_settings(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_audio_clip_here(cx);
}

/// Takes the chosen audio clip off its track.
fn audio_clip_delete(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some((_, sequence, _)) = paint.timeline_here(&cx.world.arena) else {
        return;
    };
    let Some((place, _)) = paint.chosen_sound(&sequence) else {
        return;
    };
    let action = crate::panels::timeline::Action::Sound(place, Op::Delete);
    paint.timeline_action(cx, action);
}

/// An audio clip is chosen on a track that is not locked.
fn has_audio_clip(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let chosen = paint
        .timeline_here(facts.arena)
        .is_some_and(|(_, sequence, _)| {
            paint
                .chosen_sound(&sequence)
                .is_some_and(|(place, _)| !sequence.tracks[place.0].locked)
        });
    super::when(chosen)
}

/// Mutes, unmutes or takes away the audio track picked.
fn audio_track(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some((_, sequence, _)) = paint.timeline_here(&cx.world.arena) else {
        return;
    };
    let audio = anim::audio_tracks(&sequence);
    let Some(track) = paint
        .anim_ui
        .audio_track
        .filter(|track| audio.contains(track))
        .or_else(|| audio.first().copied())
    else {
        cx.fail(tr!("pick-an-audio-clip-first"));
        return;
    };
    let action = if call.name == "anim.audio.mute" {
        crate::panels::timeline::Action::AudioMute(track)
    } else {
        paint.anim_ui.audio_track = None;
        crate::panels::timeline::Action::AudioDelete(track)
    };
    paint.timeline_action(cx, action);
}

/// File, Export Animation, Audio: the timeline's sound.
fn export_audio(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_export_audio(cx);
}

/// The timeline has sound.
fn has_sound(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    let sound = paint
        .timeline_here(facts.arena)
        .is_some_and(|(_, sequence, _)| !anim::audio_tracks(&sequence).is_empty());
    if sound {
        ItemState::on()
    } else {
        ItemState::off()
    }
}

/// Paste works once something was cut or copied.
fn can_paste(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    if paint.anim_ui.clipboard.is_empty()
        || (call.name == "anim.edit.paste_copies" && !paint.anim_ui.clipboard.has_copied_cels())
    {
        ItemState::off()
    } else {
        on_timeline(paint, facts, call)
    }
}

// ----- The table -------------------------------------------------------------

/// A command of this group: it works while a canvas is open, and Auto
/// Actions may record it.
const fn c(
    name: &'static str,
    label: &'static str,
    icon: &'static str,
    run: fn(&mut SuePaint, &mut AppletContext<'_>, Call<'_>),
) -> Command<SuePaint> {
    Command::new(name, label, "anim", run)
        .icon(icon)
        .state(doc_open)
        .with(Flags::RECORDABLE)
}

/// Clip Studio Paint ships no default key for any Animation command, and
/// neither does Sue: each can be given one in Settings. No Animation
/// command leaves the canvas, so none is flagged
/// [`Flags::LEAVES_CANVAS`]; every one is [`Flags::RECORDABLE`], as
/// Auto Actions always recorded them.
pub(super) const COMMANDS: &[Command<SuePaint>] = &[
    c(
        "anim.timeline.new",
        "new-timeline-ellipsis",
        "timeline-new",
        timeline_new,
    ),
    c(
        "anim.timeline.edit",
        "change-frame-rate-ellipsis",
        "settings",
        timeline_edit,
    ),
    c(
        "anim.exposure_sheet",
        "exposure-sheet-ellipsis",
        "table",
        exposure_sheet,
    )
    .with(Flags::PALETTE),
    c("anim.graph", "graph-editor", "graph", graph)
        .state(graph_state)
        .with(Flags::PALETTE),
    c(
        "anim.goto",
        "go-to-frame-ellipsis",
        "palette-timeline",
        goto_frame,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c("anim.pins", "anim-pins-open", "pin", pins)
        .state(doc_open)
        .with(Flags::PALETTE),
    c("anim.storyboard", "board-open", "film", storyboard)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c(
        "anim.storyboard.add",
        "board-add-selection",
        "plus",
        storyboard,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.storyboard.prev",
        "board-previous-panel",
        "chevron-left",
        storyboard,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.storyboard.next",
        "board-next-panel",
        "chevron-right",
        storyboard,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.timeline.enable",
        "enable-timeline",
        "palette-timeline",
        timeline_enable,
    )
    .state(timeline_on),
    c(
        "anim.layer.folder",
        "animation-folder-2",
        "animation-folder",
        layer_folder,
    ),
    c(
        "anim.layer.camera",
        "camera-folder-2d",
        "film",
        layer_camera,
    ),
    c(
        "anim.color_pins",
        "color-pins-title",
        "tool-fill",
        |paint, cx, _| paint.open_color_pins(cx),
    )
    .with(Flags::PALETTE)
    .search_as("auto-paint-terms"),
    c(
        "anim.between",
        "between-title",
        "keyframe-add",
        |paint, cx, _| paint.open_between(cx),
    )
    .with(Flags::PALETTE)
    .search_as("inbetween-terms"),
    c(
        "anim.effects",
        "timeline-fx-command",
        "keyframe-add",
        |paint, cx, _| paint.ask_timeline_fx(cx),
    ),
    c(
        "anim.avatar",
        "avatar-rig",
        "keyframe-add",
        |paint, cx, _| paint.open_avatar(cx),
    )
    .with(Flags::PALETTE)
    .search_as("avatar-terms"),
    c("anim.limb", "limb-open", "keyframe-add", |paint, cx, _| {
        paint.open_limb(cx)
    }),
    c("anim.cel.new", "new-animation-cel", "cel-new", cel_new),
    c(
        "anim.cel.duplicate",
        "duplicate-animation-cel",
        "duplicate",
        cel_duplicate,
    )
    .state(can_duplicate),
    c("anim.drawing.key", "cel-mark-key", "tag", mark_drawing)
        .state(role_state)
        .with(Flags::PALETTE),
    c(
        "anim.drawing.breakdown",
        "cel-mark-breakdown",
        "tag",
        mark_drawing,
    )
    .state(role_state)
    .with(Flags::PALETTE),
    c(
        "anim.drawing.between",
        "cel-mark-between",
        "tag",
        mark_drawing,
    )
    .state(role_state)
    .with(Flags::PALETTE),
    c("anim.drawing.clear", "cel-mark-clear", "tag", mark_drawing)
        .state(role_state)
        .with(Flags::PALETTE),
    c(
        "anim.drawing.prev",
        "cel-previous-key-drawing",
        "chevron-left",
        go_key_drawing,
    )
    .state(key_drawing_state)
    .with(Flags::PALETTE),
    c(
        "anim.drawing.next",
        "cel-next-key-drawing",
        "chevron-right",
        go_key_drawing,
    )
    .state(key_drawing_state)
    .with(Flags::PALETTE),
    c(
        "anim.cel.assign",
        "assign-animation-cel",
        "cel-specify",
        cel_assign,
    )
    .state(cel_choice_state),
    c("anim.key.add", "add-keyframe", "cel-specify", cel_assign).state(cel_choice_state),
    c("anim.key.delete", "delete-keyframe", "minus", key_delete).state(key_delete_state),
    c(
        "anim.frame.insert",
        "insert-frame",
        "plus",
        frame_insert_delete,
    ),
    c(
        "anim.frame.delete",
        "delete-frame",
        "delete",
        frame_insert_delete,
    ),
    c("anim.onion", "enable-onion-skin", "onion-skin", onion).state(onion_on),
    c(
        "anim.onion_settings",
        "onion-skin-settings-ellipsis",
        "settings",
        onion_settings,
    ),
    c(
        "anim.light_table",
        "enable-light-table",
        "light-table",
        light_table,
    )
    .state(light_table_on),
    c(
        "anim.light_table.previous",
        "trace-previous-cel",
        "frame-prev",
        trace_neighbor,
    )
    .state(can_trace)
    .with(Flags::PALETTE)
    .search_as("shift-and-trace"),
    c(
        "anim.light_table.next",
        "trace-next-cel",
        "frame-next",
        trace_neighbor,
    )
    .state(can_trace)
    .with(Flags::PALETTE)
    .search_as("shift-and-trace"),
    c(
        "anim.light_table.all",
        "trace-all-visible",
        "select-all",
        trace_all,
    )
    .state(tracing_all)
    .with(Flags::PALETTE)
    .search_as("shift-and-trace"),
    c(
        "anim.light_table.register",
        "register-selected-layer",
        "light-table-add",
        light_register,
    ),
    c(
        "anim.light_table.clear",
        "deregister-all-images-light-table",
        "delete",
        light_clear,
    ),
    c("anim.play", "play-stop", "play", play),
    c("anim.first", "go-to-start", "frame-first", go),
    c("anim.last", "go-to-end", "frame-last", go),
    c("anim.prev", "go-to-previous-frame", "frame-prev", go),
    c("anim.next", "go-to-next-frame", "frame-next", go),
    c("anim.loop", "loop", "loop", looping).state(loop_on),
    c("anim.camera.key", "camera-keyframe", "plus", camera_key).state(camera_edit_state),
    c(
        "anim.camera.unkey",
        "delete-camera-keyframe",
        "minus",
        camera_unkey,
    )
    .state(camera_edit_state),
    c(
        "anim.light_table.reverse",
        "reverse-layers-vertically-light-table",
        "reverse",
        light_reverse,
    ),
    c(
        "anim.light_table.color",
        "color-mode",
        "layer-color-mode",
        light_color,
    )
    .state(light_color_on),
    c(
        "anim.light_table.cel",
        "show-cel-light-table",
        "cel",
        light_cel,
    )
    .state(light_cel_on),
    c(
        "anim.light_table.general",
        "show-general-light-table",
        "layers",
        light_general,
    )
    .state(light_general_on),
    c(
        "anim.light_table.opacity_target",
        "switch-opacity-target",
        "layer-opacity-target",
        light_opacity_target,
    )
    .state(opacity_general_on),
    c(
        "anim.light_table.tool",
        "light-table-tool",
        "light-table-tool",
        light_tool,
    )
    .state(light_tool_on),
    c(
        "anim.light_table.reset",
        "reset-position-layers-light-table",
        "reset",
        light_reset,
    ),
    c(
        "anim.light_table.reset_all",
        "trace-reset-all",
        "reset",
        light_reset,
    ),
    c(
        "anim.light_table.file",
        "select-and-register-file",
        "light-table-file",
        light_file,
    ),
    c(
        "anim.light_table.register_general",
        "register-layer-general-light-table",
        "light-table-add",
        light_register_general,
    ),
    c(
        "anim.light_table.deregister",
        "deregister-selected-light-table",
        "light-table-remove",
        light_deregister,
    ),
    c(
        "anim.cel.lock",
        "lock-cel-editing-target",
        "cel-lock",
        cel_lock,
    )
    .state(cel_locked),
    c(
        "anim.cel.prev",
        "select-previous-cel",
        "chevron-left",
        cel_step,
    ),
    c(
        "anim.cel.next",
        "select-next-cel",
        "chevron-right",
        cel_step,
    ),
    // In the command palette until the Animation menu's Edit Track
    // lists them (P3-2).
    c(
        "anim.cel.rename_timeline",
        "rename-in-timeline-order",
        "rename",
        rename_cels,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.cel.rename_layer",
        "rename-in-layer-order",
        "rename",
        rename_cels,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    // The Timeline palette's own (P4-7): its settings, editing the frames
    // and clips, labels, the playback range, how it looks, keys and
    // sound.
    c(
        "anim.timeline.settings",
        "change-settings-ellipsis",
        "settings",
        timeline_settings,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.timeline.switch.",
        "switch-timeline",
        "timeline-new",
        timeline_switch,
    )
    .state(on_timeline)
    .with(Flags::FAMILY)
    .with(Flags::PALETTE),
    c("anim.zoom_in", "zoom-in", "zoom-in", zoom)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.zoom_out", "zoom-out", "zoom-out", zoom)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.edit.cut", "cut-frames", "cut", edit_frames)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.edit.copy", "copy-frames", "copy", edit_frames)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.edit.paste", "paste-frames", "paste", edit_frames)
        .state(can_paste)
        .with(Flags::PALETTE),
    c(
        "anim.edit.paste_copies",
        "paste-copied-cels",
        "paste",
        edit_frames,
    )
    .state(can_paste)
    .with(Flags::PALETTE),
    c(
        "anim.edit.repeat",
        "repeat-selection-ellipsis",
        "loop",
        edit_frames,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.actor.timing",
        "actor-timing",
        "keyframe-add",
        |paint, cx, _| paint.ask_actor_timing(cx),
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.motion",
        "motion-presets-ellipsis",
        "keyframe-add",
        motion_presets,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c("anim.edit.delete", "delete-frames", "delete", edit_frames)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.clip.split", "split-clip", "cut", clip)
        .state(clip_state)
        .with(Flags::PALETTE),
    c("anim.clip.merge", "merge-clips", "layer-merge-down", clip)
        .state(clip_state)
        .with(Flags::PALETTE),
    c(
        "anim.clip.first",
        "set-as-first-displayed-frame",
        "frame-first",
        clip,
    )
    .state(clip_state)
    .with(Flags::PALETTE),
    c(
        "anim.clip.last",
        "set-as-last-displayed-frame",
        "frame-last",
        clip,
    )
    .state(clip_state)
    .with(Flags::PALETTE),
    c("anim.label", "timeline-label-ellipsis", "tag", label)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c("anim.track_note", "track-label-ellipsis", "tag", track_note)
        .state(on_timeline)
        .with(Flags::PALETTE),
    c(
        "anim.track_label.inbetween",
        "track-label-inbetween",
        "tag",
        track_label,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.track_label.inbetween-done",
        "track-label-inbetween-done",
        "tag",
        track_label,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.track_label.reverse-sheet",
        "track-label-reverse-sheet",
        "tag",
        track_label,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.track_label.none",
        "track-label-none",
        "delete",
        track_label,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.play_range.start",
        "playback-starts-here",
        "frame-first",
        play_range,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.play_range.end",
        "playback-ends-here",
        "frame-last",
        play_range,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.play_range.clear",
        "reset-playback-range",
        "reset",
        play_range,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.none",
        "thumbnails-none",
        "view-list",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.smallest",
        "thumbnails-smallest",
        "view-grid-small",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.small",
        "thumbnails-small",
        "view-grid-small",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.medium",
        "thumbnails-medium",
        "view-grid",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.large",
        "thumbnails-large",
        "view-grid",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.thumbnails.largest",
        "thumbnails-largest",
        "view-grid",
        thumbnails,
    )
    .state(thumbnails_state)
    .with(Flags::PALETTE),
    c(
        "anim.time_unit.frames",
        "time-in-frames",
        "recent",
        time_unit,
    )
    .state(time_unit_state)
    .with(Flags::PALETTE),
    c(
        "anim.time_unit.seconds",
        "time-in-seconds-and-frames",
        "recent",
        time_unit,
    )
    .state(time_unit_state)
    .with(Flags::PALETTE),
    c(
        "anim.time_unit.timecode",
        "time-in-time-code",
        "recent",
        time_unit,
    )
    .state(time_unit_state)
    .with(Flags::PALETTE),
    c("anim.cel.show.", "show-cel", "cel", cel_show)
        .state(cel_choice_state)
        .with(Flags::FAMILY)
        .with(Flags::PALETTE),
    c("anim.cel.place.", "place-layer-here", "cel", cel_place)
        .state(cel_choice_state)
        .with(Flags::FAMILY)
        .with(Flags::PALETTE),
    c("anim.key.layer", "add-layer-keyframe", "plus", key_layer)
        .state(keyframe_edit_state)
        .with(Flags::PALETTE),
    c(
        "anim.key.new.smooth",
        "new-keys-smooth",
        "keyframe-add",
        new_key_ease,
    )
    .state(new_key_state)
    .with(Flags::PALETTE),
    c(
        "anim.key.new.linear",
        "new-keys-linear",
        "keyframe-add",
        new_key_ease,
    )
    .state(new_key_state)
    .with(Flags::PALETTE),
    c(
        "anim.key.new.hold",
        "new-keys-hold",
        "keyframe-add",
        new_key_ease,
    )
    .state(new_key_state)
    .with(Flags::PALETTE),
    c("anim.key.ease.smooth", "keyframe-smooth", "edit", key_ease)
        .state(keyframe_edit_state)
        .with(Flags::PALETTE),
    c("anim.key.ease.linear", "keyframe-linear", "edit", key_ease)
        .state(keyframe_edit_state)
        .with(Flags::PALETTE),
    c("anim.key.ease.hold", "keyframe-hold", "edit", key_ease)
        .state(keyframe_edit_state)
        .with(Flags::PALETTE),
    c(
        "anim.key.delete_all",
        "delete-all-keyframes",
        "delete",
        key_delete_all,
    )
    .state(keyframe_edit_state)
    .with(Flags::PALETTE),
    c(
        "anim.keyframes",
        "enable-layer-keyframes",
        "film",
        keyframes,
    )
    .state(keyframes_state)
    .with(Flags::PALETTE),
    c(
        "anim.audio.settings",
        "audio-clip-settings-ellipsis",
        "audio",
        audio_settings,
    )
    .state(has_sound)
    .with(Flags::PALETTE),
    c(
        "anim.audio.clip_delete",
        "delete-audio-clip",
        "delete",
        audio_clip_delete,
    )
    .state(has_audio_clip)
    .with(Flags::PALETTE),
    c(
        "anim.audio.mute",
        "mute-or-unmute-audio",
        "audio",
        audio_track,
    )
    .state(has_sound)
    .with(Flags::PALETTE),
    c(
        "anim.audio.delete",
        "delete-audio-track",
        "delete",
        audio_track,
    )
    .state(has_sound)
    .with(Flags::PALETTE),
    c(
        "anim.export.audio",
        "export-animation-audio-ellipsis",
        "export",
        export_audio,
    )
    .state(has_sound)
    .with(Flags::PALETTE),
    c("anim.audio.scrub", "audio-scrubbing", "audio", audio_scrub).state(scrub_on),
    c(
        "anim.timeline.prev",
        "go-to-previous-timeline",
        "chevron-left",
        timeline_step,
    )
    .state(timeline_step_state),
    c(
        "anim.timeline.next",
        "go-to-next-timeline",
        "chevron-right",
        timeline_step,
    )
    .state(timeline_step_state),
    c(
        "anim.cel.edited_only",
        "show-edited-cel-only",
        "cel",
        edited_only,
    )
    .state(edited_only_state),
    c(
        "anim.cel.check_motion",
        "check-cel-motion-by-key-input",
        "play",
        cel_peek,
    )
    .state(peek_state),
    c(
        "anim.cel.check_surrounding",
        "check-surrounding-cels-by-key-input",
        "onion-skin",
        cel_peek,
    )
    .state(peek_state),
    c(
        "anim.palette_color.clips",
        "show-palette-color-on-clips",
        "palette-color-set",
        palette_clips,
    )
    .state(palette_clips_on)
    .with(Flags::PALETTE),
    c(
        "anim.key.layer_delete",
        "delete-layer-keyframe",
        "minus",
        key_layer_delete,
    )
    .state(keyframe_edit_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.real_time",
        "play-in-real-time",
        "play",
        playback_speed,
    )
    .state(playback_speed_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.every_frame",
        "play-every-frame-silent",
        "frame-next",
        playback_speed,
    )
    .state(playback_speed_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.camera",
        "render-2d-camera",
        "film",
        playback_camera,
    )
    .state(render_camera_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.render_first",
        "render-before-playback",
        "film",
        render_first,
    )
    .state(render_first_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.preview_full",
        "prepared-preview-full",
        "film",
        prepared_size,
    )
    .state(prepared_size_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.preview_half",
        "prepared-preview-half",
        "film",
        prepared_size,
    )
    .state(prepared_size_state)
    .with(Flags::PALETTE),
    c(
        "anim.playback.preview_quarter",
        "prepared-preview-quarter",
        "film",
        prepared_size,
    )
    .state(prepared_size_state)
    .with(Flags::PALETTE),
    c("anim.preview3d.auto", "preview-3d-auto", "film", preview_3d)
        .state(preview_3d_state)
        .with(Flags::PALETTE),
    c("anim.preview3d.full", "preview-3d-full", "film", preview_3d)
        .state(preview_3d_state)
        .with(Flags::PALETTE),
    c("anim.preview3d.half", "preview-3d-half", "film", preview_3d)
        .state(preview_3d_state)
        .with(Flags::PALETTE),
    c(
        "anim.preview3d.draft",
        "preview-3d-draft",
        "film",
        preview_3d,
    )
    .state(preview_3d_state)
    .with(Flags::PALETTE),
    // A key button by each camera value in Tool Property: keys that value
    // alone at the frame shown, or takes its key there away.
    Command::family(
        "anim.camera.value_key.",
        "camera-value-keyframe",
        "anim",
        camera_value_key,
    )
    .icon("keyframe")
    .state(camera_edit_state)
    .with(Flags::RECORDABLE)
    .with(Flags::HIDDEN),
    c(
        "anim.camera.value_set",
        "set-camera-value",
        "keyframe",
        camera_value_set,
    )
    .state(camera_edit_state)
    .with(Flags::HIDDEN),
    // Animation, Edit Track: the rest of Clip Studio Paint's entries.
    c(
        "anim.cel.assign_many",
        "assign-multiple-cels-ellipsis",
        "cel-specify",
        cel_assign_many,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.cel.create_supported",
        "create-all-supported-cels",
        "cel-new",
        cel_create_supported,
    )
    .state(on_timeline)
    .with(Flags::PALETTE),
    c(
        "anim.key.edit_keyed",
        "edit-layers-with-active-keyframes",
        "keyframes",
        key_edit_keyed,
    )
    .state(edit_keyed_on)
    .with(Flags::PALETTE),
];

/// The cels of the folder of the current track: its track, when it is an
/// animation folder's.
fn folder_track(paint: &SuePaint, arena: &Arena) -> Option<(sue_model::Sequence, usize)> {
    let (_, sequence, _) = paint.timeline_here(arena)?;
    let track = paint.doc()?.track;
    anim::folders(&sequence)
        .contains(&track)
        .then_some((sequence, track))
}

/// Show Edited Cel Only, and back: the cel being drawn shows in its
/// animation folder, whichever cel the frame shows (a cel locked as the
/// editing target, or picked in the Layer palette away from its frame).
fn edited_only(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if folder_track(paint, &cx.world.arena).is_some() {
        paint.edited_cel_only = !paint.edited_cel_only;
    }
}

/// Checked while on; grayed without an animation folder to show a cel of.
fn edited_only_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    ItemState {
        enabled: folder_track(paint, facts.arena).is_some(),
        checked: Some(paint.edited_cel_only),
    }
}

/// Check Cel Motion by Key Input: the frames from two cels back up to the
/// playhead play once, so the drawing is seen moving into the cel being
/// drawn. Check Surrounding Cels by Key Input toggles a preview that
/// borrows the number keys without moving the playhead.
fn cel_peek(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    use crate::panels::timeline::CelPeek;
    let Some(doc) = paint.doc() else {
        return;
    };
    let Some(sequence) = anim::timeline(&cx.world.arena, doc.picture) else {
        return;
    };
    let Some(track) = sequence
        .tracks
        .get(doc.track)
        .filter(|row| row.kind == anim::CELS)
    else {
        return;
    };
    paint.cel_peek = if call.name == "anim.cel.check_surrounding" {
        if paint.checking_cels() {
            None
        } else {
            CelPeek::surrounding(sequence, doc.picture, doc.track, doc.frame)
        }
    } else {
        CelPeek::motion(track, sequence.rate, doc.frame, cx.view.now)
    };
}

/// Works on an animation folder's track with cels around the playhead.
fn peek_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let surrounding = call.name == "anim.cel.check_surrounding";
    let enabled = paint.doc().is_some_and(|doc| {
        paint.timeline_on
            && doc.playing.is_none()
            && anim::timeline(facts.arena, doc.picture).is_some_and(|sequence| {
                sequence
                    .tracks
                    .get(doc.track)
                    .is_some_and(|row| row.kind == anim::CELS && row.clips().len() > 1)
            })
    });
    ItemState {
        enabled,
        checked: surrounding.then(|| paint.checking_cels()),
    }
}

/// Delete Keyframe from Layer: the current layer's key (or the 2D
/// camera's) at the frame shown goes.
fn key_layer_delete(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.delete_key_here(cx);
}

// A playback edit may leave all displayed pixels unchanged. Keep Save
// and the close prompt in sync with the document in that case too.
fn change_playback(
    paint: &mut SuePaint,
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    settings: anim::setup::Playback,
) -> bool {
    if !SuePaint::apply(cx, settings.apply(picture)) {
        return false;
    }
    paint.clean.insert(picture, u64::MAX);
    true
}

fn playback_speed(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(picture) = paint
        .picture()
        .filter(|id| anim::timeline(&cx.world.arena, *id).is_some())
    else {
        return;
    };
    let mut settings = anim::setup::Playback::of(&cx.world.arena, picture);
    let real_time = call.name == "anim.playback.real_time";
    if settings.real_time != real_time {
        settings.real_time = real_time;
        change_playback(paint, cx, picture, settings);
    }
}

fn playback_speed_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let Some(picture) = paint
        .picture()
        .filter(|id| anim::timeline(facts.arena, *id).is_some())
    else {
        return ItemState::off();
    };
    let settings = anim::setup::Playback::of(facts.arena, picture);
    flag(settings.real_time == (call.name == "anim.playback.real_time"))
}

/// Playback Settings, Render 2D Camera: the canvas shows the frame as the
/// 2D cameras see it, or the whole canvas with their frames over it.
fn playback_camera(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let mut playback = anim::setup::Playback::of(&cx.world.arena, here.picture);
    playback.render_camera = !playback.render_camera;
    change_playback(paint, cx, here.picture, playback);
}

fn preview_divisor(name: &str) -> u32 {
    match name {
        "anim.playback.preview_half" => 2,
        "anim.playback.preview_quarter" => 4,
        _ => 1,
    }
}

/// Choosing a prepared resolution turns on render ahead in one undo step.
/// The live canvas, source data and export always retain the original size.
fn prepared_size(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(picture) = paint
        .picture()
        .filter(|p| anim::timeline(&cx.world.arena, *p).is_some())
    else {
        return;
    };
    let mut settings = anim::setup::Playback::of(&cx.world.arena, picture);
    let divisor = preview_divisor(call.name);
    if !settings.render_first || settings.preview_divisor != divisor {
        settings.render_first = true;
        settings.preview_divisor = divisor;
        if change_playback(paint, cx, picture, settings) {
            paint.stop_preparation(cx.view.now);
        }
    }
}

fn prepared_size_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let Some(picture) = paint
        .picture()
        .filter(|p| anim::timeline(facts.arena, *p).is_some())
    else {
        return ItemState::off();
    };
    let settings = anim::setup::Playback::of(facts.arena, picture);
    flag(settings.render_first && settings.preview_divisor == preview_divisor(call.name))
}

fn render_first(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(here) = paint.here(&cx.world.arena) else {
        return;
    };
    let mut settings = anim::setup::Playback::of(&cx.world.arena, here.picture);
    settings.render_first = !settings.render_first;
    if change_playback(paint, cx, here.picture, settings) && !settings.render_first {
        paint.stop_preparation(cx.view.now);
    }
}

fn render_first_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(
        paint
            .picture()
            .is_some_and(|picture| anim::setup::Playback::of(facts.arena, picture).render_first),
    )
}

fn preview_3d(paint: &mut SuePaint, _: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some(mode) = crate::panels::timeline::Preview3d::of(call.name) {
        paint.anim_ui.preview_3d = mode;
    }
}

fn preview_3d_state(paint: &SuePaint, _: &Facts<'_>, call: Call<'_>) -> ItemState {
    flag(crate::panels::timeline::Preview3d::of(call.name) == Some(paint.anim_ui.preview_3d))
}

fn render_camera_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(
        paint
            .picture()
            .is_some_and(|picture| anim::setup::Playback::of(facts.arena, picture).render_camera),
    )
}

/// Audio Scrubbing: moving through the frames by hand plays the sound of
/// each frame reached.
fn audio_scrub(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.anim_ui.scrub = !paint.anim_ui.scrub;
}

/// Show Palette Color on Clips: each track's clip in its layer's palette
/// color, or not.
fn palette_clips(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.anim_ui.palette_clips_hidden = !paint.anim_ui.palette_clips_hidden;
}

/// Checked while the clips show their palette colors.
fn palette_clips_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(!paint.anim_ui.palette_clips_hidden)
}

/// Checked while Audio Scrubbing is on.
fn scrub_on(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    flag(paint.anim_ui.scrub)
}

/// The timeline beside the one shown, before it (`anim.timeline.prev`)
/// or after it, in the picker's order: none past either end.
fn timeline_beside(paint: &SuePaint, arena: &sue_core::Arena, name: &str) -> Option<EntityId> {
    let picture = paint.picture()?;
    let timelines = anim::setup::timelines(arena, picture);
    let shown = timelines.iter().position(|entry| entry.aside.is_none())?;
    let to = if name == "anim.timeline.prev" {
        shown.checked_sub(1)?
    } else {
        shown + 1
    };
    timelines.get(to)?.aside
}

/// Go to Previous Timeline, Go to Next Timeline.
fn timeline_step(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if let Some(aside) = timeline_beside(paint, &cx.world.arena, call.name) {
        paint.timeline_action(cx, crate::panels::timeline::Action::Switch(aside));
    }
}

/// Grayed where there is no timeline that way.
fn timeline_step_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    super::when(timeline_beside(paint, facts.arena, call.name).is_some())
}

#[cfg(test)]
mod lock_tests;

#[cfg(test)]
mod tests {
    use super::COMMANDS;
    use sue_wm::Flags;

    #[test]
    fn camera_commands_respect_track_and_parent_locks_and_discard_stale_fields() {
        use super::{Facts, SuePaint, anim};
        use crate::{camera, doc};
        use sue_model::picture;

        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 12, 12);
            assert!(SuePaint::apply(cx, timeline));
            let (create, parent) = doc::new_folder(&cx.world.arena, pic, None, false);
            assert!(SuePaint::apply(cx, create));
            let (create, cam) = camera::new_camera(&cx.world.arena, pic, None);
            assert!(SuePaint::apply(cx, create));
            let nest = doc::set_folder(&cx.world.arena, cam, Some(parent)).unwrap();
            assert!(SuePaint::apply(cx, nest));
            let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
            let cam_row = anim::setup::track_of_layer(&seq, cam).unwrap();
            let parent_row = seq.tracks.len();
            seq.tracks
                .push(anim::setup::layer_track("Folder", parent, seq.rate, 12));
            assert!(SuePaint::apply(cx, anim::set(pic, seq.clone(), "Tracks")));
            paint.timeline_on = true;
            paint.doc_mut().unwrap().layer = Some(cam);
            paint.doc_mut().unwrap().track = cam_row;
            paint.run("anim.camera.key", cx);
            assert!(camera::keyed(
                &cx.world.arena,
                cam,
                camera::X,
                sue_core::Time::ZERO
            ));

            let mut row_lock = seq.clone();
            row_lock.tracks[cam_row].locked = true;
            let mut parent_lock = seq;
            parent_lock.tracks[parent_row].locked = true;
            for lock in [
                doc::set(cam, picture::LOCKED, true),
                doc::set(parent, picture::LOCKED, true),
                anim::set(pic, row_lock, "Lock"),
                anim::set(pic, parent_lock, "Lock"),
            ] {
                assert!(SuePaint::apply(cx, lock));
                assert!(paint.writable_camera(&cx.world.arena).is_none());
                let depth = cx.history.depth();
                let before = cx.world.arena.get_by_id(cam).unwrap().clone();
                for command in [
                    "anim.camera.key",
                    "anim.camera.unkey",
                    "anim.camera.value_key.camera.x",
                    "anim.camera.value_set",
                ] {
                    paint.camera_pending = Some((cam, 0, camera::Camera::still([80, 40])));
                    paint.camera_value = Some((cam, 0, camera::X, 17.0));
                    assert!(!paint.state(command, &Facts::of(cx)).enabled, "{command}");
                    paint.run(command, cx);
                    assert!(
                        paint.camera_pending.is_none() && paint.camera_value.is_none(),
                        "{command}"
                    );
                    assert_eq!(cx.history.depth(), depth, "{command}");
                    assert_eq!(cx.world.arena.get_by_id(cam).unwrap(), &before, "{command}");
                }
                assert!(cx.undo(false).unwrap());
                assert_eq!(paint.writable_camera(&cx.world.arena), Some(cam));
            }

            let depth = cx.history.depth();
            paint.camera_value = Some((cam, 0, camera::X, 17.0));
            paint.doc_mut().unwrap().frame = 1;
            paint.run("anim.camera.value_set", cx);
            assert!(paint.camera_value.is_none());
            assert_eq!(cx.history.depth(), depth);
        });
    }

    #[test]
    fn every_entry_is_of_the_group_with_a_real_icon() {
        for command in COMMANDS {
            assert_eq!(command.group, "anim", "{}", command.name);
            assert!(command.name.starts_with("anim."), "{}", command.name);
            assert!(
                sue_wm::icons::Icon::from_name(command.icon).is_some(),
                "{}: no icon called {:?}",
                command.name,
                command.icon
            );
        }
    }

    #[test]
    fn auto_actions_record_what_they_recorded() {
        // Every Animation command is recorded, as before the flags.
        for command in COMMANDS {
            assert!(command.flags.has(Flags::RECORDABLE), "{}", command.name);
            assert!(!command.flags.has(Flags::LEAVES_CANVAS), "{}", command.name);
        }
    }

    #[test]
    fn the_studio_finds_each_entry_by_its_name() {
        // `anim_command` runs an entry by its name before the registry
        // does; every name is the registry's too, with the same entry.
        let registry = super::super::registry();
        for command in COMMANDS {
            // A family is found by a name that goes past its prefix.
            let name = if command.flags.has(Flags::FAMILY) {
                format!("{}x", command.name)
            } else {
                command.name.to_owned()
            };
            let (found, _) = registry.find(&name).expect("registered");
            assert_eq!(found.label, command.label, "{}", command.name);
            assert!(
                std::ptr::fn_addr_eq(found.run, command.run),
                "{}",
                command.name
            );
        }
    }
}
