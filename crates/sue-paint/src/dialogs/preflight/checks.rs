//! Inspect page metadata and saved text outlines. No flattening, drawing
//! into the document or switching tabs is needed to check a whole book.

use sue_core::{Arena, EntityId, Value};
use sue_model::picture;

use super::{canvas_bounds, visible_text};
use crate::pages::publishing::PageSpec;
use crate::print::{self, PrintSettings};
use crate::{doc, lettering, story};

#[derive(Clone, Debug)]
pub(super) struct Finding {
    pub message: String,
    pub layer: Option<EntityId>,
    pub bounds: Option<[f64; 4]>,
}

#[derive(Clone, Debug)]
pub(super) struct Page {
    pub id: EntityId,
    /// Which of the story's pages it is, from 0.
    pub index: usize,
    /// The first page of the book it is, counted from 1, and the last:
    /// two pages combined are two of them.
    pub number: usize,
    pub last: usize,
    pub spec: Option<PageSpec>,
    pub inner: Option<[f32; 4]>,
    pub findings: Vec<Finding>,
    pub checked: bool,
    pub printed: Option<[u32; 3]>,
    fixed: usize,
}

pub(super) fn mm(spec: PageSpec, pixels: f32) -> f32 {
    pixels * 25.4 / spec.dpi
}

pub(super) fn finished(spec: PageSpec) -> [f32; 2] {
    let [w, h] = spec.pixels.map(|n| n as f32);
    let [x, y, right, bottom] = spec.trim.unwrap_or([0., 0., w, h]);
    [mm(spec, right - x), mm(spec, bottom - y)]
}

fn inside(bounds: [f64; 4], area: [f32; 4]) -> bool {
    let [l, t, r, b] = area.map(f64::from);
    bounds[0] >= l && bounds[1] >= t && bounds[2] <= r && bounds[3] <= b
}

impl Page {
    pub(super) fn new(id: EntityId, index: usize, [number, last]: [usize; 2]) -> Self {
        Self {
            id,
            index,
            number,
            last,
            spec: None,
            inner: None,
            findings: Vec::new(),
            checked: false,
            fixed: 0,
            printed: None,
        }
    }

    /// Its number as the Page Manager shows it.
    pub(super) fn label(&self) -> String {
        story::number_text([self.number, self.last])
    }

    fn warn(&mut self, message: String) {
        self.findings.push(Finding {
            message,
            layer: None,
            bounds: None,
        });
    }

    /// Returns whether the installed-font search is still running.
    pub(super) fn check(&mut self, arena: &Arena, reference: Option<(usize, PageSpec)>) -> bool {
        self.checked = true;
        self.spec = PageSpec::read(arena, self.id);
        let Some(spec) = self.spec else {
            self.warn(tr!("publishing-page-unavailable", page = self.label()));
            self.fixed = self.findings.len();
            return false;
        };
        let spec = if spec
            .trim
            .is_some_and(|trim| !trim.iter().all(|n| n.is_finite()))
        {
            self.warn(tr!("preflight-clamped-bleed"));
            let clean = PageSpec { trim: None, ..spec };
            self.spec = Some(clean);
            clean
        } else {
            self.borders(arena, spec);
            spec
        };
        if let Some((first, other)) = reference
            && first != self.number
        {
            if (spec.dpi - other.dpi).abs() > 0.1 {
                self.warn(tr!(
                    "preflight-dpi-mismatch",
                    number = first,
                    dpi = other.dpi.round() as u32
                ));
            }
            // Allow a pixel of rounding at the coarser resolution.
            let tolerance = 25.4 / spec.dpi.min(other.dpi) + 0.001;
            let [w, h] = finished(other);
            let [here_w, here_h] = finished(spec);
            if !story::is_spread(arena, self.id)
                && ((here_w - w).abs() > tolerance || (here_h - h).abs() > tolerance)
            {
                self.warn(tr!(
                    "preflight-size-mismatch",
                    number = first,
                    width = format!("{w:.1}"),
                    height = format!("{h:.1}")
                ));
            }
        }
        let waiting = self.layers(arena, spec);
        self.fixed = self.findings.len();
        waiting
    }

