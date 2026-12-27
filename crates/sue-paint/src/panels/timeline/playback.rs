//! The timeline in the studio: the cel being drawn, the frame shown,
//! playing with its sound, and the light table's file.

pub(super) mod world;

use std::path::Path;

use sue_core::EntityId;
use sue_core::txn::{Rename, SetProperty};
use sue_model::Sequence;
use sue_wm::AppletContext;

use super::{Edit, preview_audio::Cursor};
use crate::anim;
use crate::doc::{self, NewPicture};
use crate::studio::SuePaint;

impl SuePaint {
    /// The cel being drawn: the one the current folder shows at the
    /// current frame.
    pub(crate) fn editing_cel(&self, arena: &sue_core::Arena) -> Option<EntityId> {
        // A locked cel stays the one being drawn on every frame.
        if let Some(cel) = self.cel_lock.filter(|cel| arena.get_by_id(*cel).is_ok()) {
            return Some(cel);
        }
        let doc = self.doc()?;
        let sequence = anim::timeline(arena, doc.picture)?;
        let track = sequence
            .tracks
            .get(doc.track)
            .filter(|track| track.kind == anim::CELS)?;
        anim::cel_at(track, sequence.rate, doc.frame)
    }

    /// The animation folder a new cel goes into: the one picked in the
    /// Layer palette (or the one the picked cel is in), else the one of
    /// the timeline's current track `track`, else the first.
    pub(crate) fn cel_target(
        &self,
        arena: &sue_core::Arena,
        sequence: &Sequence,
        track: usize,
    ) -> Option<EntityId> {
        let of_track = |index: usize| {
            sequence
                .tracks
                .get(index)
                .and_then(anim::track_folder)
                .filter(|folder| anim::is_animation_folder(arena, *folder))
        };
        self.layer()
            .and_then(|layer| {
                if anim::is_animation_folder(arena, layer) {
                    Some(layer)
                } else {
                    anim::cel_folder(arena, layer)
                }
            })
            .filter(|folder| anim::track_of(sequence, *folder).is_some())
            .or_else(|| of_track(track))
            .or_else(|| anim::folders(sequence).into_iter().find_map(of_track))
    }

