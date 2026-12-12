//! A layer shown with a filter on it while the filter's dialog is open,
//! drawn on the GPU in place of the layer's own pixels, which are not
//! touched:
//!
//! - a tonal correction the composite program does itself is laid on the
//!   layer alone: the layer and the correction become a folder of their
//!   own in the layers the program reads;
//! - a filter that looks round each pixel (the blurs, Sharpen, Unsharp
//!   Mask) runs `filters.wgsl` over the layer's pages into pages of its
//!   own, which the composite program reads in place of the layer's.
//!
//! What OK keeps is the CPU's [`Filter::apply`], as before.

use std::cell::Cell;
use std::collections::HashMap;

use sue_core::EntityId;
use sue_platform::{CanvasGpu, FilterJob, PAGE, Page, PageKind};

use super::super::gather::{Correction, Layer, Source};
use super::{GpuCompositor, GpuRenderError, Slot, mixing, paged_word};
use crate::filters::Filter;

/// The filter program's text and its number.
const PROGRAM: &str = include_str!("../../filters.wgsl");
const PROGRAM_KEY: u64 = 0x5375_655f_6669_6c74;

/// A layer and the filter it shows with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerFilter {
    /// The raster layer.
    pub layer: EntityId,
    /// The filter, as its dialog has it now.
    pub filter: Filter,
}

/// How the GPU shows a filter.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// A correction the composite program does.
    Correction,
    /// A blur's passes: what (0 blur, 1 sharpen, 2 unsharp mask), the
    /// blur's radius, the amount and the threshold (of 255).
    Passes([f32; 4]),
}

fn way(filter: &Filter) -> Option<Way> {
    let passes = |what: f32, radius: f32, amount: f32, threshold: f32| {
        Some(Way::Passes([what, radius, amount, threshold]))
    };
    match *filter {
        Filter::GaussianBlur { radius } => passes(0.0, radius, 0.0, 0.0),
        Filter::Smooth => passes(0.0, 0.7, 0.0, 0.0),
        Filter::Sharpen { amount } => passes(1.0, 1.0, amount, 0.0),
        Filter::Unsharp {
            radius,
            amount,
            threshold,
        } => passes(
            2.0,
            radius.max(0.5),
            amount,
            threshold.clamp(0.0, 1.0) * 255.0,
        ),
        _ if filter.to_text().is_some()
            && (filter.per_channel() || mixing(filter, super::NO_PAGE).is_some()) =>
        {
            Some(Way::Correction)
        }
        _ => None,
    }
}

/// The box radius of `blur`'s three passes for a blur of `radius`.
fn box_radius(radius: f32) -> f32 {
    ((radius * radius * 4.0 / 3.0 + 1.0).sqrt() / 2.0)
        .round()
        .max(1.0)
}

/// The filter shown and the pages it is drawn in.
#[derive(Default)]
pub(super) struct FilterPreview {
    wanted: Option<LayerFilter>,
    /// What the pages hold: the filter and the layer's page stamps.
    drawn: Option<(LayerFilter, u64)>,
    pages: HashMap<[u32; 2], (Page, u64)>,
    /// The last render showed the filter.
    shown: Cell<bool>,
    /// The pages are ready to read this frame.
    ready: bool,
}

impl FilterPreview {
    pub(super) fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        for (_, (page, _)) in self.pages.drain() {
            gpu.free_page(PageKind::Color, page);
        }
        self.drawn = None;
        self.ready = false;
    }

    pub(super) fn forget(&mut self) {
        self.pages.clear();
        self.drawn = None;
        self.ready = false;
    }

    pub(super) fn bytes(&self) -> u64 {
        self.pages.len() as u64 * u64::from(PAGE * PAGE * 4)
    }
}

impl GpuCompositor {
    /// Whether the GPU shows `filter`'s preview itself (with no
    /// selection): tonal corrections the composite program does, the
    /// blurs, Sharpen and Unsharp Mask.
    #[must_use]
    pub fn previews_filter(filter: &Filter) -> bool {
        way(filter).is_some()
    }

    /// Shows a layer with a filter on it from the next render on, in
    /// place of its own pixels, or with `None` the layer as it is again.
    /// A filter the GPU does not show ([`Self::previews_filter`]) shows
    /// nothing.
    pub fn set_filter_preview(&mut self, wanted: Option<LayerFilter>) {
        self.filter_preview.wanted = wanted.filter(|wanted| way(&wanted.filter).is_some());
    }

    /// `true` when the last render showed the filter's preview.
    #[must_use]
    pub fn filter_preview_shown(&self) -> bool {
        self.filter_preview.shown.get()
    }

    /// For a correction: the layer and the correction made a folder of
    /// their own among `layers`.
    pub(super) fn wrap_filtered(&self, layers: &mut [Layer<'_>]) {
        self.filter_preview.shown.set(false);
        let Some(wanted) = self.filter_preview.wanted else {
            return;
        };
        if way(&wanted.filter) != Some(Way::Correction) {
            return;
        }
        if wrap(layers, wanted) {
            self.filter_preview.shown.set(true);
        }
    }

    /// For a blur: its passes run over the layer's pages into the
    /// preview's when the filter or the layer's pages changed.
    pub(super) fn sync_filter(&mut self, gpu: &mut dyn CanvasGpu) -> Result<(), GpuRenderError> {
        let wanted = self
            .filter_preview
            .wanted
            .and_then(|wanted| match way(&wanted.filter) {
                Some(Way::Passes(settings)) => Some((wanted, settings)),
                _ => None,
            });
        let Some((wanted, settings)) = wanted else {
            if !self.filter_preview.pages.is_empty() || self.filter_preview.drawn.is_some() {
                self.filter_preview.release(gpu);
                gpu.filter_done();
            }
            return Ok(());
        };
        self.filter_preview.ready = false;
        let Some(paged) = self.slots.get(&Slot::Pixels(wanted.layer)) else {
            return Ok(());
        };
        let size = paged.size;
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
        if self.filter_preview.drawn == Some((wanted, stamp)) {
            self.filter_preview.ready = true;
            return Ok(());
        }
        if !gpu.filter_ready(PROGRAM_KEY, PROGRAM)? {
            return Ok(());
        }
        let mut pages = Vec::new();
        for sy in 0..down {
            for sx in 0..across {
                let square = [sx, sy];
                let page = match self.filter_preview.pages.get(&square) {
                    Some((page, _)) => *page,
                    None => gpu.alloc_page(PageKind::Color)?,
                };
                self.stamp += 1;
                self.filter_preview.pages.insert(square, (page, self.stamp));
                pages.push((square, page));
            }
        }
        let [what, radius, amount, threshold] = settings;
        gpu.draw_filter(
            PROGRAM_KEY,
            &FilterJob {
                size,
                sources: &sources,
                params: &[[what, box_radius(radius), amount, threshold]],
                passes: 6,
                weights: &[1.0],
                pages: &pages,
            },
        )?;
        self.filter_preview.drawn = Some((wanted, stamp));
        self.filter_preview.ready = true;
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
        self.filter_preview.shown.set(true);
        let pages = &self.filter_preview.pages;
        Some(
            paged_word(offset, tile, |x, y| {
                if x < 0 || y < 0 {
                    return (super::NO_PAGE, 0);
                }
                pages
                    .get(&[x as u32, y as u32])
                    .map_or((super::NO_PAGE, 0), |(page, stamp)| (page.0, *stamp))
            })
            .map(|(word, stamp)| {
                stamps.set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
                word
            }),
        )
    }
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
