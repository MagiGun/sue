//! A layer shown with a filter on it while the filter's dialog is open,
//! drawn on the GPU in place of the layer's own pixels, which are not
//! touched:
//!
//! - a tonal correction the composite program does itself is laid on the
//!   layer alone: the layer and the correction become a folder of their
//!   own in the layers the program reads;
//! - the filters that look round each pixel (the blurs, Sharpen, Unsharp
//!   Mask, Mosaic, Noise, the distortions) run `filters.wgsl` over the
//!   layer's pages into pages of their own, which the composite program
//!   reads in place of the layer's; so do the tonal corrections when a
//!   selection limits them (those that change each channel alone as a
//!   table). The passes are drawn in parts, a frame's share at a time
//!   (see `CanvasGpu::draw_filter_part`), the layer's earlier preview
//!   shown until the new one is whole.
//!
//! A selection reaches the filter program as a byte a pixel of the layer
//! ([`LayerFilter::lend_mask`]), and the program mixes the result with
//! the layer by it as [`Filter::apply`] does. What OK keeps is the CPU's
//! [`Filter::apply`], as before.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use sue_core::EntityId;
use sue_platform::{CanvasGpu, FilterJob, PAGE, Page, PageKind};

use super::super::gather::{Correction, Layer, Source};
use super::{GpuCompositor, GpuRenderError, Slot, mixing, paged_word};
use crate::filters::Filter;

/// The filter programs' text: a part they share, then each program's
/// own after a line starting `//// `.
const TEXT: &str = include_str!("../../filters.wgsl");
/// The first program's number; the others follow it.
const PROGRAM_KEY: u64 = 0x5375_655f_6669_6c80;

/// The filter programs, in the order of the file: blurs, directional
/// blurs, distortions, sums (Lens Blur, Mosaic), per pixel.
fn programs() -> &'static [String] {
    static MADE: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let mut parts = TEXT.split("\n//// ");
        let shared = parts.next().unwrap_or_default();
        parts.map(|part| format!("{shared}\n// {part}")).collect()
    })
}

/// The largest layer side and table the filter program takes on every
/// GPU (the smallest texture limit Sue asks for).
const LARGEST: u32 = 8192;

/// A layer and the filter it shows with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerFilter {
    /// The raster layer.
    pub layer: EntityId,
    /// The filter, as its dialog has it now.
    pub filter: Filter,
    /// The selection that limits it, lent by [`Self::lend_mask`].
    pub mask: Option<u64>,
    /// Only get ready to show it (make the filter program) and show the
    /// layer as it is meanwhile: [`GpuCompositor::filter_preview_shown`]
    /// then says whether the GPU is ready to show it.
    pub warm: bool,
    /// The part of the layer the screen shows, `[left, top, right,
    /// bottom]` in its pixels (`None`: all of it): the filter is drawn
    /// there first, and elsewhere as the view moves there.
    pub view: Option<[u32; 4]>,
}

/// The masks lent to the GPU's previews, by number, while their owner
/// keeps them.
static MASKS: Mutex<Vec<(u64, Weak<Vec<u8>>)>> = Mutex::new(Vec::new());
static NEXT_MASK: AtomicU64 = AtomicU64::new(1);

impl LayerFilter {
    /// The layer shown with `filter`, nothing selected.
    #[must_use]
    pub fn new(layer: EntityId, filter: Filter) -> Self {
        Self {
            layer,
            filter,
            mask: None,
            warm: false,
            view: None,
        }
    }

    /// The filter as drawn anywhere: without the view or getting ready.
    fn drawn(self) -> Self {
        Self {
            warm: false,
            view: None,
            ..self
        }
    }

    /// Lends the GPU's previews `mask` (a byte a pixel of the layer, rows
    /// from the top: how much of the filter shows there, see
    /// [`crate::filter_preview::cover`]) for as long as the caller keeps
    /// it; the number answered goes in [`Self::mask`].
    pub fn lend_mask(mask: &Arc<Vec<u8>>) -> u64 {
        let number = NEXT_MASK.fetch_add(1, Ordering::Relaxed);
        let mut masks = MASKS.lock().unwrap_or_else(PoisonError::into_inner);
        masks.retain(|(_, kept)| kept.strong_count() > 0);
        masks.push((number, Arc::downgrade(mask)));
        number
    }
}

