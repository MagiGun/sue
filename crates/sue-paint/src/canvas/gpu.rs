//! The canvas composited on the graphics card (Settings, Display,
//! `display.gpu_compositing`).
//!
//! Each canvas tab may show its picture through a [`GpuCompositor`]
//! instead of the CPU [`crate::composite::Compositor`]. Which one is
//! decided for every picture in every frame: the GPU when the setting
//! allows it, the picture uses nothing only the CPU draws and fits the
//! memory budget, and no preview needs the CPU's pixels (the color
//! proof, a timelapse being recorded). While the GPU shows a picture the
//! CPU compositor is parked: it composites nothing, so a pen going down
//! right after a layer change never waits for it. Switching back
//! composites the whole picture on the CPU at once, before the frame is
//! drawn, so the canvas never shows a stale or blank frame.
//!
//! By itself (`auto`) a picture goes to the GPU when a measurement at
//! launch finds it clearly faster at compositing. A picture with a 3D
//! layer goes there unless the GPU is much slower at that: a drag of its
//! camera or a pose is drawn by the GPU then, which takes the processor
//! several times as long as anything else on a canvas.
//!
//! Thumbnails, the navigator's zoom, exports, saving and the eyedropper
//! keep using the CPU reference; only the screen image moves.
//!
//! While the GPU program is still being made the CPU shows the picture
//! and the frame asks to be drawn again soon. When the GPU device is lost
//! every tab forgets what it had there and shows from the CPU; should
//! the host make a new device, the next frame sends the pictures again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};

use sue_core::Arena;
use sue_platform::time::Instant;
use sue_wm::AppletContext;

use crate::composite::gpu::{GpuCompositor, GpuRenderError};
use crate::composite::gpu_probe::{self, Measured};
use crate::studio::{Doc, SuePaint};

/// The rice key that turns compositing on the graphics card on or off.
pub(crate) const SETTING: &str = crate::GPU_COMPOSITING;

/// A number for a new canvas tab's GPU canvas, never used before.
pub(crate) fn next_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The canvases the graphics card shows, by their tab's key.
#[derive(Debug, Default)]
pub(crate) struct GpuShows {
    shows: HashMap<u64, Show>,
    /// A GPU failure was written to the log already.
    told: bool,
    /// A tab waits for the GPU program: draw again soon.
    waiting: bool,
    /// The tabs asked about so far, by their GPU canvas.
    asked: std::collections::HashSet<u64>,
}

/// One canvas tab on the graphics card.
#[derive(Debug)]
struct Show {
    compositor: GpuCompositor,
    /// The last frame of this tab was drawn by the GPU.
    shown: bool,
    /// The GPU failed for this tab: it stays on the CPU.
    failed: bool,
    /// The canvas rectangles drawn since its smaller levels were last
    /// made (`None`: all of it).
    mips: Option<Vec<[u32; 4]>>,
    /// The layer shown from the GPU's 3D preview.
    preview: Option<sue_core::EntityId>,
    /// The layer shown with a filter's preview drawn on the GPU.
    filtering: Option<sue_core::EntityId>,
}

impl GpuShows {
    /// Page storage held by this tab, including any live preview. This
    /// walks page metadata, so Information calls it only on a slow refresh.
    pub(crate) fn page_memory(&self, doc: &Doc) -> Option<u64> {
        self.shows
            .get(&doc.gpu_key)
            .map(|show| show.compositor.memory())
    }

    /// Whether tab `doc` was drawn by the GPU in the last frame.
    pub(crate) fn shows(&self, doc: &Doc) -> bool {
        self.shows.get(&doc.gpu_key).is_some_and(|show| show.shown)
    }

    /// Whether the tab with GPU canvas `key` was drawn by the GPU in the
    /// last frame.
    pub(crate) fn shows_key(&self, key: u64) -> bool {
        self.shows.get(&key).is_some_and(|show| show.shown)
    }

    /// Whether a tab waited for the GPU program since the last ask.
    pub(crate) fn take_waiting(&mut self) -> bool {
        std::mem::take(&mut self.waiting)
    }

