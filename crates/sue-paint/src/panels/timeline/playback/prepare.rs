//! Render ahead of the transport clock. A second compositor does the work
//! in slices. The playhead and speakers stay put until the first live tick.

use std::{sync::Arc, time::Duration};

use sue_core::{Arena, EntityId, JobHandle, JobPool, Time};
use sue_model::Sequence;
use sue_platform::{FormFactor, time::Instant};
use sue_wm::AppletContext;

use super::world;
use crate::anim;
use crate::composite::{Compositor, FrameView, PreparedFrame, RenderOptions};
use crate::nodes;
use crate::studio::SuePaint;

// A long or photographic shot can exceed the budget. Retain the prepared
// prefix and composite the rest normally. Never allocate by movie length.
const MAX_FRAMES: usize = 8192;
const DESKTOP: usize = 80 << 20;
const MOBILE: usize = 20 << 20;
const SLICE: Duration = Duration::from_millis(9);
const MAX_HOLDS: usize = 16;
// Each distinct prepared frame is kept behind an Arc. Its value and
// all shared backing strips are charged by Compositor::prepare_frame.
const FRAME_LINK: usize = 2 * size_of::<usize>();

// The last slice may take longer than a frame. Drop the renderer then
// start the transport on the next repaint, with that repaint's timestamp.
enum Stage {
    Rendering(Box<Compositor>),
    Starting,
    Playing,
    Paused(u32),
}

// One bounded cache, owned by this tab. The arena revision also catches
// changes to hidden layers, linked sources, settings, undo and redo.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Inputs {
    tab: u64,
    revision: u64,
    palette: bool,
    budget: usize,
}

impl Inputs {
    fn read(cx: &AppletContext<'_>, tab: u64) -> Self {
        let desktop = cx.view.form_factor == FormFactor::Desktop && !cfg!(target_arch = "wasm32");
        Self {
            tab,
            revision: cx.world.arena.revision(),
            palette: cx
                .rice()
                .get_bool(crate::commands::PALETTE_ON_CANVAS)
                .unwrap_or(false),
            budget: if desktop { DESKTOP } else { MOBILE },
        }
    }
}

pub(in crate::panels::timeline) struct Buffer {
    picture: EntityId,
    session: (Instant, u32),
    range: (u32, u32),
    size: [u32; 2],
    mode: world::Preview,
    step: u32,
    remaining: usize,
    divisor: u32,
    stage: Stage,
    inputs: Option<Inputs>,
    frames: Vec<Arc<PreparedFrame>>,
    // Set when a large frame takes several passes to draw.
    pending: bool,
    // Frames show the Output of the node compositor.
    output: Option<Output>,
}

/// The Output of the node compositor, drawn beside the interface.
#[derive(Default)]
struct Output {
    /// The frame before, or the one that is being drawn.
    view: FrameView,
    kept: nodes::Kept,
    job: Option<JobHandle<(Vec<u8>, nodes::Kept)>>,
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
    }
}