/// Mask `number`, while its owner keeps it.
fn mask_of(number: u64) -> Option<Arc<Vec<u8>>> {
    let masks = MASKS.lock().unwrap_or_else(PoisonError::into_inner);
    masks
        .iter()
        .find(|(had, _)| *had == number)
        .and_then(|(_, kept)| kept.upgrade())
}

/// How the GPU shows a filter.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// A correction the composite program does.
    Correction,
    /// The filter program's passes.
    Program,
}

fn way(filter: &Filter, masked: bool) -> Option<Way> {
    match *filter {
        Filter::GaussianBlur { .. }
        | Filter::Smooth
        | Filter::Sharpen { .. }
        | Filter::Unsharp { .. }
        | Filter::MotionBlur { .. }
        | Filter::RadialBlur { .. }
        | Filter::ZoomBlur { .. }
        | Filter::LensBlur { .. }
        | Filter::Mosaic { .. }
        | Filter::Noise { .. }
        | Filter::Wave { .. }
        | Filter::Twirl { .. }
        | Filter::ZigZag { .. }
        | Filter::Pinch { .. }
        | Filter::Polar { .. }
        | Filter::Ripple { .. }
        | Filter::Fisheye { .. }
        | Filter::CurvedSurface { .. } => Some(Way::Program),
        _ if masked => (filter.per_channel() || mixed(filter).is_some()).then_some(Way::Program),
        _ if filter.to_text().is_some()
            && (filter.per_channel() || mixing(filter, super::NO_PAGE).is_some()) =>
        {
            Some(Way::Correction)
        }
        _ => None,
    }
}

/// For a correction that mixes the channels (see `mixed` in
/// `filters.wgsl`): which, its numbers and its gradient map's colors.
fn mixed(filter: &Filter) -> Option<(f32, [[f32; 4]; 3], Vec<f32>)> {
    let unit = |rgb: [u8; 3]| rgb.map(|value| f32::from(value) / 255.0);
    let row = |[r, g, b]: [f32; 3]| [r, g, b, 0.0];
    Some(match *filter {
        Filter::HueSaturation {
            hue,
            saturation,
            luminosity,
        } => (
            1.0,
            [[hue, saturation, luminosity, 0.0], [0.0; 4], [0.0; 4]],
            Vec::new(),
        ),
        Filter::ColorBalance { shifts, .. } => (
            2.0,
            [row(shifts[0]), row(shifts[1]), row(shifts[2])],
            Vec::new(),
        ),
        Filter::Binarize { threshold } => (
            3.0,
            [[threshold, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4]],
            Vec::new(),
        ),
        Filter::GradientMap { from, to } => {
            (4.0, [row(unit(from)), row(unit(to)), [0.0; 4]], Vec::new())
        }
        Filter::Gradient { ref map } => {
            let colors = (0..RAMP)
                .flat_map(|n| map.at(n as f32 / (RAMP - 1) as f32))
                .collect();
            (5.0, [[0.0; 4]; 3], colors)
        }
        _ => return None,
    })
}

/// How many colors of a gradient map the filter program reads.
const RAMP: u32 = 2048;

/// The box radius of `blur`'s three passes for a blur of `radius`.
fn box_radius(radius: f32) -> f32 {
    ((radius * radius * 4.0 / 3.0 + 1.0).sqrt() / 2.0)
        .round()
        .max(1.0)
}

/// What the filter program is given for `filter` over a layer of `size`
/// (see `filters.wgsl`): its parameters, how many passes and its table;
/// `None` when the GPU does not run it so.
struct Job {
    /// Which of [`programs`] runs it.
    program: usize,
    params: Vec<[f32; 4]>,
    passes: u32,
    /// About how many pixels a pass reads for a pixel it writes.
    reads: u32,
    weights: Vec<f32>,
    /// How far round a pixel all its passes read, across and down
    /// (`ANYWHERE`: anywhere), and what its strips align to.
    reach: [u32; 2],
    align: u32,
}

/// A reach past any layer.
const ANYWHERE: u32 = u32::MAX;