    /// Shows `mesh` in place of its layer in tab `key` from the next
    /// frame on, when the GPU shows that tab; `true` when the last frame
    /// already showed this layer from the GPU (so its pixels need no
    /// quick drawing).
    pub(crate) fn preview(
        &mut self,
        key: u64,
        mesh: std::sync::Arc<crate::composite::gpu::LayerMesh>,
    ) -> bool {
        let Some(show) = self.shows.get_mut(&key).filter(|show| show.shown) else {
            return false;
        };
        let layer = mesh.layer;
        let was = show.compositor.preview_shown() && show.preview == Some(layer);
        show.compositor.set_preview(Some(mesh));
        show.preview = Some(layer);
        was
    }

    /// Shows `wanted`'s layer with its filter drawn on the GPU in tab
    /// `key` from the next frame on, when the GPU shows that tab and
    /// draws that filter; `true` when the last frame already showed the
    /// layer so (its pixels need no preview of their own).
    pub(crate) fn filter_preview(
        &mut self,
        key: u64,
        wanted: crate::composite::gpu::LayerFilter,
    ) -> bool {
        let Some(show) = self.shows.get_mut(&key).filter(|show| show.shown) else {
            return false;
        };
        let was = show.compositor.filter_preview_shown() && show.filtering == Some(wanted.layer);
        show.compositor.set_filter_preview(Some(wanted));
        show.filtering = Some(wanted.layer);
        was
    }

    /// Every tab shows its layers without a filter's preview again.
    pub(crate) fn end_filter_previews(&mut self) {
        for show in self.shows.values_mut() {
            if show.filtering.take().is_some() {
                show.compositor.set_filter_preview(None);
            }
        }
    }

    /// Every tab shows its layers' own pixels again.
    pub(crate) fn end_previews(&mut self) {
        for show in self.shows.values_mut() {
            if show.preview.take().is_some() {
                show.compositor.set_preview(None);
            }
        }
    }

    /// Writes `what` to the log, once a run.
    fn tell(&mut self, what: &str) {
        if !self.told {
            self.told = true;
            eprintln!("sue: {what}; the canvas is composited on the processor");
        }
    }
}

/// Why the canvas is composited where it is, for Settings.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// Sue Paint has not shown a canvas yet.
    Unknown,
    Off,
    On,
    NoGpu,
    /// Through OpenGL or WebGL.
    NotThisApi,
    LowSpec,
    Measuring,
    /// Measured: how many times as fast as the processor, and how many
    /// were needed.
    Measured(f64, f64),
    Unmeasured,
}

/// A tab can be presented on the CPU even after the GPU won the probe.
/// Remember what happened at that decision, without probing again when
/// the Information palette opens or asking the device for its state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Path {
    #[default]
    Unknown,
    Chosen(bool, Why),
    Proof,
    /// Shown from a window of the screen's size (see `canvas::large`).
    Large,
    Recording,
    Busy,
    Unsupported(&'static str),
    Waiting,
    Lost,
    Failed,
    MissingTexture,
}

/// Whether a picture has a 3D layer, looked up once for each change.
#[derive(Debug, Default)]
pub(crate) struct Shows3d(Option<(u64, bool)>);

