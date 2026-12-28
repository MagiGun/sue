//! Render ahead of the transport clock. A second compositor does the work
//! in slices. The playhead and speakers stay put until the first live tick.

use std::{sync::Arc, time::Duration};

use sue_core::{Arena, EntityId};
use sue_model::Sequence;
use sue_platform::{FormFactor, time::Instant};
use sue_wm::AppletContext;

use super::world;
use crate::anim;
use crate::composite::{Compositor, FrameView, PreparedFrame};
use crate::studio::SuePaint;

// A long or photographic shot can exceed the budget. Retain the prepared
// prefix and composite the rest normally. Never allocate by movie length.
const MAX_FRAMES: usize = 8192;
const DESKTOP: usize = 80 << 20;
const MOBILE: usize = 20 << 20;
const SLICE: Duration = Duration::from_millis(9);

pub(in crate::panels::timeline) struct Buffer {
    picture: EntityId,
    session: (Instant, u32),
    range: (u32, u32),
    size: [u32; 2],
    mode: world::Preview,
    step: u32,
    remaining: usize,
    renderer: Option<Box<Compositor>>,
    frames: Vec<Arc<PreparedFrame>>,
    // Set when a large frame takes several passes to draw.
    pending: bool,
}

impl Buffer {
    fn begin(
        picture: EntityId,
        session: (Instant, u32),
        range: (u32, u32),
        size: [u32; 2],
        mode: world::Preview,
        memory: usize,
    ) -> Option<Self> {
        let [width, height] = size;
        let bytes = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if bytes == 0 || range.1 < range.0 || bytes > memory {
            return None;
        }
        let mut renderer = Box::new(Compositor::new(picture));
        renderer.set_tile_memory(0);
        Some(Self {
            picture,
            session,
            range,
            size,
            mode,
            step: mode.step(size, &world::Quality::default()),
            remaining: memory,
            renderer: Some(renderer),
            frames: Vec::new(),
            pending: false,
        })
    }

    fn length(&self) -> usize {
        (self.range.1 - self.range.0) as usize + 1
    }

    fn frame(&self, at: u32) -> Option<&PreparedFrame> {
        let index = at.checked_sub(self.range.0)? as usize;
        self.frames.get(index).map(Arc::as_ref)
    }

    fn keep(&mut self, prepared: Arc<PreparedFrame>) -> bool {
        self.frames.push(prepared);
        self.frames.len() < self.length().min(MAX_FRAMES)
    }

    /// True while another pass is needed. Draw at most one changed frame
    /// per pass so a second press of Play can cancel expensive preparations.
    fn render(&mut self, arena: &Arena, sequence: &Sequence, palette: bool) -> bool {
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        let at = self.range.0 + self.frames.len() as u32;
        if !self.pending {
            let mut view = playback_view(arena, self.picture, sequence, at, self.step);
            view.palette_colors = palette;
            if renderer.view() == Some(&view)
                && let Some(held) = self.frames.last().cloned()
                && renderer.same_document(arena)
            {
                return self.keep(held);
            }
            renderer.set_palette_colors(palette);
            renderer.set_view(Some(view));
        }
        let [w, h] = self.size;
        renderer.sync_within(arena, [0, 0, w, h], 1, SLICE);
        if renderer.take_starved() || renderer.display().1 != self.size {
            return false;
        }
        self.pending = renderer.settling();
        if self.pending {
            return true;
        }
        let Some((frame, cost)) =
            renderer.prepare_frame(self.frames.last().map(Arc::as_ref), self.remaining)
        else {
            return false;
        };
        self.remaining = self.remaining.saturating_sub(cost);
        self.keep(Arc::new(frame))
    }
}

fn playback_view(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    at: u32,
    step: u32,
) -> FrameView {
    let mut view = anim::frame_view(arena, picture, at, None, None)
        .unwrap_or_else(|| anim::view_in(arena, picture, sequence, at, None));
    world::preview(arena, picture, &mut view, step);
    view
}