#[expect(
    clippy::too_many_lines,
    reason = "one arm a filter, each as `Filter::apply` sets it up"
)]
fn job(filter: &Filter, [width, height]: [u32; 2]) -> Option<Job> {
    let (w, h) = (width as f32, height as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let round_radius = width.min(height) as f32 / 2.0;
    let run = |params: Vec<[f32; 4]>, passes: u32, reads: u32, weights: Vec<f32>| {
        let program = match params[0][0] as u32 {
            0..=2 => 0,
            3 => 1,
            4 => 2,
            5 | 6 => 3,
            _ => 4,
        };
        Some(Job {
            program,
            params,
            passes,
            reads,
            weights: if weights.is_empty() {
                vec![0.0]
            } else {
                weights
            },
            reach: [ANYWHERE; 2],
            align: 1,
        })
    };
    let blur = |what: f32, radius: f32, amount: f32, threshold: f32| {
        let boxed = box_radius(radius);
        run(
            vec![[what, boxed, amount, threshold]],
            6,
            boxed as u32 * 2 + 1,
            Vec::new(),
        )
    };
    // The programs that read the layer alone do it all in their finish.
    let distort = |kind: f32, a: [f32; 4], b: [f32; 4], weights: Vec<f32>| {
        run(vec![[4.0, kind, 0.0, 0.0], a, b], 0, 6, weights)
    };
    let job = match *filter {
        Filter::GaussianBlur { radius } => blur(0.0, radius, 0.0, 0.0),
        Filter::Smooth => blur(0.0, 0.7, 0.0, 0.0),
        Filter::Sharpen { amount } => blur(1.0, 1.0, amount, 0.0),
        Filter::Unsharp {
            radius,
            amount,
            threshold,
        } => blur(
            2.0,
            radius.max(0.5),
            amount,
            threshold.clamp(0.0, 1.0) * 255.0,
        ),
        Filter::MotionBlur { angle, distance } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let steps = distance.round().max(1.0) as i32;
            let mut weights = Vec::new();
            for step in -steps..=steps {
                let t = step as f32 / steps as f32;
                weights.push(cos * t * distance / 2.0);
                weights.push(sin * t * distance / 2.0);
            }
            run(
                vec![[3.0, 0.0, steps as f32, 0.0], [0.0; 4]],
                0,
                along_reads(steps),
                weights,
            )
        }
        Filter::RadialBlur { angle, center } => {
            let steps = (angle * 2.0).round().clamp(2.0, 64.0) as i32;
            let mut weights = Vec::new();
            for step in -steps..=steps {
                let t = step as f32 / steps as f32;
                let (sin, cos) = (angle.to_radians() / 2.0 * t).sin_cos();
                weights.extend([sin, cos]);
            }
            run(
                vec![
                    [3.0, 1.0, steps as f32, 0.0],
                    [w * center[0], h * center[1], 0.0, 0.0],
                ],
                0,
                along_reads(steps),
                weights,
            )
        }
        Filter::ZoomBlur { amount, center } => {
            let steps = 24;
            let weights = (-steps..=steps)
                .map(|step| {
                    let t = step as f32 / steps as f32;
                    1.0 - amount.clamp(0.0, 1.0) * 0.5 * (t + 1.0) / 2.0
                })
                .collect();
            run(
                vec![
                    [3.0, 2.0, steps as f32, 0.0],
                    [w * center[0], h * center[1], 0.0, 0.0],
                ],
                0,
                along_reads(steps),
                weights,
            )
        }
        Filter::LensBlur { radius } => {
            let r = i64::from(radius.clamp(1, 64));
            let spans = (-r..=r)
                .map(|dy| ((r * r - dy * dy) as f64).sqrt().floor() as f32)
                .collect();
            // A run's first 64, the row's runs, then the disc's rows.
            let reads = (width / 64 + 64).max(r as u32 * 4 + 2);
            run(vec![[5.0, r as f32, 0.0, 0.0]], 2, reads, spans)
        }
        Filter::Mosaic { size } => {
            // Sums of whole bytes kept in 32 bits.
            let size = size.max(1);
            (size <= 4096).then_some(())?;
            run(vec![[6.0, size as f32, 0.0, 0.0]], 2, 2, Vec::new())
        }
        Filter::Noise { amount } => run(vec![[7.0, amount, 0.0, 0.0]], 0, 1, Vec::new()),
        Filter::Wave {
            amplitude,
            wavelength,
        } => {
            let k = std::f32::consts::TAU / wavelength.max(1.0);
            let weights = (0..width)
                .chain(0..height)
                .map(|at| ((at as f32 + 0.5) * k).sin())
                .collect();
            distort(0.0, [amplitude, 0.0, 0.0, 0.0], [0.0; 4], weights)
        }
        Filter::Twirl { angle } => distort(
            1.0,
            [cx, cy, round_radius, 0.0],
            [angle.to_radians(), 0.0, 0.0, 0.0],
            Vec::new(),
        ),
        Filter::ZigZag { amplitude, folds } => distort(
            2.0,
            [cx, cy, round_radius, 0.0],
            [amplitude, folds, 0.0, 0.0],
            Vec::new(),
        ),
        Filter::Pinch { amount } => distort(
            3.0,
            [cx, cy, round_radius, 0.0],
            [amount, 0.0, 0.0, 0.0],
            Vec::new(),
        ),
        Filter::Polar { inverse } => distort(
            4.0,
            [cx, cy, cx.hypot(cy), 0.0],
            [f32::from(u8::from(inverse)), w, h, 0.0],
            Vec::new(),
        ),
        Filter::Ripple {
            amplitude,
            wavelength,
        } => distort(
            5.0,
            [cx, cy, 0.0, 0.0],
            [
                amplitude,
                std::f32::consts::TAU / wavelength.max(1.0),
                0.0,
                0.0,
            ],
            Vec::new(),
        ),
        Filter::Fisheye { amount } => distort(
            6.0,
            [cx, cy, round_radius.max(1.0), 0.0],
            [amount, 0.0, 0.0, 0.0],
            Vec::new(),
        ),
        Filter::CurvedSurface { amount, axis } => distort(
            7.0,
            [cx, cy, cx.max(1.0), cy.max(1.0)],
            [
                1.0 + amount.clamp(-1.0, 1.0) * 0.8,
                f32::from(axis),
                0.0,
                0.0,
            ],
            Vec::new(),
        ),
        _ if filter.per_channel() => {
            let mut weights = Vec::with_capacity(768);
            for channel in 0..3 {
                for value in 0..=255_u8 {
                    weights.push(f32::from(filter.point([value; 4], 0, 0)[channel]));
                }
            }
            run(vec![[8.0, 0.0, 0.0, 0.0]], 0, 1, weights)
        }
        _ => {
            let (which, numbers, colors) = mixed(filter)?;
            let mut params = vec![[9.0, which, 0.0, 0.0]];
            params.extend(numbers);
            run(params, 0, 1, colors)
        }
    }?;
    // What the passes read round a pixel: the blurs three box radii each
    // way, Motion Blur half its distance (and the pixel beyond, sampled
    // between), Lens Blur whole rows (their running sums) and its radius
    // down, Mosaic its blocks; the turning and scaling blurs and the
    // distortions anywhere.
    let mut job = job;
    (job.reach, job.align) = match *filter {
        Filter::GaussianBlur { .. }
        | Filter::Smooth
        | Filter::Sharpen { .. }
        | Filter::Unsharp { .. } => {
            let reach = job.params[0][1] as u32 * 3 + 1;
            ([reach; 2], 1)
        }
        Filter::MotionBlur { distance, .. } => {
            let reach = (distance.abs() / 2.0).ceil() as u32 + 2;
            ([reach; 2], 1)
        }
        Filter::LensBlur { .. } => ([ANYWHERE, job.params[0][1] as u32 + 1], 1),
        Filter::Mosaic { size } => ([0, 0], size.max(1)),
        Filter::Noise { .. } => ([0, 0], 1),
        _ if job.program == 4 => ([0, 0], 1),
        _ => ([ANYWHERE; 2], 1),
    };
    (width <= LARGEST && height <= LARGEST && job.weights.len() <= LARGEST as usize).then_some(job)
}