impl Shows3d {
    fn of(&mut self, arena: &Arena, picture: sue_core::EntityId) -> bool {
        let revision = arena.revision();
        match self.0 {
            Some((seen, has)) if seen == revision => has,
            _ => {
                let has = sue_model::picture::layers(arena, picture)
                    .iter()
                    .any(|layer| crate::three::is_3d(arena, *layer));
                self.0 = Some((revision, has));
                has
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct CanvasReport {
    path: Path,
    watch: Option<Instant>,
    elapsed: Option<std::time::Duration>,
}

impl CanvasReport {
    /// Subscribe while this tab's details are visible. A dormant or
    /// closed palette does not add timer calls to normal painting.
    pub(crate) fn watch(&mut self, now: Instant) {
        self.watch = Some(now);
    }

    fn begin(&mut self, now: Instant) -> Option<Instant> {
        self.watch
            .take()
            .filter(|seen| {
                now.saturating_duration_since(*seen) <= std::time::Duration::from_millis(500)
            })
            .map(|_| Instant::now())
    }

    fn finish(&mut self, path: Path, start: Option<Instant>, changed: bool) {
        if self.path != path {
            self.path = path;
            self.elapsed = None;
        }
        // Only time work which refreshed the screen, not repeated idle
        // syncs. No device waits, so GPU time is explicitly excluded.
        if changed {
            self.elapsed = start.map(|start| start.elapsed());
        }
    }

    pub(crate) fn last_sync(&self) -> Option<std::time::Duration> {
        self.elapsed
    }

    pub(crate) fn on_gpu(&self) -> Option<bool> {
        match self.path {
            Path::Unknown => None,
            Path::Chosen(true, _) => Some(true),
            _ => Some(false),
        }
    }

    pub(crate) fn reason(&self) -> String {
        match self.path {
            Path::Unknown => tr!("canvas-decided-when-shown"),
            Path::Chosen(on_gpu, why) => explain(on_gpu, why),
            Path::Proof => tr!("info-cpu-proof"),
            Path::Large => tr!("info-cpu-large"),
            Path::Recording => tr!("info-cpu-recording"),
            Path::Busy => tr!("info-cpu-busy"),
            Path::Unsupported(reason) => tr!("info-cpu-unsupported", reason = reason),
            Path::Waiting => tr!("info-cpu-waiting"),
            Path::Lost => tr!("info-cpu-lost"),
            Path::Failed => tr!("info-cpu-failed"),
            Path::MissingTexture => tr!("info-cpu-texture"),
        }
    }
}

/// The decision of this launch, its reason and a count of its changes.
static STATUS: Mutex<(bool, Why)> = Mutex::new((false, Why::Unknown));
static STATUS_REVISION: AtomicU64 = AtomicU64::new(0);

/// The measurement of this launch (see [`gpu_probe`]).
enum Probing {
    NotYet,
    Running {
        answer: mpsc::Receiver<Result<Measured, String>>,
        /// The measurements made again so far, this one included.
        retries: u32,
        /// What the last measurement found, used while this one runs.
        before: Option<Result<Measured, String>>,
    },
    Done {
        result: Result<Measured, String>,
        /// When it answered.
        at: Instant,
        /// The measurements made again so far.
        retries: u32,
    },
}

static PROBE: Mutex<Probing> = Mutex::new(Probing::NotYet);

/// What the canvas is composited on now and why, in a few words.
pub fn status() -> String {
    let (on_gpu, why) = *STATUS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    explain(on_gpu, why)
}

fn explain(on_gpu: bool, why: Why) -> String {
    match why {
        Why::Unknown => tr!("canvas-decided-when-shown"),
        Why::Off => tr!("canvas-cpu-setting-off"),
        Why::On => tr!("canvas-gpu-setting-on"),
        Why::NoGpu => tr!("canvas-cpu-no-gpu"),
        Why::NotThisApi => tr!("canvas-cpu-not-this-api"),
        Why::LowSpec => tr!("canvas-cpu-low-spec"),
        Why::Measuring => tr!("canvas-cpu-measuring"),
        Why::Unmeasured => tr!("canvas-cpu-unmeasured"),
        Why::Measured(times, _) if on_gpu => {
            tr!("canvas-gpu-measured", times = format!("{times:.1}"))
        }
        Why::Measured(times, margin) => tr!(
            "canvas-cpu-measured",
            times = format!("{times:.1}"),
            margin = format!("{margin:.1}")
        ),
    }
}

/// A number that changes whenever [`status`] does.
pub fn status_revision() -> u64 {
    STATUS_REVISION.load(Ordering::Relaxed)
}

fn set_status(on_gpu: bool, why: Why) {
    let mut status = STATUS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *status != (on_gpu, why) {
        *status = (on_gpu, why);
        STATUS_REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

/// The measurement's answer, starting it when it has not run yet: once
/// the GPU program is made, on a thread of its own with a GPU canvas of
/// its own. `None` until it first answers. A discrete card that lost is
/// measured again a few times ([`gpu_probe::measure_again`]), when a
/// picture opens (`opened`) or after some minutes, the last answer
/// standing meanwhile: a card busy at launch then gets the canvas once
/// it is free, the pictures moving over between strokes.
fn measured(cx: &mut AppletContext<'_>, opened: bool) -> Option<Result<Measured, String>> {
    let now = cx.view.now;
    let mut probe = PROBE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let retries = match &mut *probe {
        Probing::Done {
            result,
            at,
            retries,
        } => {
            let discrete = cx.textures.canvas_gpu_kind() == Some("discrete");
            let again = result.as_ref().is_ok_and(|measured| {
                gpu_probe::measure_again(
                    measured.gpu_wins(),
                    discrete,
                    *retries,
                    now.saturating_duration_since(*at),
                    opened,
                )
            });
            if !again {
                return Some(result.clone());
            }
            *retries + 1
        }
        Probing::Running {
            answer,
            retries,
            before,
        } => {
            let result = match answer.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return before.clone(),
                Err(mpsc::TryRecvError::Disconnected) => Err("the measurement stopped".to_owned()),
            };
            match &result {
                Ok(measured) => eprintln!(
                    "sue: canvas measured: processor {:.1} ms, graphics card {:.1} ms ({:.1} times as fast, took {} ms)",
                    measured.cpu.as_secs_f64() * 1e3,
                    measured.gpu.as_secs_f64() * 1e3,
                    measured.speedup(),
                    measured.took.as_millis()
                ),
                Err(error) => eprintln!("sue: the graphics card could not be measured ({error})"),
            }
            *probe = Probing::Done {
                result: result.clone(),
                at: now,
                retries: *retries,
            };
            return Some(result);
        }
        Probing::NotYet => 0,
    };
    let before = match &*probe {
        Probing::Done { result, .. } => Some(result.clone()),
        _ => None,
    };
    let done = |result: Result<Measured, String>| Probing::Done {
        result,
        at: now,
        retries,
    };
    // The program first: the canvas needs it anyway, and the measurement
    // would only wait for it.
    let gpu = cx.textures.canvas_gpu()?;
    match crate::composite::gpu::program_ready(gpu) {
        Ok(true) => {}
        Ok(false) => return before,
        Err(error) => {
            let result = Err(error.to_string());
            *probe = done(result.clone());
            return Some(result);
        }
    }
    let Some(mut canvas) = cx.textures.canvas_gpu_probe() else {
        let result = Err("no GPU canvas to measure on".to_owned());
        *probe = done(result.clone());
        return Some(result);
    };
    let (send, answer) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("sue-canvas-probe".to_owned())
        .spawn(move || {
            let result = gpu_probe::measure(canvas.as_mut()).map_err(|error| error.to_string());
            let _ = send.send(result);
        });
    *probe = match spawned {
        Ok(_) => Probing::Running {
            answer,
            retries,
            before: before.clone(),
        },
        Err(error) => done(before.clone().unwrap_or(Err(error.to_string()))),
    };
    before
}

impl GpuShows {
    /// Whether the setting, the device and the measurement let pictures
    /// composite on the GPU, asked for the tab with GPU canvas `key`,
    /// whose picture has a 3D layer or not (`three`).
    fn wanted(&mut self, cx: &mut AppletContext<'_>, key: Option<u64>, three: bool) -> (bool, Why) {
        // A tab not asked about before: a picture opened.
        let opened = key.is_some_and(|key| self.asked.insert(key));
        let suits = cx.textures.canvas_gpu_suits();
        let setting = cx.rice().get_str(SETTING).unwrap_or("auto").to_owned();
        let margin = if three {
            gpu_probe::MARGIN_3D
        } else {
            gpu_probe::MARGIN
        };
        match (setting.as_str(), suits) {
            ("off", _) => (false, Why::Off),
            (_, None) => (false, Why::NoGpu),
            ("on", Some(_)) => (true, Why::On),
            (_, Some(false)) => (false, Why::NotThisApi),
            _ if cx.view.profile == sue_rice::HardwareProfile::LegacyLowSpec && !three => {
                (false, Why::LowSpec)
            }
            _ => match measured(cx, opened) {
                None => {
                    self.waiting = true;
                    (false, Why::Measuring)
                }
                Some(Ok(measured)) => (
                    measured.gpu_wins_by(margin),
                    Why::Measured(measured.speedup(), margin),
                ),
                Some(Err(_)) => (false, Why::Unmeasured),
            },
        }
    }
}

impl SuePaint {
    /// Brings the screen image of tab `index` up to the arena, on the GPU
    /// where it can be and on the CPU otherwise. `within` gives the
    /// visible rectangle, step and time budget for compositing on the
    /// CPU a little each frame while a button is held.
    pub(crate) fn bring_screen(
        &mut self,
        index: usize,
        within: Option<([u32; 4], u32, std::time::Duration)>,
        cx: &mut AppletContext<'_>,
    ) {
        // An endless canvas has tiles of its own (`canvas/endless.rs`).
        if self
            .docs
            .get(index)
            .is_some_and(|doc| sue_picture::endless::is_endless(&cx.world.arena, doc.picture))
        {
            return;
        }
        let key = self.docs.get(index).map(|doc| doc.gpu_key);
        if self.show_buffered_frame(index, &cx.world.arena) {
            if let Some(show) = key.and_then(|key| self.gpu.shows.get_mut(&key)) {
                show.shown = false;
            }
            return;
        }
        let three = (self.docs.get_mut(index))
            .is_some_and(|doc| doc.shows_3d.of(&cx.world.arena, doc.picture));
        let (wanted, why) = self.gpu.wanted(cx, key, three);
        // Settings tells of the picture worked on.
        if index == self.active {
            set_status(wanted, why);
        }
        let fits = self
            .picture_size(index, &cx.world.arena)
            .is_none_or(super::large::fits_gpu);
        let use_gpu = wanted && fits && !self.proof_on && !self.timelapse_recording(index, cx);
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        let arena = &cx.world.arena;
        let timed = doc.canvas_report.begin(cx.view.now);
        let before = doc.compositor.display().2;
        // The chosen compositor follows the edits exactly once. In
        // particular, a pointer drag gets its actual tile time budget.
        let key = doc.gpu_key;
        // A picture moves to the GPU between strokes and drags, never in
        // the middle of one (its first composite there sends every page).
        let shown = self.gpu.shows.get(&key).is_some_and(|show| show.shown);
        let busy = doc.compositor.live().is_some() || within.is_some();
        let failed = self.gpu.shows.get(&key).is_some_and(|show| show.failed);
        let mut path = if !wanted {
            Path::Chosen(false, why)
        } else if !fits {
            Path::Large
        } else if self.proof_on {
            Path::Proof
        } else if !use_gpu {
            Path::Recording
        } else if failed {
            Path::Failed
        } else if busy && !shown {
            Path::Busy
        } else {
            Path::Chosen(false, Why::NoGpu)
        };
        if use_gpu && !failed && (shown || !busy) {
            if let Some(gpu) = cx.textures.canvas_gpu() {
                let show = self.gpu.shows.entry(key).or_insert_with(|| Show {
                    compositor: GpuCompositor::shown(key)
                        .without_waiting()
                        .making_filter_programs(),
                    shown: false,
                    failed: false,
                    mips: None,
                    preview: None,
                    filtering: None,
                });
                show.compositor.set_live(doc.compositor.live().cloned());
                let changed = doc.compositor.take_parked_changes();
                show.compositor.live_changed(&changed);
                let result = if gpu.is_lost() {
                    Err(GpuRenderError::Gpu(sue_platform::CanvasGpuError::Lost))
                } else {
                    show.compositor
                        .render_screen(gpu, arena, &mut doc.compositor)
                };
                let lost = gpu.is_lost();
                match result {
                    Ok(drawn) => {
                        let changed = !drawn.is_empty() || doc.compositor.display().2 != before;
                        if !show.shown {
                            show.mips = None;
                        }
                        if let Some(mips) = &mut show.mips {
                            mips.extend(drawn);
                        }
                        show.shown = true;
                        doc.canvas_report
                            .finish(Path::Chosen(true, why), timed, changed);
                        return;
                    }
                    Err(GpuRenderError::Unsupported(reason)) => {
                        path = Path::Unsupported(reason);
                        show.shown = false;
                    }
                    Err(GpuRenderError::Waiting) => {
                        path = Path::Waiting;
                        show.shown = false;
                        self.gpu.waiting = true;
                    }
                    Err(GpuRenderError::Gpu(_)) if lost => {
                        path = Path::Lost;
                        // Nothing on that device is any use now; a new
                        // device gets every page again.
                        show.shown = false;
                        show.compositor.forget();
                        self.gpu.tell("the graphics card was lost");
                    }
                    Err(GpuRenderError::Gpu(error)) => {
                        path = Path::Failed;
                        show.shown = false;
                        show.failed = true;
                        show.compositor.release(gpu);
                        gpu.free_canvas(key);
                        self.gpu.tell(&format!(
                            "compositing on the graphics card failed ({error})"
                        ));
                    }
                }
            }
        } else if let Some(show) = self.gpu.shows.get_mut(&key) {
            show.shown = false;
        }
        self.cpu_screen(index, within, cx);
        let doc = &mut self.docs[index];
        let changed = doc.compositor.display().2 != before;
        doc.canvas_report.finish(path, timed, changed);
    }

    /// Brings tab `index` up to the arena on the CPU, taking the screen
    /// back from the GPU first when it had it (at once and whole, so no
    /// stale frame shows).
    fn cpu_screen(
        &mut self,
        index: usize,
        within: Option<([u32; 4], u32, std::time::Duration)>,
        cx: &AppletContext<'_>,
    ) {
        let arena = &cx.world.arena;
        let large = self
            .picture_size(index, arena)
            .is_some_and(super::large::is_large);
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        if doc.compositor.is_parked() || doc.compositor.keeps_window() != large {
            let saved = self.clean.get_mut(&doc.picture);
            super::large::keep(arena, &mut doc.compositor, large, saved);
            return;
        }
        match within {
            Some((visible, step, budget)) => {
                doc.compositor.sync_within(arena, visible, step, budget);
            }
            None => {
                doc.compositor.sync(arena);
            }
        }
    }

    /// The texture showing tab `index` from the GPU, when the GPU draws
    /// it. Only the drawing of the canvas itself (`main`) brings the
    /// smaller levels up to date. When the GPU can no longer show it the
    /// tab goes back to the CPU at once.
    pub(crate) fn gpu_texture(
        &mut self,
        index: usize,
        main: bool,
        cx: &mut AppletContext<'_>,
    ) -> Option<egui::TextureId> {
        let doc = self.docs.get(index)?;
        let key = doc.gpu_key;
        let nearest = doc.view.zoom >= 2.0;
        let show = self.gpu.shows.get_mut(&key).filter(|show| show.shown)?;
        let texture = if main {
            let changed = show.mips.replace(Vec::new());
            cx.textures.canvas_texture(key, changed.as_deref(), nearest)
        } else {
            cx.textures.canvas_texture(key, Some(&[]), nearest)
        };
        if texture.is_none() {
            show.shown = false;
            let lost = cx.textures.canvas_gpu().is_some_and(|gpu| gpu.is_lost());
            if lost {
                show.compositor.forget();
                self.gpu.tell("the graphics card was lost");
            } else {
                show.failed = true;
                self.gpu
                    .tell("the graphics card no longer shows the canvas");
            }
            self.cpu_screen(index, None, cx);
            self.docs[index].canvas_report.finish(
                if lost {
                    Path::Lost
                } else {
                    Path::MissingTexture
                },
                None,
                true,
            );
        }
        texture
    }

    /// Gives back the GPU canvases of tabs that are gone.
    pub(crate) fn sweep_gpu(&mut self, cx: &mut AppletContext<'_>) {
        if self.gpu.shows.is_empty() {
            return;
        }
        let gone: Vec<u64> = self
            .gpu
            .shows
            .keys()
            .copied()
            .filter(|key| !self.docs.iter().any(|doc| doc.gpu_key == *key))
            .collect();
        if gone.is_empty() {
            return;
        }
        let Some(gpu) = cx.textures.canvas_gpu() else {
            return;
        };
        for key in gone {
            if let Some(mut show) = self.gpu.shows.remove(&key) {
                show.compositor.release(gpu);
                gpu.free_canvas(key);
            }
        }
    }

    /// The size of tab `index`'s picture.
    pub(crate) fn picture_size(&self, index: usize, arena: &Arena) -> Option<[u32; 2]> {
        let doc = self.docs.get(index)?;
        sue_model::picture::size(arena.get_by_id(doc.picture).ok()?)
    }

    /// Whether tab `index`'s picture records a timelapse, which reads the
    /// CPU's screen image.
    fn timelapse_recording(&self, index: usize, cx: &AppletContext<'_>) -> bool {
        self.docs
            .get(index)
            .is_some_and(|doc| self.recording(&cx.world.arena, doc.picture))
    }
}

impl Doc {
    /// Picture pixel `(x, y)` as the screen shows it, over the
    /// transparency checkerboard: from the CPU's screen image, or
    /// composited on the CPU for that pixel alone while the GPU shows the
    /// picture.
    pub(crate) fn screen_pixel(&self, arena: &Arena, x: u32, y: u32) -> Option<[u8; 4]> {
        self.compositor.screen_pixel(arena, x, y)
    }
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn gpu_fallback_does_not_mark_a_concurrent_edit_as_saved() {
        use sue_core::ReversibleTransaction;
        let mut arena = Arena::new();
        let (mut make, picture) = crate::doc::create(&crate::doc::NewPicture {
            width: 8,
            height: 4,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let mut screen = crate::composite::Compositor::new(picture);
        screen.sync(&arena);
        let mut saved = screen.display().2;
        screen.park();
        super::super::large::keep(&arena, &mut screen, false, Some(&mut saved));
        assert_eq!(saved, screen.display().2);
        screen.park();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        let mut change = sue_core::txn::SetProperty::new(layer, sue_model::picture::OPACITY, 0.42);
        change.apply(&mut arena).unwrap();
        super::super::large::keep(&arena, &mut screen, false, Some(&mut saved));
        assert_ne!(saved, screen.display().2);
    }

    #[test]
    fn a_picture_shows_3d_from_its_first_3d_layer_to_its_last() {
        use sue_core::ReversibleTransaction;
        let mut arena = Arena::new();
        let (mut make, picture) = crate::doc::create(&crate::doc::NewPicture {
            width: 8,
            height: 4,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let mut shows = Shows3d::default();
        assert!(!shows.of(&arena, picture));
        let figure = crate::figure::new_model("Figure");
        let (mut add, _) =
            crate::three::new_layer(&arena, picture, None, "Figure", figure).unwrap();
        add.apply(&mut arena).unwrap();
        assert!(shows.of(&arena, picture));
        add.revert(&mut arena).unwrap();
        assert!(!shows.of(&arena, picture));
    }

    #[test]
    fn information_times_only_requested_changed_syncs_and_resets_on_fallback() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut report = CanvasReport::default();
        let now = Instant::now();
        assert!(report.begin(now).is_none());
        report.watch(now);
        let start = report.begin(now);
        assert!(start.is_some());
        assert!(report.begin(now).is_none());
        report.finish(Path::Chosen(true, Why::On), start, true);
        assert_eq!(report.on_gpu(), Some(true));
        let measured = report.last_sync();
        assert!(measured.is_some());
        report.finish(Path::Chosen(true, Why::On), None, false);
        assert_eq!(report.last_sync(), measured);
        report.finish(Path::Proof, None, false);
        assert_eq!(report.on_gpu(), Some(false));
        assert!(report.last_sync().is_none());
        assert!(report.reason().contains("proofing"));
        report.finish(Path::Unsupported("large picture"), None, true);
        assert!(report.reason().contains("large picture"));
        report.watch(now);
        let late = now.checked_add(std::time::Duration::from_secs(1)).unwrap();
        assert!(report.begin(late).is_none());
    }
}
