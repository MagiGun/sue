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
//! Thumbnails, the navigator's zoom, exports, saving and the eyedropper
//! keep using the CPU reference; only the screen image moves.
//!
//! While the GPU program is still being made the CPU shows the picture
//! and the frame asks to be drawn again soon. When the GPU device is lost
//! every tab forgets what it had there and shows from the CPU; should
//! the host make a new device, the next frame sends the pictures again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use sue_core::Arena;
use sue_wm::AppletContext;

use crate::composite::RenderOptions;
use crate::composite::gpu::{GpuCompositor, GpuRenderError};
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
}

impl GpuShows {
    /// Whether tab `doc` was drawn by the GPU in the last frame.
    pub(crate) fn shows(&self, doc: &Doc) -> bool {
        self.shows.get(&doc.gpu_key).is_some_and(|show| show.shown)
    }

    /// Whether a tab waited for the GPU program since the last ask.
    pub(crate) fn take_waiting(&mut self) -> bool {
        std::mem::take(&mut self.waiting)
    }

    /// Writes `what` to the log, once a run.
    fn tell(&mut self, what: &str) {
        if !self.told {
            self.told = true;
            eprintln!("sue: {what}; the canvas is composited on the processor");
        }
    }
}

/// Whether the setting and the device let pictures composite on the GPU.
pub(crate) fn wanted(cx: &AppletContext<'_>) -> bool {
    let suits = cx.textures.canvas_gpu_suits();
    match cx.rice().get_str(SETTING).unwrap_or("auto") {
        "off" => false,
        "on" => suits.is_some(),
        _ => suits == Some(true) && cx.view.profile != sue_rice::HardwareProfile::LegacyLowSpec,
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
        let use_gpu = wanted(cx) && !self.proof_on && !self.timelapse_recording(index, cx);
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        let arena = &cx.world.arena;
        // Parked, this only notes what changed (the tabs' modified dot
        // follows it).
        doc.compositor.sync(arena);
        let key = doc.gpu_key;
        // A picture moves to the GPU between strokes and drags, never in
        // the middle of one (its first composite there sends every page).
        let shown = self.gpu.shows.get(&key).is_some_and(|show| show.shown);
        let busy = doc.compositor.live().is_some() || within.is_some();
        let failed = self.gpu.shows.get(&key).is_some_and(|show| show.failed);
        if use_gpu && !failed && (shown || !busy) {
            if let Some(gpu) = cx.textures.canvas_gpu() {
                let show = self.gpu.shows.entry(key).or_insert_with(|| Show {
                    compositor: GpuCompositor::shown(key).without_waiting(),
                    shown: false,
                    failed: false,
                    mips: None,
                });
                show.compositor.set_live(doc.compositor.live().cloned());
                let changed = doc.compositor.take_parked_changes();
                show.compositor.live_changed(&changed);
                let result = if gpu.is_lost() {
                    Err(GpuRenderError::Gpu(sue_platform::CanvasGpuError::Lost))
                } else {
                    show.compositor.render(
                        gpu,
                        arena,
                        doc.picture,
                        RenderOptions::default(),
                        doc.compositor.view(),
                    )
                };
                let lost = gpu.is_lost();
                match result {
                    Ok(drawn) => {
                        if !show.shown {
                            show.mips = None;
                        }
                        if let Some(mips) = &mut show.mips {
                            mips.extend(drawn);
                        }
                        show.shown = true;
                        doc.compositor.park();
                        return;
                    }
                    Err(GpuRenderError::Unsupported(_)) => {
                        show.shown = false;
                    }
                    Err(GpuRenderError::Waiting) => {
                        show.shown = false;
                        self.gpu.waiting = true;
                    }
                    Err(GpuRenderError::Gpu(_)) if lost => {
                        // Nothing on that device is any use now; a new
                        // device gets every page again.
                        show.shown = false;
                        show.compositor.forget();
                        self.gpu.tell("the graphics card was lost");
                    }
                    Err(GpuRenderError::Gpu(error)) => {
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
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        let arena = &cx.world.arena;
        if doc.compositor.is_parked() {
            // Nothing changed in the arena since the parked look above:
            // a picture saved stays saved.
            let (_, _, before) = doc.compositor.display();
            let clean = self.clean.get(&doc.picture) == Some(&before);
            doc.compositor.unpark();
            doc.compositor.sync(arena);
            if clean {
                let (_, _, now) = doc.compositor.display();
                self.clean.insert(doc.picture, now);
            }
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
            if cx.textures.canvas_gpu().is_some_and(|gpu| gpu.is_lost()) {
                show.compositor.forget();
                self.gpu.tell("the graphics card was lost");
            } else {
                show.failed = true;
                self.gpu
                    .tell("the graphics card no longer shows the canvas");
            }
            self.cpu_screen(index, None, cx);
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
        if self.compositor.is_parked() {
            crate::composite::shown_pixel(
                arena,
                self.picture,
                x,
                y,
                RenderOptions::default(),
                self.compositor.view(),
            )
        } else {
            self.compositor.pixel(x, y)
        }
    }
}