/// The pixels a directional blur of `steps` each way reads for one: four
/// a step. (Long ones over large layers take seconds on an integrated
/// GPU, so they are drawn in parts: see `FilterJob::reads`.)
fn along_reads(steps: i32) -> u32 {
    (steps.max(0) as u32 * 2 + 1) * 4
}

/// The filter shown and the pages it is drawn in.
#[derive(Default)]
pub(super) struct FilterPreview {
    wanted: Option<LayerFilter>,
    /// What the pages of `covered` hold: the filter (see
    /// [`LayerFilter::drawn`]) and the layer's page stamps.
    drawn: Option<(LayerFilter, u64)>,
    /// The page squares that hold `drawn`.
    covered: HashSet<[u32; 2]>,
    /// The page squares whose pages show, in place of the layer's own
    /// (`covered`, or what an earlier filter left until the new one is
    /// drawn).
    showing: HashSet<[u32; 2]>,
    /// What is being drawn in parts, and the page squares it covers
    /// (`[left, top, right, bottom]`); the pages keep what they held
    /// until it is all drawn.
    drawing: Option<(LayerFilter, u64, [u32; 4])>,
    /// The pages hold the filter wanted now.
    current: bool,
    /// Make the filter programs once a picture shows (see
    /// [`GpuCompositor::making_filter_programs`]).
    early: bool,
    /// The filter programs were started on this device.
    started: bool,
    pages: HashMap<[u32; 2], (Page, u64)>,
    /// The last render showed the filter.
    shown: Cell<bool>,
    /// The last render found the GPU ready to show a filter it was
    /// asked only to get ready for.
    warmed: Cell<bool>,
    /// The pages are ready to read this frame.
    ready: bool,
}