impl SuePaint {
    pub(crate) fn toggle_playback(&mut self, cx: &AppletContext<'_>) {
        self.stop_inactive_buffer();
        self.anim_ui.buffer = None;
        let Some(doc) = self.doc_mut() else {
            return;
        };
        if doc.playing.take().is_some() {
            return;
        }
        let picture = doc.picture;
        let session = (cx.view.now, doc.frame);
        doc.playing = Some(session);
        let arena = &cx.world.arena;
        if !anim::setup::Playback::of(arena, picture).render_first {
            return;
        }
        let size = arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size)
            .unwrap_or_default();
        let range = anim::setup::Settings::of(arena, picture).range(anim::length(arena, picture));
        let budget = if cx.view.form_factor == FormFactor::Desktop && !cfg!(target_arch = "wasm32")
        {
            DESKTOP
        } else {
            MOBILE
        };
        self.anim_ui.buffer = Buffer::begin(
            picture,
            session,
            range,
            size,
            self.anim_ui.preview_3d,
            budget,
        );
    }

    /// A buffer belongs to one picture and one Play press. Leaving its
    /// tab must not add time spent preparing or away to the old playhead.
    pub(super) fn stop_inactive_buffer(&mut self) {
        if self
            .anim_ui
            .buffer
            .as_ref()
            .is_some_and(|b| self.picture() != Some(b.picture))
            && let Some(buffer) = self.anim_ui.buffer.take()
            && let Some(doc) = self
                .docs
                .iter_mut()
                .find(|doc| doc.picture == buffer.picture)
            && doc.playing == Some(buffer.session)
        {
            doc.playing = None;
        }
    }

    pub(crate) fn stop_preparation(&mut self, now: Instant) {
        self.stop_inactive_buffer();
        if let Some(buffer) = self.anim_ui.buffer.take()
            && buffer.renderer.is_some()
            && let Some(doc) = self.doc_mut()
            && doc.picture == buffer.picture
            && doc.playing == Some(buffer.session)
        {
            doc.playing = Some((now, doc.frame));
        }
    }

    pub(in crate::panels::timeline) fn preparing_frames(&self) -> Option<(usize, usize)> {
        let buffer = self.anim_ui.buffer.as_ref()?;
        buffer.renderer.as_ref()?;
        Some((buffer.frames.len(), buffer.length()))
    }

    pub(super) fn buffered_step(&self) -> Option<u32> {
        let b = self.anim_ui.buffer.as_ref()?;
        let doc = self.doc()?;
        (doc.playing == Some(b.session) && b.frame(doc.frame).is_some()).then_some(b.step)
    }

    pub(super) fn prepare_playback(
        &mut self,
        cx: &AppletContext<'_>,
        ctx: &egui::Context,
        picture: EntityId,
        sequence: &Sequence,
        range: (u32, u32),
    ) -> bool {
        let Some(buffer) = &self.anim_ui.buffer else {
            return false;
        };
        if picture != buffer.picture
            || self.doc().and_then(|d| d.playing) != Some(buffer.session)
            || self.anim_ui.preview_3d != buffer.mode
            || range != buffer.range
            || !anim::setup::Playback::of(&cx.world.arena, picture).render_first
        {
            self.stop_preparation(cx.view.now);
            return false;
        }
        if buffer.renderer.is_none() {
            return false;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.anim_ui.buffer = None;
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            return false;
        }
        let palette = cx
            .rice()
            .get_bool(crate::commands::PALETTE_ON_CANVAS)
            .unwrap_or(false);
        let Some(buffer) = self.anim_ui.buffer.as_mut() else {
            return false;
        };
        if buffer.render(&cx.world.arena, sequence, palette) {
            return true;
        }
        buffer.renderer = None;
        buffer.session.0 = cx.view.now;
        let session = buffer.session;
        if buffer.frames.is_empty() {
            self.anim_ui.buffer = None;
        }
        if let Some(doc) = self.doc_mut() {
            doc.playing = Some(session);
        }
        false
    }

    pub(crate) fn show_buffered_frame(&mut self, index: usize, arena: &Arena) -> bool {
        if index != self.active {
            return false;
        }
        let Some(buffer) = &self.anim_ui.buffer else {
            return false;
        };
        if buffer.renderer.is_some() {
            return false;
        }
        let Some(doc) = self.docs.get_mut(index) else {
            return false;
        };
        if doc.playing != Some(buffer.session) || doc.picture != buffer.picture {
            return false;
        }
        let Some(frame) = buffer.frame(doc.frame) else {
            return false;
        };
        if doc.compositor.show_prepared(arena, frame) {
            return true;
        }
        // An edit, a changed palette or a transient overlay invalidates
        // this run. Never let stale pixels replace current work.
        self.anim_ui.buffer = None;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera, canvas::with_test_layers, doc};
    use sue_core::Time;

    #[test]
    fn prerender_waits_to_start_the_clock_and_cancels_cleanly() {
        let mut pixels = vec![0; 80 * 40 * 4];
        for (n, rgba) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            rgba.copy_from_slice(if n % 80 < 40 {
                &[232, 18, 87, 255]
            } else {
                &[11, 193, 126, 255]
            });
        }
        with_test_layers(vec![(pixels, false)], |paint, cx, ids| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 12, 12);
            assert!(SuePaint::apply(cx, timeline));
            let (make, cam) = camera::new_camera(&cx.world.arena, pic, Some(ids[0]));
            assert!(SuePaint::apply(cx, make));
            let nest = doc::set_folder(&cx.world.arena, ids[0], Some(cam)).unwrap();
            assert!(SuePaint::apply(cx, nest));
            let rate = anim::timeline(&cx.world.arena, pic).unwrap().rate;
            let zoom = camera::Camera {
                center: [56., 16.],
                scale: 2.,
                angle: 0.,
            };
            for (index, pose) in [(0, camera::Camera::still([80, 40])), (7, zoom)] {
                let edit = camera::key(&cx.world.arena, cam, Time::from_frames(index, rate), pose);
                assert!(SuePaint::apply(cx, edit));
            }
            let settings = anim::setup::Playback {
                render_first: true,
                render_camera: true,
                ..Default::default()
            };
            assert!(SuePaint::apply(cx, settings.apply(pic)));
            paint.timeline_on = true;
            paint.doc_mut().unwrap().layer = Some(cam);
            paint.go_to_frame(&cx.world.arena, 0);
            let ctx = egui::Context::default();
            paint.animate(cx, &ctx, None);
            paint.toggle_playback(cx);
            assert_eq!(paint.preparing_frames(), Some((0, 12)));
            cx.view.now += Duration::from_secs(2);
            paint.animate(cx, &ctx, None);
            assert!(paint.preparing_frames().is_some());
            assert!(paint.anim_ui.clock.is_none());
            assert_eq!(paint.doc().unwrap().frame, 0);
            paint.toggle_playback(cx);
            assert!(paint.preparing_frames().is_none());
            assert!(paint.doc().unwrap().playing.is_none());
            let active = paint.active;
            paint.toggle_playback(cx);
            assert!(paint.preparing_frames().is_some());
            paint.docs.push(crate::studio::Doc::new(EntityId::new()));
            paint.active = paint.docs.len() - 1;
            cx.view.now += Duration::from_secs(12);
            paint.animate(cx, &ctx, None);
            assert!(paint.anim_ui.buffer.is_none());
            assert!(paint.docs[active].playing.is_none());
            paint.active = active;
            paint.docs.pop();
            paint.animate(cx, &ctx, None);
            assert_eq!(paint.doc().unwrap().frame, 0);
            paint.toggle_playback(cx);
            for _ in 0..64 {
                if paint.preparing_frames().is_none() {
                    break;
                }
                cx.view.now += Duration::from_millis(231);
                paint.animate(cx, &ctx, None);
                assert_eq!(paint.doc().unwrap().frame, 0);
            }
            assert!(paint.preparing_frames().is_none());
            assert_eq!(paint.doc().unwrap().playing, Some((cx.view.now, 0)));
            assert_eq!(paint.anim_ui.buffer.as_ref().unwrap().frames.len(), 12);
            let active = paint.active;
            assert!(paint.show_buffered_frame(active, &cx.world.arena));
            let first = paint.doc().unwrap().compositor.display().0.to_vec();
            cx.view.now += Duration::from_millis(587);
            paint.animate(cx, &ctx, None);
            assert_eq!(paint.doc().unwrap().frame, 7);
            assert!(paint.show_buffered_frame(active, &cx.world.arena));
            let mut reference = Compositor::new(pic);
            reference.set_view(anim::frame_view(&cx.world.arena, pic, 7, None, Some(true)));
            reference.sync(&cx.world.arena);
            assert_ne!(reference.display().0, first);
            assert_eq!(
                paint.doc().unwrap().compositor.display().0,
                reference.display().0
            );
            paint.go_to_frame(&cx.world.arena, 2);
            paint.animate(cx, &ctx, None);
            assert!(paint.anim_ui.buffer.is_none());
            assert_eq!(paint.doc().unwrap().frame, 2);
        });
    }

    #[test]
    fn prerender_is_bounded_shares_holds_and_tolerates_a_small_budget() {
        with_test_layers(vec![(vec![128; 80 * 40 * 4], false)], |paint, cx, _| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 24, 24);
            assert!(SuePaint::apply(cx, timeline));
            let mode = world::Preview::Full;
            let now = (cx.view.now, 0);
            assert!(Buffer::begin(pic, now, (0, 20), [8192, 8192], mode, MOBILE).is_none());
            let arena = &cx.world.arena;
            let seq = anim::timeline(arena, pic).unwrap();
            let mut b = Buffer::begin(pic, now, (3, 7), [80, 40], mode, MOBILE).unwrap();
            for _ in 0..12 {
                if !b.render(arena, seq, false) {
                    break;
                }
            }
            assert_eq!(b.frames.len(), 5);
            assert!(b.frame(2).is_none() && b.frame(8).is_none());
            assert!(Arc::ptr_eq(&b.frames[0], &b.frames[4]));
            let mut tiny = Buffer::begin(pic, now, (3, 7), [80, 40], mode, MOBILE).unwrap();
            tiny.remaining = 1;
            assert!(!tiny.render(arena, seq, false));
            assert!(tiny.frames.is_empty());
        });
    }
}