    /// Borrow the live tracks for repaint, playback and scrubbing. Clone
    /// only for commands that keep the timeline while editing the arena.
    pub(super) fn current_timeline<'a>(
        &self,
        arena: &'a sue_core::Arena,
    ) -> Option<(EntityId, &'a Sequence, u32)> {
        let picture = self.picture()?;
        let sequence = anim::timeline(arena, picture)?;
        Some((picture, sequence, anim::length(arena, picture)))
    }

    pub(crate) fn timeline_here(
        &self,
        arena: &sue_core::Arena,
    ) -> Option<(EntityId, Sequence, u32)> {
        let (picture, sequence, length) = self.current_timeline(arena)?;
        Some((picture, sequence.clone(), length))
    }

    /// Makes a new animation of `frames` frames at `fps`: a picture with a
    /// timeline whose first folder shows its first layer, renamed `1`.
    pub(crate) fn make_animation(
        &mut self,
        cx: &mut AppletContext<'_>,
        spec: &NewPicture,
        frames: u32,
        fps: u32,
    ) {
        let (edit, picture) = match doc::create(spec) {
            Ok(made) => made,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        if !Self::apply(cx, edit) {
            return;
        }
        let timeline = anim::new_timeline(&cx.world.arena, picture, fps, frames);
        if Self::apply(cx, timeline) {
            self.activate(&cx.world.arena, picture);
            // The first layer becomes cel 1, in the animation folder.
            if let Some(layer) = doc::layers(&cx.world.arena, picture)
                .into_iter()
                .rev()
                .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
                && let Some((_, sequence, length)) = self.timeline_here(&cx.world.arena)
            {
                let mut edit = Edit::new(tr!("name-cel")).then(Rename::new(layer.id, "1"));
                if let Some(folder) = sequence.tracks.first().and_then(anim::track_folder)
                    && let Some(into) = anim::set_folder(&cx.world.arena, layer.id, Some(folder))
                {
                    edit = edit.then(into);
                }
                let sequence = anim::assign(&sequence, 0, 0, Some(layer.id), picture, length);
                Self::apply(
                    cx,
                    edit.then(sue_core::txn::SetExtension::set(picture, sequence)),
                );
                if let Some(doc) = self.doc_mut() {
                    doc.layer = Some(layer.id);
                    doc.track = 0;
                }
            }
            // Every other layer (the paper) has a track too, as Clip
            // Studio Paint's timeline lists every layer.
            if let Some(tracks) = anim::setup::give_every_layer_a_track(&cx.world.arena, picture) {
                Self::apply(cx, tracks);
            }
        }
    }

    /// Moves to `frame` (wrapped into the timeline) and makes the cel it
    /// shows in the current folder the current layer (in a folder cel, a
    /// layer of it: see [`drawn_in`]).
    pub(crate) fn go_to_frame(&mut self, arena: &sue_core::Arena, frame: i64) {
        let Some((picture, sequence, length)) = self.current_timeline(arena) else {
            return;
        };
        let frame = frame.rem_euclid(i64::from(length)) as u32;
        if self.world_stroke_active() {
            return;
        }
        let exposure = if self.timeline_on { frame } else { 0 };
        let Some(doc) = self.doc_mut() else {
            return;
        };
        doc.frame = frame;
        doc.track = doc.track.min(sequence.tracks.len().saturating_sub(1));
        // In a projected track the keys act on the folder while the pen
        // edits the exposed raster. Never keep writing to a previous cel.
        if let Some(layer) = doc.layer {
            let folder = crate::three::world::member(arena, layer);
            if crate::anim::is_animation_folder(arena, folder)
                && crate::three::world::owner(arena, folder).is_some()
            {
                let held = crate::three::world::cels::held(arena, picture, folder, exposure);
                doc.layer = Some(held.unwrap_or(folder));
                if doc.layer != Some(layer) {
                    doc.picked.clear();
                    doc.mask_edit = false;
                    if self.extras.world.projected == Some(layer) {
                        self.extras.world.projected = Some(held.unwrap_or(folder));
                        self.extras.world.ink_map = None;
                    }
                }
                return;
            }
        }
        // A camera, or a layer or folder moved by its keyframes, stays
        // picked from frame to frame, so the Object tool keys it on each
        // (as in Clip Studio Paint). Else the cel shown becomes the
        // current layer while the current layer is in that track's folder
        // (or none is): a layer picked outside it, a 2D camera folder
        // say, stays picked as the frame moves.
        let keyed = doc.layer.is_some_and(|layer| {
            crate::camera::is_camera(arena, layer)
                || arena.get_by_id(layer).is_ok_and(anim::motion::keyframes_on)
        });
        let on_track = |layer: EntityId| {
            anim::track_folder(&sequence.tracks[doc.track]).is_some_and(|folder| {
                layer == folder || doc::members(arena, picture, folder).contains(&layer)
            })
        };
        if !keyed
            && let Some(track) = sequence.tracks.get(doc.track)
            && track.kind == anim::CELS
            && let Some(cel) = anim::cel_at(track, sequence.rate, frame)
            && doc.layer.is_none_or(on_track)
        {
            doc.layer = Some(drawn_in(arena, picture, cel, doc.layer));
        }
    }

    /// Keeps the shown frame up to date: plays, and tells the compositor
    /// which cels this frame shows.
    pub(crate) fn animate(
        &mut self,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        blend_preview: Option<(EntityId, sue_model::BlendMode)>,
    ) {
        let now = cx.view.now;
        self.anim_ui.cels.next_frame();
        self.sound_export_ui(cx, ctx);
        // An older project's cels go into their animation folders once a
        // session (undo takes that back and it stays back).
        if let Some(picture) = self.picture()
            && self.gathered.insert(picture)
            && let Some(edit) = anim::gather(&cx.world.arena, picture)
        {
            Self::apply(cx, edit);
        }
        // The timeline's current track follows the layer picked: an
        // animation folder or one of its cels.
        let timeline = self.current_timeline(&cx.world.arena);
        if let Some((_, sequence, _)) = timeline
            && let Some(layer) = self.layer()
            && let Some(track) = anim::track_for_layer(&cx.world.arena, sequence, layer)
            && let Some(doc) = self.doc_mut()
        {
            doc.track = track;
        }
        let Some((picture, sequence, length)) = timeline.filter(|_| self.timeline_on) else {
            self.cel_peek = None;
            let mut still = self.static_world_view(&cx.world.arena);
            if blend_preview.is_some() {
                still.get_or_insert_default().blend_preview = blend_preview;
            }
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
                doc.compositor.set_view(still);
            }
            self.anim_ui.sound.reset(cx);
            self.anim_ui.peaks.clear();
            return;
        };
        let looping = self.looping;
        let onion = self.onion;
        // Playback runs over the playback range (its markers on the
        // ruler), from the frame it started on.
        let range = anim::setup::Settings::of(&cx.world.arena, picture).range(length);
        let mut cursor = None;
        // Keep the projection and the destination key at the press frame.
        if (self.dragging_3d()
            || self.world_stroke_active()
            || matches!(self.gesture, Some(crate::studio::Gesture::World(_))))
            && let Some(doc) = self.doc_mut()
        {
            doc.playing = None;
        }
        if let Some(doc) = self.doc_mut()
            && let Some((started, from)) = doc.playing
        {
            let at = Cursor::at(
                now.saturating_duration_since(started),
                from,
                range,
                sequence.rate,
            );
            let frame = if !looping && at.lap > 0 {
                doc.playing = None;
                range.1
            } else {
                cursor = Some((started, at));
                at.frame
            };
            if frame != doc.frame {
                self.go_to_frame(&cx.world.arena, i64::from(frame));
            }
            self.measure_playback(now, frame, sequence.rate.as_f64());
            ctx.request_repaint();
        } else {
            self.anim_ui.clock = None;
            self.anim_ui.measured = 0.0;
            self.anim_ui.world_quality = world::Quality::default();
        }
        let settings = self
            .picture()
            .map(|picture| anim::Onion::of(&cx.world.arena, picture))
            .unwrap_or_default();
        // The light table of the cel being drawn, and the general one.
        let size_now = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .and_then(sue_model::picture::size)
            .unwrap_or([0, 0]);
        let traced = if self.light_table && self.light_cel {
            self.editing_cel(&cx.world.arena)
                .map(|cel| anim::traced_on(&cx.world.arena, cel, anim::LIGHT_TABLE, size_now))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let general = match self.picture() {
            Some(picture) if self.light_table && self.light_general => anim::traced_on(
                &cx.world.arena,
                picture,
                anim::GENERAL_LIGHT_TABLE,
                size_now,
            ),
            _ => Vec::new(),
        };
        // An entry's opacity shows at once while its slider is held.
        let held = |table: crate::panels::cels::Table, mut traced: Vec<anim::Traced>| {
            for one in &mut traced {
                one.opacity = self.anim_ui.cels.opacity(table, one.layer, one.opacity);
            }
            traced
        };
        let traced = match self.editing_cel(&cx.world.arena) {
            Some(cel) => held(
                crate::panels::cels::Table {
                    from: cel,
                    general: false,
                },
                traced,
            ),
            None => traced,
        };
        let general = match self.picture() {
            Some(picture) => held(
                crate::panels::cels::Table {
                    from: picture,
                    general: true,
                },
                general,
            ),
            None => general,
        };
        let general_opacity = self.general_opacity;
        let opacity = self.light_opacity;
        let light_color = self
            .light_color
            .then_some(self.light_tint.map(|channel| f32::from(channel) / 255.0));
        // The camera folders at the frame shown.
        let (arena, picture) = (&cx.world.arena, self.picture());
        let size = picture
            .and_then(|picture| arena.get_by_id(picture).ok())
            .and_then(sue_model::picture::size)
            .unwrap_or([0, 0]);
        let rate = sequence.rate;
        // The camera being set up shows its layers as they are, with its
        // frame over them, as in Clip Studio Paint.
        let editing = (self.toolbox.tool() == crate::tools::Tool::Operation)
            .then(|| self.camera_folder(arena))
            .flatten();
        // Playback Settings, Render 2D Camera off: the whole canvas, the
        // cameras' frames over it.
        let render_camera =
            picture.is_some_and(|picture| anim::setup::Playback::of(arena, picture).render_camera);
        let cameras_at = |frame: u32| {
            picture
                .filter(|_| render_camera)
                .map_or_else(Vec::new, |picture| {
                    let mut views = crate::camera::views(
                        arena,
                        picture,
                        Some(crate::camera::time_of(frame, rate)),
                        size,
                    );
                    views.retain(|(folder, _)| Some(*folder) != editing);
                    views
                })
        };
        // Check Cel Motion and Check Surrounding Cels by Key Input:
        // another frame shows a moment, the playhead staying where it is.
        let peeked = self.peek_frame(now, sequence, ctx);
        // Show Edited Cel Only: the cel being drawn shows in its folder
        // in place of the frame's.
        let edited_only = (self.edited_cel_only && peeked.is_none())
            .then(|| self.editing_cel(arena))
            .flatten()
            .and_then(|cel| Some((cel, anim::cel_folder(arena, cel)?)))
            .zip(picture)
            .map(|((cel, folder), picture)| (cel, anim::cels(arena, picture, folder)));
        let preview = self
            .quick_shown
            .map(|(layer, _)| layer)
            .or(self.gpu_preview);
        let (world_edit, world_place) = self.world_canvas_state(arena);
        let camera_preview = self.preview_camera_3d(arena).or_else(|| {
            if peeked.is_some() || self.doc().is_some_and(|d| d.playing.is_some()) {
                None
            } else {
                self.world_preview_camera(arena, world_place)
            }
        });
        let world_guide = self.show_world_guide(arena, world_edit);
        let preview_step = self.anim_ui.world_quality.step(size);
        if let Some(doc) = self.doc_mut() {
            let playing = doc.playing.is_some();
            let shown = peeked.unwrap_or(doc.frame);
            let onion = (onion && !playing && peeked.is_none()).then_some(&settings);
            // The frame as it plays: layer keyframes, clips and folder
            // cels, with onion skin while it stands still.
            let mut view = anim::frame_view(arena, doc.picture, shown, onion, Some(false))
                .unwrap_or_else(|| anim::view_in(arena, doc.picture, sequence, shown, onion));
            view.cameras = cameras_at(shown);
            view.blend_preview = blend_preview;
            if playing {
                world::preview(arena, doc.picture, &mut view, preview_step);
            }
            if !playing && peeked.is_none() {
                view.world_edit = world_edit;
                view.world_guide = world_guide;
                view.world_place = world_place;
            }
            // The live 3D preview already uses the camera at the playhead.
            // Do not draw over the drag with the last committed key.
            if let Some((layer, camera)) = camera_preview {
                view.views_3d.retain(|(id, _)| *id != layer);
                view.views_3d.push((layer, camera));
            } else if let Some(layer) = preview {
                view.views_3d.retain(|(id, _)| *id != layer);
            }
            if !playing && let Some((cel, cels)) = &edited_only {
                for other in cels {
                    if other == cel {
                        view.hidden.remove(other);
                    } else {
                        view.hidden.insert(*other);
                    }
                }
            }
            if !playing && peeked.is_none() {
                view = view
                    .with_light_table(&traced, opacity, light_color)
                    .with_light_table(&general, general_opacity, light_color);
            }
            crate::studio::saw_view(crate::studio::ViewSeen {
                frame: shown,
                hidden: view.hidden.clone(),
            });
            doc.compositor.set_view(Some(view));
        }
        if let Some(doc) = self.doc() {
            let current = (doc.picture, doc.frame);
            self.anim_ui
                .sound
                .sync(cx, current, cursor, self.anim_ui.scrub);
        }
    }

    /// When the number keys belong to the surrounding cel preview.
    pub(crate) fn checking_cels(&self) -> bool {
        matches!(
            self.cel_peek,
            Some(CelPeek::Surrounding { active: true, .. })
        )
    }

    /// The frame Check Cel Motion or Check Surrounding Cels by Key Input
    /// shows now in place of the playhead's, while it lasts; the look
    /// ends when the playhead moves or playback starts.
    fn peek_frame(
        &mut self,
        now: sue_platform::time::Instant,
        sequence: &Sequence,
        ctx: &egui::Context,
    ) -> Option<u32> {
        let doc = self.doc()?;
        let origin = (doc.picture, doc.track, doc.frame);
        if doc.playing.is_some() || !self.ready {
            self.cel_peek = None;
            return None;
        }
        match self.cel_peek.as_mut()? {
            CelPeek::Motion {
                from,
                frames,
                started,
            } if *from == origin.2 => {
                let gone = now.saturating_duration_since(*started).as_secs_f64();
                if let Some(&frame) = frames.get((gone * anim::fps(sequence)) as usize) {
                    ctx.request_repaint();
                    return Some(frame);
                }
            }
            CelPeek::Surrounding {
                source,
                previous,
                next,
                held,
                active,
            } if *source == origin
                && self.dialog.is_none()
                && !self.files.dialog_open()
                && !ctx.text_edit_focused()
                && ctx.input(|i| {
                    i.focused
                        && !i
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::WindowFocused(false)))
                }) =>
            {
                // This runs before the studio's normal shortcut handling.
                // Keep consuming auto-repeat after Esc until the held
                // keys lift, then give the number shortcuts back.
                ctx.input_mut(|input| flip_keys(input, held, active));
                if *active || !held.is_empty() {
                    return match held.last() {
                        Some(egui::Key::Num2) if *active => *previous,
                        Some(egui::Key::Num1) if *active => *next,
                        _ => None,
                    };
                }
            }
            _ => {}
        }
        self.cel_peek = None;
        ctx.request_repaint();
        None
    }

    /// Select and register file: the picture at `path` on the cel's light
    /// table only, a layer that never shows in the picture itself.
    pub(crate) fn light_table_file(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(cel) = self.editing_cel(&cx.world.arena) else {
            return;
        };
        let before = self.layer();
        self.open_picked(cx, path, true);
        let Some(layer) = self.layer().filter(|layer| Some(*layer) != before) else {
            return;
        };
        let edit = anim::register(cel, layer)
            .then(SetProperty::new(layer, anim::ONLY, true))
            .then(SetProperty::new(layer, sue_model::picture::VISIBLE, false));
        if Self::apply(cx, edit) {
            self.light_table = true;
            self.light_cel = true;
        }
    }

    /// Measures how many frames a second playback reaches, for the bar's
    /// readout.
    fn measure_playback(&mut self, now: sue_platform::time::Instant, frame: u32, target: f64) {
        match self.anim_ui.clock {
            Some((since, seen)) if seen != frame => {
                let seconds = now.saturating_duration_since(since).as_secs_f64();
                if seconds > 0.0 {
                    self.anim_ui.world_quality.update(seconds, target);
                    // Count frames actually displayed, excluding skipped frames.
                    let fps = (1. / seconds).min(target);
                    // Smoothed, so the number does not flicker.
                    self.anim_ui.measured = if self.anim_ui.measured > 0.0 {
                        self.anim_ui.measured * 0.8 + fps * 0.2
                    } else {
                        fps
                    };
                }
                self.anim_ui.clock = Some((now, frame));
            }
            Some(_) => {}
            None => self.anim_ui.clock = Some((now, frame)),
        }
    }
}