impl FilterPreview {
    pub(super) fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        for (_, (page, _)) in self.pages.drain() {
            gpu.free_page(PageKind::Color, page);
        }
        self.forget_drawn();
    }

    fn forget_drawn(&mut self) {
        self.drawn = None;
        self.covered.clear();
        self.showing.clear();
        self.drawing = None;
        self.ready = false;
        self.current = false;
    }

    pub(super) fn forget(&mut self) {
        self.started = false;
        self.pages.clear();
        self.forget_drawn();
    }

    pub(super) fn bytes(&self) -> u64 {
        self.pages.len() as u64 * u64::from(PAGE * PAGE * 4)
    }
}

impl GpuCompositor {
    /// Whether the GPU shows `filter`'s preview itself with nothing
    /// selected (on some layer): tonal corrections the composite program
    /// does, the blurs, Sharpen, Unsharp Mask, Mosaic, Noise and the
    /// distortions.
    #[must_use]
    pub fn previews_filter(filter: &Filter) -> bool {
        way(filter, false).is_some()
    }

    /// Whether the GPU shows `filter`'s preview itself on a layer of
    /// `size`, limited to a selection when `masked`.
    #[must_use]
    pub fn previews_filter_on(filter: &Filter, size: [u32; 2], masked: bool) -> bool {
        match way(filter, masked) {
            Some(Way::Correction) => true,
            Some(Way::Program) => job(filter, size).is_some(),
            None => false,
        }
    }

    /// Shows a layer with a filter on it from the next render on, in
    /// place of its own pixels, or with `None` the layer as it is again.
    /// A filter the GPU does not show ([`Self::previews_filter_on`])
    /// shows nothing.
    pub fn set_filter_preview(&mut self, wanted: Option<LayerFilter>) {
        self.filter_preview.wanted =
            wanted.filter(|wanted| way(&wanted.filter, wanted.mask.is_some()).is_some());
    }

    /// `true` when the last render showed the filter's preview, or, when
    /// it was asked only to get ready ([`LayerFilter::warm`]), when it is
    /// ready to show it.
    #[must_use]
    pub fn filter_preview_shown(&self) -> bool {
        self.filter_preview.shown.get() || self.filter_preview.warmed.get()
    }

    /// Makes the filter programs beside the interface once the first
    /// picture shows (its own program made first), so that a filter's
    /// dialog shows its preview on the GPU from the start.
    #[must_use]
    pub fn making_filter_programs(mut self) -> Self {
        self.filter_preview.early = true;
        self
    }

    /// The bytes of the pages the filter's preview is drawn in.
    #[must_use]
    pub fn filter_preview_bytes(&self) -> u64 {
        self.filter_preview.bytes()
    }

    /// A filter is being drawn in parts (for tests).
    #[cfg(test)]
    pub(crate) fn filter_drawing(&self) -> bool {
        self.filter_preview.drawing.is_some()
    }

