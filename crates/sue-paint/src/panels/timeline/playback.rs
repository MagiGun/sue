//! The timeline in the studio: the cel being drawn, the frame shown,
//! playing with its sound, and the light table's file.

pub(super) mod every;
pub(super) mod prepare;
pub(super) mod target;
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
        if let Some(cel) = self.locked_cel(arena) {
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

    /// Makes a new animation of `frames` frames at `rate`: a picture with a
    /// timeline whose first folder shows its first layer, renamed `1`.
    pub(crate) fn make_animation(
        &mut self,
        cx: &mut AppletContext<'_>,
        spec: &NewPicture,
        frames: u32,
        rate: sue_core::Rate,
    ) {
        if !Self::check_timeline_length(cx, frames) {
            return;
        }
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
        let timeline = anim::new_timeline_at_rate(&cx.world.arena, picture, rate, frames);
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
            self.show_timeline();
        }
    }

    /// Only Object works with a camera frame. Select layer, Light table
    /// and Edit timeline still use their own settings on a camera track.
    pub(crate) fn object_camera(&self, arena: &sue_core::Arena) -> Option<EntityId> {
        let sub = self.toolbox.current();
        if sub.tool != crate::tools::Tool::Operation
            || sub.mode != 0
            || sub.objects & crate::tools::PICKS_CAMERA == 0
        {
            return None;
        }
        self.camera_folder(arena)
    }

    /// Canvas, overlay and hit testing must agree on whether the frame
    /// being edited is visible. Playback never has editable handles.
    pub(crate) fn camera_guides(&self, arena: &sue_core::Arena) -> Option<EntityId> {
        if self.doc()?.playing.is_some() {
            return None;
        }
        self.object_camera(arena)
            .filter(|folder| self.anim_ui.camera_preview != Some(*folder))
    }

    /// Apply the paused display mode to just the selected folder. This
    /// also previews a number being dragged in Tool Property before its
    /// key is committed. Other cameras keep their own frame samples.
    fn display_camera(&self, arena: &sue_core::Arena, view: &mut crate::composite::FrameView) {
        if let Some(folder) = self.camera_guides(arena) {
            // Keep the animated fade visible beneath the field guides.
            view.cameras.retain(|(id, _)| *id != folder);
            return;
        }
        let Some(folder) = self.anim_ui.camera_preview else {
            return;
        };
        if self.camera_pending.is_none() && view.cameras.iter().any(|(id, _)| *id == folder) {
            // Render 2D Camera already supplied the authored view.
            return;
        }
        let Some(size) = self
            .picture()
            .and_then(|id| arena.get_by_id(id).ok())
            .and_then(sue_model::picture::size)
        else {
            return;
        };
        let camera = self.camera_now(arena, folder);
        view.cameras.retain(|(id, _)| *id != folder);
        view.cameras.push((folder, camera.map(size)));
        let (frame, time) = self.frame_time(arena);
        let opacity = match self.camera_value {
            Some((id, at, crate::camera::OPACITY, value)) if id == folder && at == frame => {
                Some(value as f32)
            }
            _ => crate::camera::Camera::opacity(arena, folder, time),
        };
        if let Some(alpha) = opacity {
            view.opacities.retain(|(id, _)| *id != folder);
            view.opacities.push((folder, alpha));
        }
    }

    /// Compare the camera maps before replacing the view so a change of
    /// framing alone can repaint a saved picture without marking it dirty.
    /// So can a movie's picture that was still being decoded.
    fn set_animation_view(
        &mut self,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        mut view: Option<crate::composite::FrameView>,
    ) -> bool {
        // A frame rendered ahead has its movies' pictures already.
        let ahead = self.buffered_step().is_some();
        if let Some(view) = view.as_mut().filter(|view| !view.movies.is_empty())
            && !ahead
        {
            let playing = self.doc().is_some_and(|doc| doc.playing.is_some());
            let next = if playing { 8 } else { 2 };
            if crate::movie::resolve(&cx.world.arena, view, next) {
                ctx.request_repaint_after(std::time::Duration::from_millis(15));
            }
            for trouble in crate::movie::take_trouble() {
                cx.fail(trouble);
            }
        }
        if let Some(sheet) = self.review_shown(&cx.world.arena) {
            view.get_or_insert_default().review = Some(sheet);
        }
        let Some(doc) = self.doc_mut() else {
            return false;
        };
        let before = doc
            .compositor
            .view()
            .map(|v| (v.cameras.as_slice(), v.movies.as_slice(), v.review))
            .unwrap_or_default();
        let after = view
            .as_ref()
            .map(|v| (v.cameras.as_slice(), v.movies.as_slice(), v.review))
            .unwrap_or_default();
        let reframed = before != after;
        doc.compositor.set_view(view);
        reframed
    }

    /// Play and show this frame's cels. Returns whether the 2D camera
    /// framing changed on the canvas.
    pub(crate) fn animate(
        &mut self,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        blend_preview: Option<(EntityId, sue_model::BlendMode)>,
    ) -> bool {
        self.stop_inactive_buffer();
        let now = cx.view.now;
        if self.anim_ui.camera_preview.is_some()
            && self.anim_ui.camera_preview != self.object_camera(&cx.world.arena)
        {
            self.anim_ui.camera_preview = None;
        }
        if let Some((folder, frame, _)) = self.camera_pending
            && (self.writable_camera(&cx.world.arena) != Some(folder)
                || self.doc().is_none_or(|doc| doc.frame != frame))
        {
            self.discard_camera_edit();
        }
        if self.doc().is_some_and(|doc| doc.cel_lock.is_some())
            && self.locked_cel(&cx.world.arena).is_none()
        {
            self.clear_cel_lock();
        }
        self.anim_ui.cels.next_frame();
        self.sound_export_ui(cx, ctx);
        // The effect dialog scrubs its own frame. Keep the actual playhead
        // and every cel, layer and camera key untouched until acceptance.
        if let Some(view) = self.timeline_fx_preview(&cx.world.arena) {
            self.anim_ui.sound.reset(cx);
            return self.set_animation_view(cx, ctx, Some(view));
        }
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
            if self.anim_ui.camera_preview.is_some() {
                self.display_camera(&cx.world.arena, still.get_or_insert_default());
            }
            if blend_preview.is_some() {
                still.get_or_insert_default().blend_preview = blend_preview;
            }
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            self.anim_ui.sound.reset(cx);
            self.anim_ui.peaks.clear();
            self.anim_ui.buffer = None;
            self.anim_ui.every = None;
            return self.set_animation_view(cx, ctx, still);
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
        if self.prepare_playback(cx, ctx, picture, sequence, range) {
            self.anim_ui.clock = None;
            self.anim_ui.every = None;
            self.anim_ui.measured = 0.0;
            self.anim_ui.sound.reset(cx);
            ctx.request_repaint();
            return false;
        }
        let mut silent = false;
        if let Some(doc) = self.docs.get_mut(self.active)
            && let Some(session) = doc.playing
        {
            let frame = if anim::setup::Playback::of(&cx.world.arena, picture).real_time {
                // A switch back (including Undo) starts sound and the wall
                // clock at the drawing reached, without catching up a stall.
                let (started, from) = if self
                    .anim_ui
                    .every
                    .take()
                    .is_some_and(|clock| clock.belongs_to(doc.gpu_key, session))
                {
                    let resume = (now, doc.frame);
                    doc.playing = Some(resume);
                    resume
                } else {
                    session
                };
                let at = Cursor::at(
                    now.saturating_duration_since(started),
                    from,
                    range,
                    sequence.rate,
                );
                if !looping && at.lap > 0 {
                    doc.playing = None;
                    range.1
                } else {
                    cursor = Some((started, at));
                    at.frame
                }
            } else {
                silent = true;
                let run = every::Run {
                    tab: doc.gpu_key,
                    session,
                    range,
                    rate: sequence.rate,
                };
                run.frame(
                    &mut self.anim_ui.every,
                    doc.frame,
                    now,
                    looping,
                    ctx.current_pass_index() == 0,
                )
                .unwrap_or_else(|| {
                    doc.playing = None;
                    range.1
                })
            };
            if frame != doc.frame {
                self.play_frame(&cx.world.arena, frame);
            }
            self.measure_playback(now, frame, sequence.rate.as_f64());
            ctx.request_repaint();
        } else {
            self.anim_ui.clock = None;
            self.anim_ui.every = None;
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
        let general_opacity = self.general_opacity;
        let opacity = self.light_opacity;
        let light_color = self
            .light_color
            .then_some(self.light_tint.map(|channel| f32::from(channel) / 255.0));
        let arena = &cx.world.arena;
        // Check Cel Motion and Check Surrounding Cels by Key Input:
        // another frame shows a moment, the playhead staying where it is.
        let peeked = self.peek_frame(now, sequence, ctx);
        // Show Edited Cel Only: the cel being drawn shows in its folder
        // in place of the frame's.
        let edited_only = if peeked.is_some() {
            None
        } else if self.edited_cel_only {
            self.editing_cel(arena)
        } else {
            self.displayed_lock(arena)
        };
        let actor_preview = self.preview_figure(arena);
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
        let preview_step = self
            .anim_ui
            .preview_3d
            .step(size_now, &self.anim_ui.world_quality);
        let preview_step = self.buffered_step().unwrap_or(preview_step);
        let mut reframed = false;
        if let Some(doc) = self.doc() {
            let playing = doc.playing.is_some();
            let shown = peeked.unwrap_or(doc.frame);
            let onion = (onion && !playing && peeked.is_none()).then_some(&settings);
            // The frame as it plays: layer keyframes, clips and folder
            // cels, with onion skin while it stands still.
            // Playback always uses Render 2D Camera, even with Object
            // selected. Display mode only changes the paused canvas.
            let mut view = anim::frame_view(arena, doc.picture, shown, onion, None)
                .unwrap_or_else(|| anim::view_in(arena, doc.picture, sequence, shown, onion));
            view.blend_preview = blend_preview;
            if playing {
                world::preview(arena, doc.picture, &mut view, preview_step);
            }
            if !playing && peeked.is_none() {
                self.display_camera(arena, &mut view);
                view.world_edit = world_edit;
                if let Some((layer, sample)) = actor_preview {
                    view.figures.retain(|(id, _)| *id != layer);
                    view.figures.push((layer, sample));
                    world::preview_actor(arena, &mut view, layer);
                }
                view.world_guide = world_guide;
                view.world_place = world_place;
                if let Some(light) = self.world_light_preview(arena) {
                    view.world_lights.push(light);
                }
            }
            // The live 3D preview already uses the camera at the playhead.
            // Do not draw over the drag with the last committed key.
            if let Some((layer, camera)) = camera_preview {
                view.views_3d.retain(|(id, _)| *id != layer);
                view.views_3d.push((layer, camera));
                // A member light drag redraws the World camera, whose
                // own preview scale is separate from the model's lens.
                if view.world_edit != Some(layer)
                    && crate::three::world::owner(arena, layer).is_some()
                {
                    world::preview_actor(arena, &mut view, layer);
                }
            } else if let Some(layer) = preview {
                view.views_3d.retain(|(id, _)| *id != layer);
            }
            if !playing && let Some(cel) = edited_only {
                target::show_target(arena, doc.picture, &mut view, cel);
            }
            if !playing && peeked.is_none() {
                let (traced, general) = self.visible_light_tables(arena, size_now);
                view = view
                    .with_light_folders(arena, doc.picture, &general, general_opacity, light_color)
                    .with_light_folders(arena, doc.picture, &traced, opacity, light_color);
            }
            crate::studio::saw_view(crate::studio::ViewSeen {
                frame: shown,
                hidden: view.hidden.clone(),
            });
            reframed = self.set_animation_view(cx, ctx, Some(view));
        }
        if let Some(doc) = self.doc() {
            let current = (doc.picture, doc.frame);
            if silent {
                self.anim_ui.sound.silence(cx, current);
            } else {
                self.anim_ui
                    .sound
                    .sync(cx, current, cursor, self.anim_ui.scrub);
            }
        }
        reframed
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
            self.pick_light(Some((
                crate::panels::cels::Table {
                    from: cel,
                    general: false,
                },
                layer,
            )));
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