/// Capture only plain number presses during a flip. The last key down
/// wins, and lifting it reveals the one still held underneath.
fn flip_keys(input: &mut egui::InputState, held: &mut Vec<egui::Key>, active: &mut bool) {
    use egui::{Event, Key};
    input.events.retain(|event| {
        let Event::Key {
            key,
            modifiers,
            pressed,
            repeat,
            ..
        } = event
        else {
            return true;
        };
        if *key == Key::Escape && *pressed && *active {
            *active = false;
            return false;
        }
        if !matches!(key, Key::Num1 | Key::Num2)
            || !(held.contains(key) || (*active && modifiers.is_none()))
        {
            return true;
        }
        if !*pressed {
            held.retain(|down| down != key);
        } else if !*repeat && !held.contains(key) {
            held.push(*key);
        }
        false
    });
    held.retain(|key| input.key_down(*key));
}

/// A look at other frames while the playhead stays (Check Cel Motion by
/// Key Input, Check Surrounding Cels by Key Input).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CelPeek {
    Motion {
        from: u32,
        frames: Vec<u32>,
        started: sue_platform::time::Instant,
    },
    Surrounding {
        source: (EntityId, usize, u32),
        previous: Option<u32>,
        next: Option<u32>,
        held: Vec<egui::Key>,
        active: bool,
    },
}