impl Output {
    /// The pixels of the frame at a `scale`th of its size. `None` while it
    /// is being drawn.
    fn draw(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        scale: u32,
    ) -> Option<Result<Vec<u8>, sue_core::JobError>> {
        let job = self.job.get_or_insert_with(|| {
            static JOBS: std::sync::OnceLock<JobPool> = std::sync::OnceLock::new();
            // Shares every raster: a reference count, not a copy.
            let (arena, view) = (arena.clone(), self.view.clone());
            let mut kept = std::mem::take(&mut self.kept);
            JOBS.get_or_init(|| JobPool::new(1))
                .spawn("node-playback", move |job| {
                    let options = RenderOptions {
                        paper: true,
                        drafts: false,
                    };
                    let check = 1.0 / scale as f32;
                    let stop = || job.is_cancelled();
                    nodes::Renderer::new(&arena, picture, options)
                        .preview(&view, scale, check, &mut kept, &stop)
                        .map(|(pixels, _)| (pixels, kept))
                        .ok_or_else(String::new)
                })
        });
        let done = job.try_take()?;
        self.job = None;
        Some(done.map(|(pixels, kept)| {
            self.kept = kept;
            pixels
        }))
    }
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
        // Charge the index once, including entries for shared holds.
        // A timeline can be much longer than this bounded prefix.
        let count = ((range.1 - range.0) as usize)
            .saturating_add(1)
            .min(MAX_FRAMES);
        let mut frames = Vec::new();
        frames.try_reserve_exact(count).ok()?;
        let remaining = memory.checked_sub(frames.capacity() * size_of::<Arc<PreparedFrame>>())?;
        let renderer = Box::new(Compositor::for_playback(picture));
        Some(Self {
            picture,
            session,
            range,
            size,
            mode,
            step: mode.step(size, &world::Quality::default()),
            remaining,
            divisor: 1,
            stage: Stage::Rendering(renderer),
            inputs: None,
            frames,
            pending: false,
            output: None,
        })
    }

    fn length(&self) -> usize {
        (self.range.1 - self.range.0) as usize + 1
    }

    fn preparing(&self) -> bool {
        matches!(self.stage, Stage::Rendering(_) | Stage::Starting)
    }

    fn matches(&self, inputs: Inputs, mode: world::Preview, range: (u32, u32)) -> bool {
        self.inputs.is_none_or(|old| old == inputs) && self.mode == mode && self.range == range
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
        self.render_batch(arena, sequence, palette, Duration::from_millis(1))
    }

    fn render_batch(
        &mut self,
        arena: &Arena,
        sequence: &Sequence,
        palette: bool,
        hold_budget: Duration,
    ) -> bool {
        let limit = self.length().min(MAX_FRAMES);
        let Stage::Rendering(renderer) = &mut self.stage else {
            return false;
        };
        let drawing = self.output.as_ref().is_some_and(|out| out.job.is_some());
        if !self.pending && !drawing {
            let started = Instant::now();
            let first = self.frames.len();
            loop {
                let at = self.range.0 + self.frames.len() as u32;
                let mut view = playback_view(arena, self.picture, sequence, at, self.step);
                view.palette_colors = palette;
                let mut shown = FrameView::default();
                if self.output.is_some() {
                    shown = view.clone();
                    let time = Time::from_frames(at.into(), sequence.rate);
                    nodes::finish(arena, self.picture, Some(time), &mut shown);
                }
                // Sample every tick, including cameras and lighting on held
                // drawings. The arena cannot change during this short batch,
                // so equal views need one document check per pass.
                if renderer.view() == Some(&view)
                    && self
                        .output
                        .as_ref()
                        .is_none_or(|output| output.view.graph == shown.graph)
                    && let Some(held) = self.frames.last().cloned()
                    && (self.frames.len() != first || renderer.same_document(arena))
                {
                    self.frames.push(held);
                    if self.frames.len() >= limit {
                        return false;
                    }
                    if self.frames.len() - first >= MAX_HOLDS || started.elapsed() >= hold_budget {
                        return true;
                    }
                    continue;
                }
                // A movie's frame still being decoded: the next pass asks
                // again.
                if crate::movie::resolve(arena, &mut view, 8) {
                    return true;
                }
                if let Some(output) = &mut self.output {
                    shown.movies.clone_from(&view.movies);
                    output.view = shown;
                }
                renderer.set_palette_colors(palette);
                renderer.set_view(Some(view));
                break;
            }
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
        let before = self.frames.last().map(Arc::as_ref);
        let budget = self.remaining.saturating_sub(FRAME_LINK);
        let prepared = match &mut self.output {
            Some(output) if output.view.graph.is_some() => {
                // Half the size at most: it is there to be judged in motion.
                let scale = self.divisor.max(2);
                match output.draw(arena, self.picture, scale) {
                    None => return true,
                    Some(Err(_)) => None,
                    Some(Ok(pixels)) => renderer.prepare_output(&pixels, before, budget, scale),
                }
            }
            _ => renderer.prepare_preview(before, budget, self.divisor),
        };
        let Some((frame, cost)) = prepared else {
            return false;
        };
        self.remaining = self.remaining.saturating_sub(cost + FRAME_LINK);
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
        let Some(doc) = self.doc_mut() else {
            return;
        };
        let picture = doc.picture;
        let inputs = Inputs::read(cx, doc.gpu_key);
        let session = (cx.view.now, doc.frame);
        let prior = doc.playing.take();
        if prior.is_none() {
            doc.playing = Some(session);
        }
        let arena = &cx.world.arena;
        let settings = anim::setup::Playback::of(arena, picture);
        let enabled = settings.render_first;
        let range = anim::setup::Settings::of(arena, picture).range(anim::length(arena, picture));
        let mode = self.anim_ui.preview_3d;
        if let Some(buffer) = self.anim_ui.buffer.as_mut()
            && enabled
            && buffer.matches(inputs, mode, range)
        {
            match (&buffer.stage, prior) {
                (Stage::Playing, Some(old)) if old == buffer.session => {
                    buffer.stage = Stage::Paused(session.1);
                    return;
                }
                (Stage::Paused(frame), None) if *frame == session.1 => {
                    buffer.stage = Stage::Playing;
                    buffer.session = session;
                    return;
                }
                _ => {}
            }
        }
        // A second press during preparation cancels even a partial prefix.
        self.anim_ui.buffer = None;
        if prior.is_some() || !enabled {
            return;
        }
        let size = arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size)
            .unwrap_or_default();
        self.anim_ui.buffer = Buffer::begin(picture, session, range, size, mode, inputs.budget);
        if let Some(buffer) = self.anim_ui.buffer.as_mut() {
            buffer.inputs = Some(inputs);
            buffer.divisor = settings.preview_divisor;
            buffer.output = nodes::active(arena, picture).then(Output::default);
        }
    }

    /// Leaving the owning tab must not add time spent preparing or away
    /// to the old playhead.
    pub(super) fn stop_inactive_buffer(&mut self) {
        if self.anim_ui.buffer.as_ref().is_some_and(|b| {
            self.doc().is_none_or(|d| {
                d.picture != b.picture || b.inputs.is_some_and(|inputs| inputs.tab != d.gpu_key)
            })
        }) && let Some(buffer) = self.anim_ui.buffer.take()
            && let Some(doc) = self.docs.iter_mut().find(|doc| {
                doc.picture == buffer.picture && buffer.inputs.is_none_or(|s| s.tab == doc.gpu_key)
            })
            && doc.playing == Some(buffer.session)
        {
            doc.playing = None;
        }
    }

    pub(crate) fn stop_preparation(&mut self, now: Instant) {
        self.stop_inactive_buffer();
        if let Some(buffer) = self.anim_ui.buffer.take()
            && buffer.preparing()
            && let Some(doc) = self.doc_mut()
            && doc.picture == buffer.picture
            && doc.playing == Some(buffer.session)
        {
            doc.playing = Some((now, doc.frame));
        }
    }

    pub(in crate::panels::timeline) fn preparing_frames(&self) -> Option<(usize, usize)> {
        let buffer = self.anim_ui.buffer.as_ref()?;
        buffer
            .preparing()
            .then(|| (buffer.frames.len(), buffer.length()))
    }

    /// Visible only in the time readout's tooltip. A partial prefix can
    /// render at another size than the live fallback on the same shot.
    pub(in crate::panels::timeline) fn preview_details(&self) -> Option<String> {
        let b = self.anim_ui.buffer.as_ref()?;
        if b.preparing() || b.frames.is_empty() {
            return None;
        }
        let [w, h] = b.size.map(|side| side.div_ceil(b.divisor));
        let bytes = b.inputs?.budget.saturating_sub(b.remaining);
        Some(tr!(
            "prepared-preview-stats",
            frames = format!("{}/{}", b.frames.len(), b.length()),
            size = format!("{w} x {h}"),
            memory = format!("{:.1}", bytes as f64 / 1_048_576.)
        ))
    }

    pub(super) fn buffered_step(&self) -> Option<u32> {
        let b = self.anim_ui.buffer.as_ref()?;
        let doc = self.doc()?;
        (matches!(b.stage, Stage::Playing)
            && doc.playing == Some(b.session)
            && b.frame(doc.frame).is_some())
        .then_some(b.step)
    }

    pub(super) fn prepare_playback(
        &mut self,
        cx: &AppletContext<'_>,
        ctx: &egui::Context,
        picture: EntityId,
        sequence: &Sequence,
        range: (u32, u32),
    ) -> bool {
        let (Some(buffer), Some(doc)) = (&self.anim_ui.buffer, self.doc()) else {
            return false;
        };
        let inputs = Inputs::read(cx, doc.gpu_key);
        let active = match buffer.stage {
            Stage::Paused(frame) => doc.playing.is_none() && doc.frame == frame,
            _ => doc.playing == Some(buffer.session),
        };
        if picture != buffer.picture
            || !active
            || !buffer.matches(inputs, self.anim_ui.preview_3d, range)
            || !anim::setup::Playback::of(&cx.world.arena, picture).render_first
        {
            self.stop_preparation(cx.view.now);
            return false;
        }
        if !buffer.preparing() {
            return false;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.anim_ui.buffer = None;
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            return false;
        }
        let Some(buffer) = self.anim_ui.buffer.as_mut() else {
            return false;
        };
        if matches!(buffer.stage, Stage::Rendering(_)) {
            buffer.inputs = Some(inputs);
            if !buffer.render(&cx.world.arena, sequence, inputs.palette) {
                buffer.stage = Stage::Starting;
            }
            return true;
        }
        buffer.stage = Stage::Playing;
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
        if buffer.preparing() {
            return false;
        }
        let Some(doc) = self.docs.get_mut(index) else {
            return false;
        };
        if buffer.inputs.is_none_or(|s| s.revision != arena.revision()) {
            self.anim_ui.buffer = None;
            draw_live(arena, &mut doc.compositor);
            return false;
        }
        // Drawing a detached canvas temporarily makes it active. Only
        // stop_inactive_buffer can tell that focus really moved.
        if buffer.inputs.is_some_and(|s| s.tab != doc.gpu_key)
            || !matches!(buffer.stage, Stage::Playing)
            || doc.playing != Some(buffer.session)
            || doc.picture != buffer.picture
        {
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
        draw_live(arena, &mut doc.compositor);
        false
    }
}