    /// For a correction: the layer and the correction made a folder of
    /// their own among `layers`.
    pub(super) fn wrap_filtered(&self, layers: &mut [Layer<'_>]) {
        self.filter_preview.shown.set(false);
        self.filter_preview.warmed.set(false);
        let Some(wanted) = self.filter_preview.wanted else {
            return;
        };
        if way(&wanted.filter, wanted.mask.is_some()) != Some(Way::Correction) {
            return;
        }
        if wanted.warm {
            self.filter_preview.warmed.set(holds(layers, wanted.layer));
        } else if wrap(layers, wanted) {
            self.filter_preview.shown.set(true);
        }
    }

    /// For the filter program: its passes run over the layer's pages into
    /// the preview's when the filter or the layer's pages changed.
    pub(super) fn sync_filter(&mut self, gpu: &mut dyn CanvasGpu) -> Result<(), GpuRenderError> {
        let wanted = self
            .filter_preview
            .wanted
            .filter(|wanted| way(&wanted.filter, wanted.mask.is_some()) == Some(Way::Program));
        let Some(wanted) = wanted else {
            if !self.filter_preview.pages.is_empty() || self.filter_preview.drawn.is_some() {
                self.filter_preview.release(gpu);
                gpu.filter_done();
            }
            if self.filter_preview.early && !self.filter_preview.started {
                // Once a picture shows on the GPU (its own program made),
                // the filter programs are made beside the interface too,
                // so a filter's dialog shows its preview from the start.
                self.filter_preview.started = true;
                for (index, text) in programs().iter().enumerate() {
                    if gpu.filter_ready(PROGRAM_KEY + index as u64, text).is_err() {
                        break;
                    }
                }
            }
            return Ok(());
        };
        self.filter_preview.ready = false;
        self.filter_preview.current = false;
        let Some(paged) = self.slots.get(&Slot::Pixels(wanted.layer)) else {
            return Ok(());
        };
        let size = paged.size;
        let Some(job) = job(&wanted.filter, size) else {
            return Ok(());
        };
        let mask = match wanted.mask {
            Some(number) => match mask_of(number) {
                Some(mask) if mask.len() == size[0] as usize * size[1] as usize => Some(mask),
                _ => return Ok(()),
            },
            None => None,
        };
        let across = paged.across;
        let down = size[1].div_ceil(PAGE);
        let mut sources = Vec::new();
        let mut stamp = 0_u64;
        for (index, page) in paged.pages.iter().enumerate() {
            stamp = stamp.wrapping_mul(31).wrapping_add(paged.stamps[index]);
            if let Some(page) = page {
                let index = index as u32;
                sources.push(([index % across, index / across], *page));
            }
        }
        let preview = &mut self.filter_preview;
        if preview
            .drawn
            .is_some_and(|(drawn, _)| drawn.layer != wanted.layer)
        {
            preview.showing.clear();
        }
        let key = (wanted.drawn(), stamp);
        // The page squares the view needs, and those of them not drawn
        // with this filter yet.
        let needed = match wanted.view {
            Some([x0, y0, x1, y1]) => {
                let (x1, y1) = (x1.min(size[0]), y1.min(size[1]));
                if x0 >= x1 || y0 >= y1 {
                    [0, 0, 0, 0]
                } else {
                    [x0 / PAGE, y0 / PAGE, x1.div_ceil(PAGE), y1.div_ceil(PAGE)]
                }
            }
            None => [0, 0, across, down],
        };
        let same = preview.drawn == Some(key);
        let missing: Vec<[u32; 2]> = (needed[1]..needed[3])
            .flat_map(|sy| (needed[0]..needed[2]).map(move |sx| [sx, sy]))
            .filter(|square| !same || !preview.covered.contains(square))
            .collect();
        // What an earlier filter left shows until the new one is drawn.
        preview.ready = !preview.showing.is_empty();
        if missing.is_empty() {
            preview.ready = true;
            preview.current = true;
            return Ok(());
        }
        if wanted.warm {
            // Every program made beside the interface, so the filter
            // shows at once whatever the dialog is set to next.
            let mut ready = true;
            for (index, text) in programs().iter().enumerate() {
                ready &= gpu.filter_ready(PROGRAM_KEY + index as u64, text)?;
            }
            preview.warmed.set(ready);
            return Ok(());
        }
        let program = PROGRAM_KEY + job.program as u64;
        if !gpu.filter_ready(program, &programs()[job.program])? {
            return Ok(());
        }
        // A drawing under way for this filter is finished first, wherever
        // the view went meanwhile.
        let squares = match preview.drawing {
            Some((filter, had, squares)) if (filter, had) == key => squares,
            _ => missing
                .iter()
                .fold([u32::MAX, u32::MAX, 0, 0], |[x0, y0, x1, y1], &[x, y]| {
                    [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]
                }),
        };
        let start = preview.drawing != Some((key.0, key.1, squares));
        preview.drawing = Some((key.0, key.1, squares));
        let mut pages = Vec::new();
        for sy in squares[1]..squares[3] {
            for sx in squares[0]..squares[2] {
                let square = [sx, sy];
                let page = match preview.pages.get(&square) {
                    Some((page, _)) => *page,
                    None => {
                        let page = gpu.alloc_page(PageKind::Color)?;
                        preview.pages.insert(square, (page, 0));
                        page
                    }
                };
                pages.push((square, page));
            }
        }
        let area = [
            squares[0] * PAGE,
            squares[1] * PAGE,
            (squares[2] * PAGE).min(size[0]),
            (squares[3] * PAGE).min(size[1]),
        ];
        let done = gpu.draw_filter_part(
            program,
            &FilterJob {
                area,
                reach: job.reach,
                align: job.align,
                size,
                sources: &sources,
                params: &job.params,
                passes: job.passes,
                reads: job.reads,
                weights: &job.weights,
                pages: &pages,
                mask: wanted.mask.zip(mask.as_deref().map(Vec::as_slice)),
            },
            start,
        )?;
        if !done {
            return Ok(());
        }
        if !same {
            preview.covered.clear();
            preview.showing.clear();
        }
        for (square, page) in pages {
            self.stamp += 1;
            preview.pages.insert(square, (page, self.stamp));
            preview.covered.insert(square);
            preview.showing.insert(square);
        }
        // Pages that show nothing now go back.
        let unused: Vec<[u32; 2]> = preview
            .pages
            .keys()
            .filter(|square| !preview.showing.contains(*square))
            .copied()
            .collect();
        for square in unused {
            if let Some((page, _)) = preview.pages.remove(&square) {
                gpu.free_page(PageKind::Color, page);
            }
        }
        preview.drawing = None;
        preview.drawn = Some(key);
        preview.ready = true;
        preview.current = (needed[1]..needed[3])
            .all(|sy| (needed[0]..needed[2]).all(|sx| preview.covered.contains(&[sx, sy])));
        Ok(())
    }

    /// The word reading the filtered pages over the canvas tile at `tile`
    /// in place of layer `layer`'s own (placed at `offset`); `None` when
    /// the layer shows no filtered pages.
    pub(super) fn filter_word(
        &self,
        layer: Option<EntityId>,
        offset: [i64; 2],
        tile: [i64; 2],
        stamps: &Cell<u64>,
    ) -> Option<Option<[u32; 4]>> {
        let wanted = self.filter_preview.wanted?;
        if !self.filter_preview.ready || layer != Some(wanted.layer) {
            return None;
        }
        if self.filter_preview.current {
            self.filter_preview.shown.set(true);
        }
        // The preview's pages where they show, the layer's own elsewhere.
        let (pages, showing) = (&self.filter_preview.pages, &self.filter_preview.showing);
        let own = self.slots.get(&Slot::Pixels(wanted.layer));
        Some(
            paged_word(offset, tile, |x, y| {
                if x < 0 || y < 0 {
                    return (super::NO_PAGE, 0);
                }
                let square = [x as u32, y as u32];
                match pages.get(&square) {
                    Some((page, stamp)) if showing.contains(&square) => (page.0, *stamp),
                    _ => own.map_or((super::NO_PAGE, 0), |own| own.page(x, y)),
                }
            })
            .map(|(word, stamp)| {
                stamps.set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
                word
            }),
        )
    }
}

/// Whether raster layer `layer` is among `layers`.
fn holds(layers: &[Layer<'_>], layer: EntityId) -> bool {
    layers.iter().any(|found| match &found.source {
        Source::Group(members) => holds(members, layer),
        Source::Raster { .. } => found.id == Some(layer),
        _ => false,
    })
}

/// Makes raster layer `wanted.layer` among `layers` a folder of its own
/// with the correction on top; `true` when it was found.
fn wrap(layers: &mut [Layer<'_>], wanted: LayerFilter) -> bool {
    for layer in layers.iter_mut() {
        if let Source::Group(members) = &mut layer.source {
            if wrap(members, wanted) {
                return true;
            }
            continue;
        }
        if layer.id != Some(wanted.layer) || !matches!(layer.source, Source::Raster { .. }) {
            continue;
        }
        let source = std::mem::replace(&mut layer.source, Source::Group(Vec::new()));
        let mut inner = Layer::new(source, sue_model::picture::LayerStyle::default());
        inner.id = layer.id;
        inner.occupancy = layer.occupancy.take();
        let correction = Layer::new(
            Source::Correction(Correction::of(wanted.filter)),
            sue_model::picture::LayerStyle::default(),
        );
        layer.source = Source::Group(vec![inner, correction]);
        return true;
    }
    false
}