impl CelPeek {
    /// Check Cel Motion by Key Input from `frame` of `track`: the frames
    /// from the cel two cels before the one shown up to the frame before
    /// the playhead, played at the timeline's rate, so the drawing is
    /// seen moving into the one being drawn, as flipping paper does.
    /// `None` when no cel comes before.
    pub(crate) fn motion(
        track: &sue_model::Track,
        rate: sue_core::Rate,
        frame: u32,
        now: sue_platform::time::Instant,
    ) -> Option<Self> {
        let before: Vec<u32> = anim::keys(track, rate)
            .into_iter()
            .map(|(at, _)| at)
            .filter(|at| *at <= frame)
            .collect();
        // The key of the cel shown, and two before it.
        let start = *before.iter().rev().nth(2).or_else(|| before.first())?;
        let frames: Vec<u32> = (start..frame).collect();
        (!frames.is_empty()).then_some(Self::Motion {
            from: frame,
            frames,
            started: now,
        })
    }

    /// Check Surrounding Cels by Key Input from `frame` of `track`: the
    /// previous and next drawing, skipping blank keys. The key of a
    /// held drawing belongs to the current cel, never its predecessor.
    pub(crate) fn surrounding(
        sequence: &Sequence,
        picture: EntityId,
        track: usize,
        frame: u32,
    ) -> Option<Self> {
        let keys = anim::keys(sequence.tracks.get(track)?, sequence.rate);
        let end = keys.partition_point(|(at, _)| *at <= frame);
        let previous = keys[..end.saturating_sub(1)]
            .iter()
            .rev()
            .find(|(_, cel)| cel.is_some())
            .map(|(at, _)| *at);
        let next = keys[end..]
            .iter()
            .find(|(_, cel)| cel.is_some())
            .map(|(at, _)| *at);
        (previous.is_some() || next.is_some()).then_some(Self::Surrounding {
            source: (picture, track, frame),
            previous,
            next,
            held: Vec::new(),
            active: true,
        })
    }
}

/// Where drawing goes while `cel` shows: the cel itself, or, when the cel
/// is a folder (TR-1), the layer of it that was current already, else its
/// topmost layer that is no folder, so a folder cel is drawn into on its
/// own layers.
pub(crate) fn drawn_in(
    arena: &sue_core::Arena,
    picture: EntityId,
    cel: EntityId,
    current: Option<EntityId>,
) -> EntityId {
    if !doc::is_folder(arena, cel) {
        return cel;
    }
    let members = doc::members(arena, picture, cel);
    current
        .filter(|layer| members.contains(layer))
        .or_else(|| {
            members
                .iter()
                .rev()
                .copied()
                .find(|layer| !doc::is_folder(arena, *layer))
        })
        .unwrap_or(cel)
}