/// A buffered frame's view names its movies' frames without a picture.
/// Drawn live after all, it takes the pictures there are instead of
/// waiting for the exact ones.
fn draw_live(arena: &Arena, screen: &mut Compositor) {
    if let Some(mut view) = screen
        .view()
        .filter(|view| !view.movies.is_empty())
        .cloned()
    {
        crate::movie::resolve(arena, &mut view, 0);
        screen.set_view(Some(view));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod playback_probe;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod movie_tests;

#[cfg(test)]
mod resume_tests;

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
    fn prerender_batches_exact_holds_and_stops_at_every_changed_opacity() {
        with_test_layers(vec![(vec![128; 80 * 40 * 4], false)], |paint, cx, ids| {
            let pic = paint.picture().unwrap();
            let timeline = anim::setup::create_timeline(
                &cx.world.arena,
                pic,
                60,
                60,
                &anim::setup::Settings::named("Holds"),
            );
            assert!(SuePaint::apply(cx, timeline));
            let rate = anim::timeline(&cx.world.arena, pic).unwrap().rate;
            for (at, opacity) in [(0, 1.), (5, 0.4), (10, 0.75)] {
                let edit = anim::motion::key(
                    &cx.world.arena,
                    ids[0],
                    Time::from_frames(at, rate),
                    &[(anim::motion::OPACITY, opacity)],
                    anim::motion::Ease::Hold,
                );
                assert!(SuePaint::apply(cx, edit));
            }
            let arena = &cx.world.arena;
            let seq = anim::timeline(arena, pic).unwrap();
            let mut b = Buffer::begin(
                pic,
                (cx.view.now, 0),
                (0, 59),
                [80, 40],
                world::Preview::Full,
                MOBILE,
            )
            .unwrap();
            assert!(b.render(arena, seq, false));
            assert_eq!(b.frames.len(), 1);
            let remaining = b.remaining;
            assert!(b.render_batch(arena, seq, false, Duration::ZERO));
            assert_eq!(b.frames.len(), 2);
            assert_eq!(b.remaining, remaining);
            for expected in [6, 11, 11 + MAX_HOLDS] {
                assert!(b.render_batch(arena, seq, false, Duration::MAX));
                assert_eq!(b.frames.len(), expected);
            }
            while b.render_batch(arena, seq, false, Duration::MAX) {}
            assert_eq!(b.frames.len(), 60);
            assert!(Arc::ptr_eq(&b.frames[0], &b.frames[4]));
            assert!(!Arc::ptr_eq(&b.frames[4], &b.frames[5]));
            assert!(Arc::ptr_eq(&b.frames[5], &b.frames[9]));
            assert!(!Arc::ptr_eq(&b.frames[9], &b.frames[10]));
            assert!(Arc::ptr_eq(&b.frames[10], &b.frames[59]));
            let mut screen = Compositor::new(pic);
            for tick in 0..60 {
                screen.set_view(Some(playback_view(arena, pic, seq, tick, b.step)));
                assert!(screen.show_prepared(arena, b.frame(tick).unwrap()));
            }

            // A new pass must recheck the document even if all subsequent
            // views in the hold are identical.
            let mut edited = Buffer::begin(
                pic,
                (cx.view.now, 0),
                (20, 29),
                [80, 40],
                world::Preview::Full,
                MOBILE,
            )
            .unwrap();
            assert!(edited.render(arena, seq, false));
            assert!(SuePaint::apply(cx, doc::set(ids[0], "test.note", true)));
            let arena = &cx.world.arena;
            let seq = anim::timeline(arena, pic).unwrap();
            assert!(edited.render_batch(arena, seq, false, Duration::MAX));
            assert_eq!(edited.frames.len(), 2);
            assert!(!Arc::ptr_eq(&edited.frames[0], &edited.frames[1]));
            assert!(edited.render_batch(arena, seq, true, Duration::MAX));
            assert_eq!(edited.frames.len(), 3);
            assert!(!Arc::ptr_eq(&edited.frames[1], &edited.frames[2]));
        });
    }

    #[test]
    fn prerender_shows_the_output_of_the_node_compositor() {
        use crate::nodes::{Kind, Nodes};
        with_test_layers(vec![(vec![255; 80 * 40 * 4], false)], |paint, cx, _| {
            let pic = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, pic, 12, 6);
            assert!(SuePaint::apply(cx, timeline));
            let rate = anim::timeline(&cx.world.arena, pic).unwrap().rate;
            let linear = anim::motion::Ease::Linear;
            let mut change = |edit: &dyn Fn(&Nodes<'_>) -> doc::Edit| {
                let edit = edit(&Nodes::of(&cx.world.arena, pic));
                assert!(SuePaint::apply(cx, edit));
            };
            // Canvas to Color to Output, darker from frame to frame.
            change(&|nodes| nodes.add(Kind::Color, [0.; 2], None).0);
            change(&|nodes| nodes.link(1, 3, "image").unwrap());
            change(&|nodes| nodes.link(3, 2, "image").unwrap());
            for (frame, dark) in [(0, 0.), (4, -0.8)] {
                let time = Time::from_frames(frame, rate);
                let filter = crate::filters::Filter::BrightnessContrast {
                    brightness: dark,
                    contrast: 0.,
                };
                change(&|nodes| nodes.set_filter(3, &filter, Some(time), linear));
                if frame == 0 {
                    change(&|nodes| nodes.key_here(3, time, linear));
                }
            }
            let arena = &cx.world.arena;
            let seq = anim::timeline(arena, pic).unwrap();
            let mut b = Buffer::begin(
                pic,
                (cx.view.now, 0),
                (0, 5),
                [80, 40],
                world::Preview::Full,
                MOBILE,
            )
            .unwrap();
            assert!(nodes::active(arena, pic));
            b.output = Some(Output::default());
            let start = Instant::now();
            while b.render_batch(arena, seq, false, Duration::MAX) {
                assert!(start.elapsed() < Duration::from_secs(60));
            }
            assert_eq!(b.frames.len(), 6);
            assert!(Arc::ptr_eq(&b.frames[4], &b.frames[5]), "a hold");
            let mut screen = Compositor::new(pic);
            let mut before = 256;
            for tick in 0..5 {
                screen.set_view(Some(playback_view(arena, pic, seq, tick, b.step)));
                assert!(screen.show_prepared(arena, b.frame(tick).unwrap()));
                let export = nodes::flatten(
                    arena,
                    pic,
                    RenderOptions {
                        paper: true,
                        drafts: false,
                    },
                    Some(tick),
                );
                let wanted = export.unwrap().bytes().unwrap()[..3].to_vec();
                let shown = screen.pixel(3, 3).unwrap();
                assert_eq!(shown[..3], wanted[..], "frame {tick}");
                assert!(i32::from(shown[0]) < before, "darker at {tick}");
                before = shown[0].into();
            }
            // Stopped, the canvas is there again.
            assert!(screen.showing_preview());
            screen.set_view(None);
            screen.sync(arena);
            assert_eq!(screen.pixel(3, 3), Some([255; 4]));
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