    fn borders(&mut self, arena: &Arena, spec: PageSpec) {
        let Ok(entity) = arena.get_by_id(self.id) else {
            return;
        };
        if entity
            .property(picture::DPI)
            .and_then(Value::as_f64)
            .is_none()
        {
            self.warn(tr!("preflight-no-dpi"));
        }
        let Some(borders) = story::borders(arena, self.id) else {
            return;
        };
        self.inner = Some(borders.inner);
        let requested = |key, default| {
            entity
                .property(key)
                .and_then(Value::as_f64)
                .unwrap_or(default) as f32
        };
        let bleed = requested(story::PAGE_BLEED, story::DEFAULT_BLEED_MM);
        let inner = requested(story::PAGE_INNER, story::DEFAULT_INNER_MM);
        let actual = mm(spec, borders.trim[0]);
        if !bleed.is_finite() || bleed < 0. || (bleed - actual).abs() > 0.01 {
            self.warn(tr!("preflight-clamped-bleed"));
        } else if actual == 0. {
            self.warn(tr!("preflight-no-bleed"));
        }
        let inset = mm(spec, borders.inner[0] - borders.trim[0]);
        let settings = story::BorderSettings::of(entity);
        let invalid = if let Some(custom) = settings.inner {
            let dpi = entity
                .property(picture::DPI)
                .and_then(Value::as_f64)
                .unwrap_or(72.0);
            custom != custom.fitted(settings.trim_size(spec.pixels, dpi))
        } else {
            !inner.is_finite() || inner < 0. || (inner - inset).abs() > 0.01
        };
        if invalid || borders.inner[2] <= borders.inner[0] || borders.inner[3] <= borders.inner[1] {
            self.warn(tr!("preflight-inner-invalid"));
            self.inner = None;
        }
        // Page numbers are generated at export time, outside the text layer stack.
        for (number, at, size) in story::folios_for(arena, self.id) {
            let mut folio = lettering::Lettering::new(at, [0; 3]);
            folio.content = number;
            folio.size = size;
            folio.center = true;
            folio.justify = sue_type::raster::Justify::Middle;
            if let Some(bounds) = sue_type::raster::measure_text(&folio.spec()).bounds
                && !inside(bounds.map(f64::from), borders.trim)
            {
                self.findings.push(Finding {
                    message: tr!("preflight-folio", number = folio.content),
                    layer: None,
                    bounds: Some(bounds.map(f64::from)),
                });
            }
        }
    }

    fn layers(&mut self, arena: &Arena, spec: PageSpec) -> bool {
        let [w, h] = spec.pixels.map(|n| n as f32);
        let mut waiting = false;
        for layer in doc::layers(arena, self.id) {
            if let Some(source) = doc::linked::source(arena, layer.id) {
                if doc::linked::artwork(arena, source).is_none()
                    && super::text::included(arena, &layer)
                {
                    let message = if doc::linked::image_id(arena, layer.id).is_some() {
                        tr!("preflight-linked-fallback", name = layer.name)
                    } else {
                        tr!("preflight-linked-missing", name = layer.name)
                    };
                    self.findings.push(Finding {
                        message,
                        layer: Some(layer.id),
                        bounds: None,
                    });
                }
                continue;
            }
            let Some(ink) = visible_text(arena, layer) else {
                continue;
            };
            waiting |= ink.waiting;
            let bounds = ink.bounds.map(|b| canvas_bounds(b, ink.offset));
            let mut warn = |message| {
                self.findings.push(Finding {
                    message,
                    layer: Some(ink.layer),
                    bounds,
                })
            };
            if let Some(font) = ink.unavailable {
                warn(tr!("preflight-missing-font", name = ink.name, font = font));
            } else if ink.missing {
                warn(tr!("webtoon-glyphs", name = ink.name));
            }
            let Some(area) = bounds else { continue };
            if !inside(area, [0., 0., w, h]) {
                warn(tr!("webtoon-clipped-text", name = ink.name));
            } else if spec.trim.is_some_and(|trim| !inside(area, trim)) {
                warn(tr!("preflight-outside-trim", name = ink.name));
            } else if self.inner.is_some_and(|inner| !inside(area, inner)) {
                warn(tr!("preflight-inner", name = ink.name));
            }
        }
        waiting
    }

    /// Changing the paper or resolution target only recalculates placement.
    /// The saved ink and font measurements stay valid.
    pub(super) fn place(&mut self, print: Option<PrintSettings>, target: u32) {
        self.findings.truncate(self.fixed);
        let Some(spec) = self.spec else { return };
        self.printed = print.map(|print| {
            let (_, [x, y, width, height]) = print::place(&print, spec.pixels, spec.dpi);
            if x < -0.01 || y < -0.01 {
                self.warn(tr!("publishing-cropped"));
            }
            let ppi = spec.pixels[0] as f32 * 72. / width.max(0.0001);
            [width * 25.4 / 72., height * 25.4 / 72., ppi].map(|n| n.round() as u32)
        });
        let ppi = self.printed.map_or(spec.dpi.round() as u32, |p| p[2]);
        if ppi < target {
            self.warn(tr!("preflight-low-ppi", ppi = ppi, target = target));
        }
    }
}
