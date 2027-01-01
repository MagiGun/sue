//! The filter dialogs: their settings with a live preview, the quick
//! looks' gallery, the gradient map's stops and sets, and keeping a
//! filter's result.
//!
//! Every control is one of Sue's own (`sue_wm::ui`): it shows a focus
//! ring when the keys reach it, and a tooltip with its name.

use egui::{Rect, Sense, Ui, pos2, vec2};
use sue_core::{EntityId, RasterTile2D};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Radius, Space, TextRole, Tip};
use sue_wm::{AppletContext, Theme, widgets};

use super::Outcome;
use crate::doc;
use crate::filters::{Filter, LEVELS_SAME, SMART_LEVELS};
use crate::gradient_bar::{GradientLibrary, gradient_bar, looks_alike, paint_gradient, stop_ui};
use crate::gradient_map::GradientMap;
use crate::select::Selection;
use crate::studio::SuePaint;
use crate::studio::later::{Done, pixels, takes_long};

pub(crate) mod reduce;

/// Small pictures for a dialog's gallery, uploaded once.
#[derive(Clone, Default)]
pub(crate) struct Thumbs(pub Vec<egui::TextureHandle>);

impl std::fmt::Debug for Thumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Thumbs({})", self.0.len())
    }
}

/// A filter's dialog: the settings, the layer it previews on and the
/// layer's pixels from before.
#[derive(Clone, Debug)]
pub(crate) struct FilterDialog {
    pub filter: Filter,
    pub layer: EntityId,
    /// The layer when the dialog opened, shared with the preview's worker,
    /// which Cancel puts back: it has every bit of a picture of 16 bits a
    /// channel.
    pub held: RasterTile2D,
    pub size: [u32; 2],
    pub selection: Option<Selection>,
    pub offset: [i64; 2],
    /// The settings whose whole preview the layer's pixels hold.
    pub shown: Option<Filter>,
    /// The layer's pixels are not as they were (a preview, or part of
    /// one, is in them).
    pub dirty: bool,
    /// The settings last asked of the preview's worker.
    pub asked: Option<Filter>,
    /// Makes the preview beside the interface, made when first needed.
    pub previewer: Option<std::sync::Arc<sue_picture::filter_preview::Previewer>>,
    /// The GPU was asked to show the preview, and the settings it was
    /// last asked for.
    pub on_gpu: Option<Filter>,
    /// The GPU said it is ready to show the preview (its filter program
    /// is made); until then the CPU's preview shows.
    pub gpu_ready: bool,
    /// The selection as the GPU's preview mixes by it, lent to it by
    /// this number, made when first needed.
    pub mask: Option<(u64, std::sync::Arc<Vec<u8>>)>,
    pub preview: bool,
    /// The quick looks' small previews of this layer, made once.
    pub thumbs: Thumbs,
    /// It works on a merged layer made for it (Apply to all): Cancel
    /// takes that layer away again.
    pub merged: bool,
    /// The main and sub drawing colors when it opened, for gradient stops
    /// that take them.
    pub colors: [[u8; 3]; 2],
    /// The layer, small, for the pad that places a blur's centre.
    pub pad: Thumbs,
    /// Where the colors of Reduce Colors come from.
    pub reducing: Option<Box<reduce::Reducing>>,
}

impl FilterDialog {
    pub(crate) fn new(
        filter: Filter,
        layer: EntityId,
        raster: RasterTile2D,
        selection: Option<Selection>,
        offset: [i64; 2],
    ) -> Self {
        Self {
            filter: filter.upgraded(),
            layer,
            size: [raster.width(), raster.height()],
            held: raster,
            selection,
            offset,
            shown: None,
            dirty: false,
            asked: None,
            previewer: None,
            on_gpu: None,
            gpu_ready: false,
            mask: None,
            preview: true,
            thumbs: Thumbs::default(),
            merged: false,
            colors: [[0, 0, 0], [255, 255, 255]],
            pad: Thumbs::default(),
            reducing: None,
        }
    }

    /// The same dialog with the drawing colors `main` and `sub`: gradient
    /// stops that take them show them.
    #[must_use]
    pub(crate) fn with_colors(mut self, main: [u8; 3], sub: [u8; 3]) -> Self {
        self.colors = [main, sub];
        if let Filter::Gradient { map } = &mut self.filter {
            *map = map.with_colors(main, sub);
        }
        self
    }

    /// Makes the layer show `pixels` (not history).
    fn show(&self, cx: &mut AppletContext<'_>, pixels: &RasterTile2D) {
        if let Some(raster) = doc::raster_mut(&mut cx.world.arena, self.layer) {
            *raster = pixels.clone();
        }
    }

    /// Writes `pixels` (`rect` of the layer, `[x0, y0, x1, y1]`) into the
    /// layer in place: only the tiles it touches count as changed.
    fn show_part(&self, cx: &mut AppletContext<'_>, rect: [u32; 4], pixels: &[u8]) {
        let width = self.size[0] as usize;
        let row = (rect[2] - rect[0]) as usize * 4;
        if let Some(bytes) = doc::raster_mut(&mut cx.world.arena, self.layer)
            .and_then(|raster| {
                raster.bytes_mut_in([rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]])
            })
            .filter(|bytes| bytes.len() == self.size[0] as usize * self.size[1] as usize * 4)
        {
            for (y, from) in (rect[1] as usize..rect[3] as usize).zip(pixels.chunks_exact(row)) {
                let at = (y * width + rect[0] as usize) * 4;
                bytes[at..at + row].copy_from_slice(from);
            }
        }
    }

    /// Shows the setting live on the layer: the preview's worker makes it
    /// from the pixels from before (the part on screen, `visible` in the
    /// layer's pixels, first) and the last one it finished is written into
    /// the layer meanwhile, so the interface never waits for a filter.
    /// Answers whether a preview is still being made.
    pub(super) fn show_preview(
        &mut self,
        cx: &mut AppletContext<'_>,
        visible: Option<[u32; 4]>,
    ) -> bool {
        let wanted = self.preview.then_some(self.filter);
        let Some(filter) = wanted else {
            if self.dirty {
                self.show(cx, &self.held);
                self.dirty = false;
            }
            self.shown = None;
            self.asked = None;
            return false;
        };
        if self.shown == wanted && self.asked == wanted {
            return false;
        }
        let previewer = self.previewer.get_or_insert_with(|| {
            std::sync::Arc::new(sue_picture::filter_preview::Previewer::new(
                sue_picture::filter_preview::Source {
                    before: self.held.clone(),
                    selection: self.selection.clone().map(std::sync::Arc::new),
                    offset: self.offset,
                },
            ))
        });
        let previewer = std::sync::Arc::clone(previewer);
        if self.asked != wanted {
            previewer.want(filter, visible);
            self.asked = wanted;
        }
        if let Some(done) = previewer.take() {
            self.dirty = true;
            self.shown = (done.whole && done.filter == filter).then_some(filter);
            let format = sue_core::PixelFormat::Rgba8;
            if done.whole && !self.held.is_deep() && self.held.format() == format {
                let [width, height] = self.size;
                if let Ok(whole) = RasterTile2D::from_bytes(width, height, format, done.pixels) {
                    self.show(cx, &whole);
                }
            } else {
                self.show_part(cx, done.rect, &done.pixels);
            }
        }
        previewer.busy() || self.shown != wanted
    }

    /// The number of the selection lent to the GPU's preview, when
    /// something is selected.
    fn gpu_mask(&mut self) -> Option<u64> {
        let selection = self.selection.as_ref()?;
        let (number, _) = self.mask.get_or_insert_with(|| {
            let cover = std::sync::Arc::new(sue_picture::filter_preview::cover(
                selection,
                self.size,
                self.offset,
            ));
            (crate::composite::gpu::LayerFilter::lend_mask(&cover), cover)
        });
        Some(*number)
    }

    /// The layer's pixels as they were, when a preview is in them.
    fn take_back(&mut self, cx: &mut AppletContext<'_>) {
        if self.dirty {
            self.show(cx, &self.held);
            self.dirty = false;
        }
        self.shown = None;
        self.asked = None;
    }
}

/// A layer a filter is run on: its pixels and where they lie in the
/// picture.
#[derive(Clone, Debug)]
pub(crate) struct Filtered {
    pub id: EntityId,
    pub held: RasterTile2D,
    pub offset: [i64; 2],
}

/// `layer`, which lies at `offset` in the picture, with `filter` applied
/// at its own depth, within `selection`.
pub(crate) fn filtered(
    layer: &RasterTile2D,
    filter: Filter,
    selection: Option<&Selection>,
    offset: [i64; 2],
) -> Option<RasterTile2D> {
    let (width, height) = (layer.width(), layer.height());
    let mut samples = crate::depth::Samples::of(layer)?;
    crate::at_depth!(samples.pixels(), pixels => {
        filter.apply(pixels, width, height, selection, offset);
    });
    samples.into_raster([width, height], layer.format()).ok()
}

/// How large a filter's dialog is before the screen clamps it, so every
/// control and OK and Cancel fit.
pub(super) fn dialog_size(filter: &Filter) -> egui::Vec2 {
    vec2(width(filter), rows(filter).mul_add(ROW, BASE))
}

/// How large a correction layer's dialog is.
pub(super) fn correction_size(filter: &Filter) -> egui::Vec2 {
    vec2(width(filter), rows(filter).mul_add(ROW, BASE - ROW))
}

/// A dialog's width: the gradient map's two columns need more.
fn width(filter: &Filter) -> f32 {
    match filter.upgraded() {
        Filter::Gradient { .. } => WIDE,
        _ => NARROW,
    }
}

/// The width of most filter dialogs, and of the gradient map's.
const NARROW: f32 = 400.0;
const WIDE: f32 = 680.0;

/// A row of controls in a dialog, with its gap.
const ROW: f32 = 38.0;
/// The dialog's frame, its title and the row of OK and Cancel.
const BASE: f32 = 190.0;

/// How many rows of controls a filter's settings take.
fn rows(filter: &Filter) -> f32 {
    match filter.upgraded() {
        Filter::Gradient { .. } => 12.0,
        Filter::Reduce(_) => 9.0,
        Filter::ChannelLevels { .. } => 8.0,
        Filter::ToneCurve { .. } => 8.0,
        Filter::Artistic { .. } => 11.5,
        Filter::RadialBlur { .. } | Filter::ZoomBlur { .. } => 8.0,
        Filter::PerlinNoise { .. } => 6.0,
        Filter::DropShadow { .. } => 6.0,
        Filter::FocusLines { .. } | Filter::SpeedLines { .. } => 5.0,
        Filter::ColorBalance { .. } | Filter::SmartSmooth { .. } | Filter::Glow { .. } => 4.0,
        _ => 3.0,
    }
}

// ----- Keeping the result ----------------------------------------------------------

impl SuePaint {
    /// Keeps `dialog`'s result on its layer and, for a tonal correction,
    /// on every layer picked with it (Clip Studio Paint 5.0), as one step.
    pub(crate) fn keep_filter(&mut self, cx: &mut AppletContext<'_>, dialog: &FilterDialog) {
        let filter = dialog.filter;
        if let Filter::Gradient { map } = &filter {
            self.gradients.keep(map);
        }
        let mut layers = vec![Filtered {
            id: dialog.layer,
            held: dialog.held.clone(),
            offset: dialog.offset,
        }];
        let few = matches!(filter, Filter::Reduce(_));
        let every = dialog.reducing.as_ref().filter(|state| state.every);
        if let Some(state) = every {
            let others = state.layers.iter().filter(|layer| layer.id != dialog.layer);
            layers.extend(others.cloned());
        } else if (few || filter.to_text().is_some()) && !dialog.merged {
            layers.extend(self.picked_too(&cx.world.arena, dialog.layer));
        }
        // The preview stays until the result is there.
        let (layer, mask) = (dialog.layer, dialog.mask.clone());
        let held = dialog.dirty.then(|| dialog.held.clone());
        let back = Box::new(move |paint: &mut Self, cx: &mut AppletContext<'_>| {
            paint.gpu.end_filter_previews();
            drop(mask);
            if let Some(held) = held
                && let Some(raster) = doc::raster_mut(&mut cx.world.arena, layer)
            {
                *raster = held;
            }
        });
        let selection = dialog.selection.clone();
        self.filter_layers(cx, (filter, filter.label()), layers, selection, Some(back));
    }

    /// Runs a filter on `layers`, within `selection`, as one step of its
    /// name; `back` takes away what a preview left, right before.
    pub(crate) fn filter_layers(
        &mut self,
        cx: &mut AppletContext<'_>,
        (filter, label): (Filter, String),
        layers: Vec<Filtered>,
        selection: Option<Selection>,
        back: Option<Done>,
    ) {
        let size = |layer: &Filtered| pixels([layer.held.width(), layer.held.height()]);
        let long = takes_long(layers.iter().map(size).sum());
        let name = label.clone();
        self.later_after(cx, &label, long, back, move |_, stop| {
            let mut edits = Vec::new();
            for layer in &layers {
                if stop() {
                    break;
                }
                let after = filtered(&layer.held, filter, selection.as_ref(), layer.offset)
                    .ok_or_else(|| tr!("only-raster-layers-can-change"))?;
                edits.extend(doc::replaced(layer.id, &name, &layer.held, after));
            }
            let mut edits = edits.into_iter();
            let made = edits
                .next()
                .map(|first| edits.fold(first, |all, edit| all.then(edit)));
            Ok(Self::kept(made, name.clone()))
        });
    }

    /// The other unlocked raster layers picked with `layer`.
    pub(crate) fn picked_too(&self, arena: &sue_core::Arena, layer: EntityId) -> Vec<Filtered> {
        let (Some(picture), Some(doc)) = (self.picture(), self.doc()) else {
            return Vec::new();
        };
        doc::layers(arena, picture)
            .into_iter()
            .filter(|info| {
                info.id != layer
                    && doc.picked.contains(&info.id)
                    && info.kind == sue_model::picture::LayerKind::Raster
                    && !info.locked
                    && !doc::is_folder(arena, info.id)
            })
            .filter_map(|info| {
                Some(Filtered {
                    id: info.id,
                    held: doc::held(arena, info.id)?,
                    offset: info.style.offset,
                })
            })
            .collect()
    }

    /// A filter's dialog, with the gradient sets read on first use.
    pub(super) fn filter_dialog_ui(
        &mut self,
        ui: &mut Ui,
        dialog: &mut FilterDialog,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        self.gradients.load(crate::colorsets::folder(cx));
        filter_ui(ui, dialog, &mut self.gradients, theme)
    }

    /// The settings of a correction, with the gradient sets.
    pub(crate) fn correction_rows(
        &mut self,
        ui: &mut Ui,
        filter: &mut Filter,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) {
        self.gradients.load(crate::colorsets::folder(cx));
        let mut pad = Thumbs::default();
        filter_params(
            ui,
            filter,
            &mut Params {
                colors: [self.main, self.sub],
                library: Some(&mut self.gradients),
                layer: None,
                pad: &mut pad,
            },
            theme,
        );
    }

    /// A correction layer's dialog, with the gradient sets.
    pub(super) fn correction_dialog_ui(
        &mut self,
        ui: &mut Ui,
        filter: &mut Filter,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        let mut outcome = Outcome::Open;
        self.correction_rows(ui, filter, cx, theme);
        note(ui, &tr!("changes-every-layer-under-one"), theme);
        ok_cancel(ui, &mut outcome, theme);
        if outcome == Outcome::Ok
            && let Filter::Gradient { map } = filter
        {
            self.gradients.keep(map);
        }
        outcome
    }
}

// ----- Controls -----------------------------------------------------------------

/// What a filter's settings can reach besides the filter.
struct Params<'a> {
    /// The main and sub drawing colors.
    colors: [[u8; 3]; 2],
    /// The gradient sets.
    library: Option<&'a mut GradientLibrary>,
    /// The layer's pixels and size, for the centre pad.
    layer: Option<(&'a [u8], [u32; 2])>,
    /// The centre pad's picture.
    pad: &'a mut Thumbs,
}

/// The room a slider's name takes, so the longest of them fit and the
/// tracks of a dialog line up.
fn label_room(theme: &Theme) -> f32 {
    theme.space(Space::P8) * 15.0
}

/// Where a filter dialog keeps the values it opened with, its sliders'
/// defaults, and the pass it was last shown in.
const OPENING_VALUES: &str = "sue-paint-filter-opening-values";

/// Forgets the values a filter dialog opened with once it was not shown
/// in the pass before, so the next dialog's sliders take the values that
/// one opens with as their defaults.
fn forget_opening_values_of_a_closed_dialog(ui: &Ui) {
    let pass = ui.ctx().cumulative_pass_nr();
    let shown = egui::Id::unique((OPENING_VALUES, "pass"));
    ui.data_mut(|data| {
        let last = data.get_temp::<u64>(shown);
        if last.is_none_or(|last| last + 1 < pass) {
            data.remove::<std::collections::HashMap<String, f64>>(egui::Id::unique(OPENING_VALUES));
        }
        data.insert_temp(shown, pass);
    });
}

/// The value the slider `salt` had when its dialog opened: what Ctrl+click
/// and Reset to Default put back. Any filter-like dialog's sliders use it.
pub(super) fn opened_with(ui: &Ui, salt: &str, value: f64) -> f64 {
    forget_opening_values_of_a_closed_dialog(ui);
    ui.data_mut(|data| {
        *data
            .get_temp_mut_or_default::<std::collections::HashMap<String, f64>>(egui::Id::unique(
                OPENING_VALUES,
            ))
            .entry(salt.to_owned())
            .or_insert(value)
    })
}

/// The unit after a filter slider's number, by what the slider holds:
/// degrees for angles and hues, percent for shares given out of 100,
/// pixels for widths and spacings (the names carry no unit).
fn unit_of(salt: &str) -> String {
    match salt {
        "angle" | "hue" => tr!("degrees-short"),
        "center-x" | "center-y" | "tone-density" => tr!("lt-percent"),
        "width" | "dot-spacing" => tr!("px"),
        _ => String::new(),
    }
}

/// A slider for `value` with its name before it and in its tooltip.
fn number(
    ui: &mut Ui,
    salt: &str,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    theme: &Theme,
) -> bool {
    let mut wide = f64::from(*value);
    let range = f64::from(*range.start())..=f64::from(*range.end());
    // A direction a whole turn wide (Motion Blur's, the speed lines')
    // shows a small dial before the track.
    let angle = ui::whole_turn(&range);
    let default = opened_with(ui, salt, wide);
    let mut slider = ui::slider(("sue-paint-filter", salt), &mut wide, range);
    if angle {
        slider = slider.angle(ui::Zero::Right);
    }
    let unit = unit_of(salt);
    let response = slider
        .suffix(&unit)
        .label(label)
        .label_width(label_room(theme))
        .decimals(decimals)
        .default_value(default)
        .show(ui, theme);
    let changed = response.changed();
    ui::tooltip(response, &Tip::new(label), theme);
    if changed {
        *value = wide as f32;
    }
    changed
}

/// [`number`], its values mapped by their logarithm (sizes).
fn size(
    ui: &mut Ui,
    salt: &str,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    theme: &Theme,
) -> bool {
    let mut wide = f64::from(*value);
    let default = opened_with(ui, salt, wide);
    let response = ui::slider(
        ("sue-paint-filter", salt),
        &mut wide,
        f64::from(*range.start())..=f64::from(*range.end()),
    )
    .label(label)
    .label_width(label_room(theme))
    .decimals(1)
    .logarithmic()
    .suffix(&unit_of(salt))
    .default_value(default)
    .show(ui, theme);
    let changed = response.changed();
    ui::tooltip(response, &Tip::new(label), theme);
    if changed {
        *value = wide as f32;
    }
    changed
}

/// A slider for a whole number.
fn whole(
    ui: &mut Ui,
    salt: &str,
    label: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    theme: &Theme,
) -> bool {
    let mut wide = f64::from(*value);
    let default = opened_with(ui, salt, wide);
    let response = ui::slider(
        ("sue-paint-filter", salt),
        &mut wide,
        f64::from(*range.start())..=f64::from(*range.end()),
    )
    .label(label)
    .label_width(label_room(theme))
    .step(1.0)
    .default_value(default)
    .show(ui, theme);
    let changed = response.changed();
    ui::tooltip(response, &Tip::new(label), theme);
    if changed {
        *value = wide.round() as u32;
    }
    changed
}

/// A strip of `options`, `chosen` the one that holds.
fn choice(ui: &mut Ui, salt: &str, options: &[String], chosen: &mut u8, theme: &Theme) -> bool {
    let answer = ui::segmented(
        ("sue-paint-filter", salt),
        options,
        Some(usize::from(*chosen)),
    )
    .show(ui, theme);
    let name = options
        .get(usize::from(*chosen))
        .cloned()
        .unwrap_or_default();
    ui::tooltip(answer.response, &Tip::new(&name), theme);
    match answer.picked {
        Some(index) if index != usize::from(*chosen) => {
            *chosen = index as u8;
            true
        }
        _ => false,
    }
}

/// A checkbox for `value`.
fn check(ui: &mut Ui, salt: &str, label: &str, value: &mut bool, theme: &Theme) -> bool {
    let response = ui::checkbox(("sue-paint-filter", salt), label, *value).show(ui, theme);
    let clicked = response.clicked();
    ui::tooltip(response, &Tip::new(label), theme);
    if clicked {
        *value = !*value;
    }
    clicked
}

/// A color swatch that opens the color wheel, with its name beside it.
fn color(ui: &mut Ui, salt: &str, label: &str, rgb: &mut [u8; 3], theme: &Theme) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut rgba = [rgb[0], rgb[1], rgb[2], 255];
        let pick = sue_wm::color_button(ui, ("sue-paint-filter", salt), &mut rgba, false, theme);
        if pick.changed {
            *rgb = [rgba[0], rgba[1], rgba[2]];
            changed = true;
        }
        ui.label(
            egui::RichText::new(label)
                .font(theme.text_font(TextRole::Body))
                .color(theme.text),
        );
    });
    changed
}

/// A line of muted text under the settings.
fn note(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        egui::RichText::new(text)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
}

/// A small heading over a group of settings.
fn heading(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        egui::RichText::new(text)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
}

/// OK and Cancel, OK the primary one, at the right.
fn ok_cancel(ui: &mut Ui, outcome: &mut Outcome, theme: &Theme) {
    ui.add_space(theme.space(Space::P8));
    crate::dialogs::button_row(ui, |ui| {
        let cancel = tr!("cancel");
        let response = ui::button("sue-paint-filter-cancel", &cancel).show(ui, theme);
        if response.clicked() {
            *outcome = Outcome::Cancel;
        }
        ui::tooltip(response, &Tip::new(&cancel).shortcut("Esc"), theme);
        let ok = tr!("ok");
        let response = ui::button("sue-paint-filter-ok", &ok)
            .primary()
            .show(ui, theme);
        if response.clicked() {
            *outcome = Outcome::Ok;
        }
        ui::tooltip(response, &Tip::new(&ok).shortcut("Enter"), theme);
    });
}

// ----- Each filter's settings ----------------------------------------------------------

/// A filter's or correction's settings.
fn filter_params(ui: &mut Ui, filter: &mut Filter, params: &mut Params<'_>, theme: &Theme) {
    // The forms a dialog edits: Level Correction with its channels and
    // Gradient Map with stops.
    *filter = filter.upgraded();
    match filter {
        Filter::BrightnessContrast {
            brightness,
            contrast,
        } => {
            number(
                ui,
                "brightness",
                &tr!("brightness"),
                brightness,
                -1.0..=1.0,
                2,
                theme,
            );
            number(
                ui,
                "contrast",
                &tr!("contrast"),
                contrast,
                -1.0..=1.0,
                2,
                theme,
            );
        }
        Filter::HueSaturation {
            hue,
            saturation,
            luminosity,
        } => {
            number(ui, "hue", &tr!("hue"), hue, -180.0..=180.0, 0, theme);
            number(
                ui,
                "saturation",
                &tr!("saturation"),
                saturation,
                -1.0..=1.0,
                2,
                theme,
            );
            number(
                ui,
                "luminosity",
                &tr!("luminosity"),
                luminosity,
                -1.0..=1.0,
                2,
                theme,
            );
        }
        Filter::Posterize { levels } => {
            whole(ui, "levels", &tr!("filter-levels"), levels, 2..=32, theme);
        }
        Filter::Binarize { threshold } => {
            number(
                ui,
                "threshold",
                &tr!("threshold"),
                threshold,
                0.0..=1.0,
                2,
                theme,
            );
        }
        Filter::GaussianBlur { radius } => {
            size(ui, "radius", &tr!("radius"), radius, 0.5..=100.0, theme);
        }
        Filter::Mosaic { size: block } => {
            whole(ui, "block", &tr!("block-size"), block, 2..=200, theme);
        }
        Filter::MotionBlur { angle, distance } => {
            number(ui, "angle", &tr!("angle"), angle, 0.0..=360.0, 0, theme);
            number(
                ui,
                "distance",
                &tr!("distance"),
                distance,
                1.0..=200.0,
                0,
                theme,
            );
        }
        Filter::RadialBlur { angle, center } => {
            number(ui, "angle", &tr!("angle"), angle, 1.0..=90.0, 0, theme);
            center_pad(ui, center, params, theme);
        }
        Filter::ZoomBlur { amount, center } => {
            number(ui, "amount", &tr!("amount"), amount, 0.0..=1.0, 2, theme);
            center_pad(ui, center, params, theme);
        }
        Filter::Fisheye { amount } | Filter::Retro { amount } => {
            number(ui, "amount", &tr!("amount"), amount, 0.0..=1.0, 2, theme);
        }
        Filter::Pinch { amount } => {
            number(ui, "amount", &tr!("amount"), amount, -1.0..=1.0, 2, theme);
        }
        Filter::Dust { size: dust } => {
            whole(ui, "dust", &tr!("dust-size"), dust, 1..=100, theme);
        }
        Filter::LineWidth { by } => {
            number(ui, "width", &tr!("width"), by, -10.0..=10.0, 1, theme);
        }
        Filter::Wave {
            amplitude,
            wavelength,
        }
        | Filter::Ripple {
            amplitude,
            wavelength,
        } => {
            number(
                ui,
                "amplitude",
                &tr!("amplitude"),
                amplitude,
                0.0..=50.0,
                1,
                theme,
            );
            number(
                ui,
                "wavelength",
                &tr!("wavelength"),
                wavelength,
                2.0..=400.0,
                0,
                theme,
            );
        }
        Filter::Twirl { angle } => {
            number(ui, "angle", &tr!("angle"), angle, -720.0..=720.0, 0, theme);
        }
        Filter::ZigZag { amplitude, folds } => {
            number(
                ui,
                "amplitude",
                &tr!("amplitude"),
                amplitude,
                0.0..=100.0,
                1,
                theme,
            );
            number(ui, "folds", &tr!("folds"), folds, 1.0..=20.0, 1, theme);
        }
        Filter::SmartSmooth {
            strength,
            remove_noise,
        } => smart_smoothing(ui, strength, remove_noise, theme),
        Filter::Outline(outline) => {
            let name = tr!("pixel-outline-color");
            color(ui, "outline-color", &name, &mut outline.rgb, theme);
            let name = tr!("pixel-outline-inside");
            check(ui, "outline-inside", &name, &mut outline.inside, theme);
            let name = tr!("pixel-outline-corners");
            check(ui, "outline-corners", &name, &mut outline.corners, theme);
        }
        Filter::Quick { strength, .. } | Filter::JpegNoise { strength } => {
            number(
                ui,
                "strength",
                &tr!("strength"),
                strength,
                0.0..=1.0,
                2,
                theme,
            );
        }
        Filter::LensBlur { radius } => {
            whole(ui, "radius", &tr!("radius"), radius, 1..=64, theme);
        }
        Filter::Crystallize { size: cell } => {
            whole(ui, "cell", &tr!("cell-size"), cell, 2..=200, theme);
        }
        Filter::Polar { inverse } => {
            let mut way = u8::from(*inverse);
            let options = [tr!("rectangular-to-polar"), tr!("polar-to-rectangular")];
            if choice(ui, "polar", &options, &mut way, theme) {
                *inverse = way == 1;
            }
        }
        Filter::Aberration { shift } => {
            number(ui, "shift", &tr!("shift"), shift, 0.0..=40.0, 1, theme);
        }
        Filter::Glow {
            radius,
            strength,
            rgb,
        } => {
            number(
                ui,
                "glow-size",
                &tr!("glow-size"),
                radius,
                1.0..=200.0,
                0,
                theme,
            );
            number(
                ui,
                "glow-strength",
                &tr!("glow-strength"),
                strength,
                0.0..=2.0,
                2,
                theme,
            );
            color(ui, "glow-color", &tr!("filter-color"), rgb, theme);
        }
        Filter::DropShadow {
            dx,
            dy,
            blur,
            opacity,
            rgb,
        } => {
            number(
                ui,
                "across",
                &tr!("shadow-across"),
                dx,
                -200.0..=200.0,
                0,
                theme,
            );
            number(
                ui,
                "down",
                &tr!("shadow-down"),
                dy,
                -200.0..=200.0,
                0,
                theme,
            );
            number(
                ui,
                "soft",
                &tr!("shadow-softness"),
                blur,
                0.0..=100.0,
                0,
                theme,
            );
            number(ui, "opacity", &tr!("opacity"), opacity, 0.0..=1.0, 2, theme);
            color(ui, "shadow-color", &tr!("filter-color"), rgb, theme);
        }
        Filter::Inflate { size: round, depth } => {
            number(
                ui,
                "inflate-size",
                &tr!("inflate-size"),
                round,
                1.0..=100.0,
                0,
                theme,
            );
            number(
                ui,
                "inflate-depth",
                &tr!("inflate-depth"),
                depth,
                0.0..=1.0,
                2,
                theme,
            );
        }
        Filter::PerlinNoise {
            scale,
            amplitude,
            attenuation,
            repetition,
            offset,
        } => {
            size(ui, "scale", &tr!("scale"), scale, 2.0..=500.0, theme);
            number(
                ui,
                "amplitude",
                &tr!("amplitude"),
                amplitude,
                0.0..=2.0,
                2,
                theme,
            );
            number(
                ui,
                "attenuation",
                &tr!("attenuation"),
                attenuation,
                0.0..=1.0,
                2,
                theme,
            );
            whole(
                ui,
                "repetition",
                &tr!("repetition"),
                repetition,
                1..=8,
                theme,
            );
            number(
                ui,
                "offset-x",
                &tr!("offset-x"),
                &mut offset[0],
                -2000.0..=2000.0,
                0,
                theme,
            );
            number(
                ui,
                "offset-y",
                &tr!("offset-y"),
                &mut offset[1],
                -2000.0..=2000.0,
                0,
                theme,
            );
        }
        Filter::Unsharp {
            radius,
            amount,
            threshold,
        } => {
            number(ui, "radius", &tr!("radius"), radius, 0.5..=50.0, 1, theme);
            number(ui, "amount", &tr!("amount"), amount, 0.0..=5.0, 2, theme);
            number(
                ui,
                "threshold",
                &tr!("threshold"),
                threshold,
                0.0..=1.0,
                2,
                theme,
            );
        }
        Filter::LineExtraction {
            sensitivity,
            black,
            smooth,
        } => {
            number(
                ui,
                "sensitivity",
                &tr!("edge-sensitivity"),
                sensitivity,
                0.0..=1.0,
                2,
                theme,
            );
            number(ui, "black", &tr!("black-area"), black, 0.0..=1.0, 2, theme);
            number(
                ui,
                "smoothing",
                &tr!("smoothing"),
                smooth,
                0.5..=8.0,
                1,
                theme,
            );
        }
        Filter::Noise { amount } => {
            number(ui, "amount", &tr!("amount"), amount, 0.0..=1.0, 2, theme);
        }
        Filter::Sharpen { amount } => {
            number(ui, "amount", &tr!("amount"), amount, 0.0..=3.0, 2, theme);
        }
        Filter::ToneCurve {
            rgb,
            red,
            green,
            blue,
            channel,
        } => {
            let channels = channel_names();
            choice(ui, "curve-channel", &channels, channel, theme);
            let curve = match channel {
                1 => red,
                2 => green,
                3 => blue,
                _ => rgb,
            };
            let side = Density::of(ui).control_height() * 6.0;
            curve_ui(ui, ("tone-curve", *channel), curve, side, theme);
        }
        Filter::ChannelLevels { sets, channel } => {
            let channels = channel_names();
            choice(ui, "levels-channel", &channels, channel, theme);
            let set = &mut sets[usize::from((*channel).min(3))];
            heading(ui, &tr!("input"), theme);
            number(
                ui,
                "in-shadow",
                &tr!("shadow"),
                &mut set[0],
                0.0..=0.99,
                2,
                theme,
            );
            number(
                ui,
                "in-gamma",
                &tr!("gamma"),
                &mut set[2],
                0.1..=10.0,
                2,
                theme,
            );
            number(
                ui,
                "in-highlight",
                &tr!("highlight"),
                &mut set[1],
                0.01..=1.0,
                2,
                theme,
            );
            heading(ui, &tr!("output"), theme);
            number(
                ui,
                "out-shadow",
                &tr!("shadow"),
                &mut set[3],
                0.0..=1.0,
                2,
                theme,
            );
            number(
                ui,
                "out-highlight",
                &tr!("highlight"),
                &mut set[4],
                0.0..=1.0,
                2,
                theme,
            );
            let reset = tr!("reset-channel");
            let response = ui::button("sue-paint-levels-reset", &reset)
                .ghost()
                .enabled(*set != LEVELS_SAME)
                .show(ui, theme);
            if response.clicked() {
                *set = LEVELS_SAME;
            }
            ui::tooltip(response, &Tip::new(&reset), theme);
        }
        Filter::ColorBalance { shifts, range } => {
            let ranges = [tr!("shadow"), tr!("midtone"), tr!("highlight")];
            choice(ui, "balance-range", &ranges, range, theme);
            let shift = &mut shifts[usize::from((*range).min(2))];
            number(
                ui,
                "cyan-red",
                &tr!("cyan-to-red"),
                &mut shift[0],
                -1.0..=1.0,
                2,
                theme,
            );
            number(
                ui,
                "magenta-green",
                &tr!("magenta-to-green"),
                &mut shift[1],
                -1.0..=1.0,
                2,
                theme,
            );
            number(
                ui,
                "yellow-blue",
                &tr!("yellow-to-blue"),
                &mut shift[2],
                -1.0..=1.0,
                2,
                theme,
            );
        }
        Filter::Gradient { map } => gradient_ui(ui, map, params, theme),
        Filter::FocusLines {
            count,
            gap,
            width,
            jitter,
            seed,
            ..
        } => {
            whole(ui, "lines", &tr!("filter-lines"), count, 8..=600, theme);
            number(ui, "gap", &tr!("clear-middle"), gap, 0.0..=0.95, 2, theme);
            size(ui, "width", &tr!("width-px"), width, 0.5..=40.0, theme);
            number(
                ui,
                "jitter",
                &tr!("length-variation"),
                jitter,
                0.0..=1.0,
                2,
                theme,
            );
            whole(ui, "seed", &tr!("scatter"), seed, 1..=999, theme);
        }
        Filter::SpeedLines {
            count,
            angle,
            width,
            jitter,
            seed,
            ..
        } => {
            whole(ui, "lines", &tr!("filter-lines"), count, 4..=600, theme);
            number(ui, "angle", &tr!("angle"), angle, -180.0..=180.0, 0, theme);
            size(ui, "width", &tr!("width-px"), width, 0.5..=40.0, theme);
            number(
                ui,
                "jitter",
                &tr!("length-variation"),
                jitter,
                0.0..=1.0,
                2,
                theme,
            );
            whole(ui, "seed", &tr!("scatter"), seed, 1..=999, theme);
        }
        Filter::Tone {
            density,
            cell,
            angle,
            ..
        } => {
            let mut percent = *density * 100.0;
            if number(
                ui,
                "tone-density",
                &tr!("density-percent"),
                &mut percent,
                1.0..=90.0,
                0,
                theme,
            ) {
                *density = percent / 100.0;
            }
            number(
                ui,
                "dot-spacing",
                &tr!("dot-spacing-px"),
                cell,
                3.0..=60.0,
                1,
                theme,
            );
            number(ui, "angle", &tr!("angle"), angle, 0.0..=90.0, 0, theme);
        }
        Filter::CurvedSurface { amount, axis } => {
            number(ui, "amount", &tr!("amount"), amount, -1.0..=1.0, 2, theme);
            let ways = [
                tr!("curved-ball"),
                tr!("curved-across"),
                tr!("curved-up-down"),
            ];
            choice(ui, "curved-axis", &ways, axis, theme);
        }
        Filter::Artistic {
            process,
            line_width,
            simplicity,
            density,
            line_opacity,
            antialias,
            blending,
            color_blur,
            colors,
        } => {
            let ways = [
                tr!("artistic-colors-and-lines"),
                tr!("artistic-lines"),
                tr!("artistic-colors"),
            ];
            choice(ui, "artistic-process", &ways, process, theme);
            let lines = *process != 2;
            let colored = *process != 1;
            ui.add_enabled_ui(lines, |ui| {
                heading(ui, &tr!("artistic-line"), theme);
                number(
                    ui,
                    "line-width",
                    &tr!("line-thickness"),
                    line_width,
                    1.0..=10.0,
                    1,
                    theme,
                );
                number(
                    ui,
                    "simplicity",
                    &tr!("line-simplicity"),
                    simplicity,
                    0.0..=1.0,
                    2,
                    theme,
                );
                number(
                    ui,
                    "density",
                    &tr!("line-density"),
                    density,
                    0.0..=1.0,
                    2,
                    theme,
                );
                number(
                    ui,
                    "line-opacity",
                    &tr!("artistic-line-opacity"),
                    line_opacity,
                    0.0..=1.0,
                    2,
                    theme,
                );
                check(
                    ui,
                    "antialias",
                    &tr!("line-anti-aliasing"),
                    antialias,
                    theme,
                );
            });
            ui.add_enabled_ui(colored, |ui| {
                heading(ui, &tr!("artistic-color"), theme);
                number(
                    ui,
                    "blending",
                    &tr!("color-blending"),
                    blending,
                    0.0..=1.0,
                    2,
                    theme,
                );
                number(
                    ui,
                    "color-blur",
                    &tr!("color-blur"),
                    color_blur,
                    0.0..=20.0,
                    1,
                    theme,
                );
                whole(
                    ui,
                    "colors",
                    &tr!("number-of-colors"),
                    colors,
                    2..=32,
                    theme,
                );
            });
        }
        Filter::Levels { .. }
        | Filter::GradientMap { .. }
        | Filter::Invert
        | Filter::Smooth
        | Filter::Clouds { .. }
        | Filter::Recolor { .. }
        | Filter::Reduce(_)
        | Filter::ReplaceColor { .. }
        | Filter::BrightnessToOpacity { .. } => {}
    }
}

/// RGB, then red, green and blue.
fn channel_names() -> [String; 4] {
    [tr!("rgb"), tr!("red"), tr!("green"), tr!("blue")]
}

/// Smart Smoothing: Weak, Medium or Strong, and Remove noise.
fn smart_smoothing(ui: &mut Ui, strength: &mut f32, remove_noise: &mut bool, theme: &Theme) {
    let mut level = SMART_LEVELS
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - *strength).abs().total_cmp(&(b.1 - *strength).abs()))
        .map_or(1, |(index, _)| index as u8);
    heading(ui, &tr!("intensity"), theme);
    let levels = [tr!("weak"), tr!("medium"), tr!("strong")];
    if choice(ui, "smart-level", &levels, &mut level, theme) {
        *strength = SMART_LEVELS[usize::from(level.min(2))];
    }
    check(
        ui,
        "remove-noise",
        &tr!("remove-noise"),
        remove_noise,
        theme,
    );
}

/// A response curve, drawn by Sue's shared curve editor.
fn curve_ui(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    curve: &mut sue_model::Response,
    side: f32,
    theme: &Theme,
) -> bool {
    widgets::response_curve(
        ui,
        id,
        curve,
        side,
        widgets::CurveLabels {
            input: tr!("input"),
            low: "0".to_owned(),
            high: "255".to_owned(),
            output: tr!("output"),
        },
        theme,
    )
}

/// A blur's centre: the layer small, the centre marked on it; a click or
/// a drag puts it there. The numbers beside it type it.
fn center_pad(ui: &mut Ui, center: &mut [f32; 2], params: &mut Params<'_>, theme: &Theme) {
    heading(ui, &tr!("blur-center"), theme);
    let side = Density::of(ui).control_height() * 4.0;
    ui.horizontal(|ui| {
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(side), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let radius = theme.radius(Radius::Sm);
        painter.rect_filled(rect, radius, theme.surface(1));
        // The layer, fitted in the pad.
        let mut picture = rect;
        if let Some((pixels, [width, height])) = params.layer
            && width > 0
            && height > 0
        {
            let fit = side / width.max(height) as f32;
            picture = Rect::from_center_size(
                rect.center(),
                egui::Vec2::from([width, height].map(|side| side as f32 * fit)),
            );
            if params.pad.0.is_empty() {
                params
                    .pad
                    .0
                    .push(small_texture(ui.ctx(), pixels, [width, height], side));
            }
            if let Some(texture) = params.pad.0.first() {
                pad_picture(&painter, texture, picture);
            }
        }
        let name = tr!("blur-center");
        if (response.clicked() || response.dragged())
            && let Some(at) = response.interact_pointer_pos()
        {
            center[0] = ((at.x - picture.left()) / picture.width().max(1.0)).clamp(0.0, 1.0);
            center[1] = ((at.y - picture.top()) / picture.height().max(1.0)).clamp(0.0, 1.0);
        }
        // The mark: a ring and a cross in the text color, over a halo of
        // the panel so it reads on any picture.
        let mark = pos2(
            picture.left() + picture.width() * center[0],
            picture.top() + picture.height() * center[1],
        );
        let (reach, span) = (theme.space(Space::P8), theme.space(Space::P12));
        let ink = theme.focus_stroke();
        let halo = egui::Stroke::new(ink.width + theme.selected_stroke().width, theme.panel);
        let ink = egui::Stroke::new(ink.width, theme.text);
        for stroke in [halo, ink] {
            painter.circle_stroke(mark, reach, stroke);
            let (across, down) = (egui::Vec2::X * span, egui::Vec2::Y * span);
            painter.line_segment([mark - across, mark + across], stroke);
            painter.line_segment([mark - down, mark + down], stroke);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        ui::focus_ring(ui, &response, radius, theme);
        ui::tooltip(
            response,
            &Tip::new(&name).help(&tr!("blur-center-help")),
            theme,
        );
    });
    let mut across = center[0] * 100.0;
    if number(
        ui,
        "center-x",
        &tr!("center-x"),
        &mut across,
        0.0..=100.0,
        0,
        theme,
    ) {
        center[0] = across / 100.0;
    }
    let mut down = center[1] * 100.0;
    if number(
        ui,
        "center-y",
        &tr!("center-y"),
        &mut down,
        0.0..=100.0,
        0,
        theme,
    ) {
        center[1] = down / 100.0;
    }
}

/// The pad's small copy of the layer, drawn in `rect`.
fn pad_picture(painter: &egui::Painter, texture: &egui::TextureHandle, rect: Rect) {
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

/// `pixels` small, over white, as a texture at most `side` points wide.
fn small_texture(
    ctx: &egui::Context,
    pixels: &[u8],
    [width, height]: [u32; 2],
    side: f32,
) -> egui::TextureHandle {
    let scale = (side * 2.0 / width.max(height).max(1) as f32).min(1.0);
    let (tw, th) = (
        ((width as f32 * scale) as u32).max(1),
        ((height as f32 * scale) as u32).max(1),
    );
    let mut small = vec![0_u8; (tw * th * 4) as usize];
    for y in 0..th {
        for x in 0..tw {
            let (sx, sy) = (
                ((x as f32 + 0.5) / scale) as u32,
                ((y as f32 + 0.5) / scale) as u32,
            );
            let from = ((sy.min(height - 1) * width + sx.min(width - 1)) * 4) as usize;
            let to = ((y * tw + x) * 4) as usize;
            if let Some(pixel) = pixels.get(from..from + 4) {
                let a = u16::from(pixel[3]);
                for channel in 0..3 {
                    small[to + channel] =
                        ((u16::from(pixel[channel]) * a + 255 * (255 - a)) / 255) as u8;
                }
                small[to + 3] = 255;
            }
        }
    }
    ctx.load_texture(
        "sue-paint-filter-pad",
        egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &small),
        egui::TextureOptions::LINEAR,
    )
}

// ----- Gradient Map ------------------------------------------------------------

/// Gradient Map: the set and its gradients, the bar of stops, the stop
/// being edited and the mixing curve.
fn gradient_ui(ui: &mut Ui, map: &mut GradientMap, params: &mut Params<'_>, theme: &Theme) {
    let colors = params.colors;
    let mut stop = params.library.as_deref().map_or(0, |library| library.stop);
    // The sets and their gradients at the left, the gradient being
    // edited at the right.
    ui.columns(2, |columns| {
        if let Some(library) = params.library.as_deref_mut() {
            gradient_sets_ui(&mut columns[0], map, library, colors, theme);
            stop = library.stop;
        }
        let ui = &mut columns[1];
        stop = stop.min(map.stops().len().saturating_sub(1));
        gradient_bar(ui, map, &mut stop, theme);
        stop_ui(ui, map, &mut stop, [colors[0], colors[1], colors[0]], theme);
        heading(ui, &tr!("mixing-rate"), theme);
        let side = Density::of(ui).control_height() * 4.0;
        curve_ui(ui, "gradient-mix", &mut map.mix, side, theme);
    });
    if let Some(library) = params.library.as_deref_mut() {
        library.stop = stop;
    }
}

/// The set list and its gradients, with Add, Duplicate and Delete.
fn gradient_sets_ui(
    ui: &mut Ui,
    map: &mut GradientMap,
    library: &mut GradientLibrary,
    colors: [[u8; 3]; 2],
    theme: &Theme,
) {
    let names: Vec<String> = library
        .sets
        .iter()
        .map(|(_, set)| set.name.clone())
        .collect();
    let mut set = library.set.min(names.len().saturating_sub(1));
    ui.horizontal(|ui| {
        let label = tr!("gradient-set");
        ui.label(
            egui::RichText::new(&label)
                .font(theme.text_font(TextRole::Body))
                .color(theme.text),
        );
        let response = ui::dropdown("sue-paint-gradient-set", &mut set, &names)
            .label(&label)
            .show(ui, theme);
        ui::tooltip(response, &Tip::new(&label), theme);
    });
    if set != library.set {
        library.set = set;
        library.picked = None;
    }
    // The gradients of the set, each as a strip of its own colors.
    let mut picked = None;
    let list = Density::of(ui).control_height() * 6.0;
    egui::ScrollArea::vertical()
        .id_salt("sue-paint-gradient-list")
        .max_height(list)
        .show(ui, |ui| {
            // Beside the scrollbar.
            let strip = vec2(ui.available_width(), Density::of(ui).control_height());
            if let Some((_, current)) = library.current() {
                for (index, gradient) in current.gradients.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(strip, Sense::click());
                    let shown = gradient.map.with_colors(colors[0], colors[1]);
                    let swatch = rect
                        .split_left_right_at_fraction(0.45)
                        .0
                        .shrink(theme.space(Space::P2));
                    paint_gradient(ui.painter(), swatch, &shown, theme);
                    // Before one is picked, the gradient the dialog opened with
                    // shows as the one being edited when it is in the set.
                    let on = library
                        .picked
                        .map_or_else(|| looks_alike(&shown, map), |at| at == index);
                    if on {
                        ui.painter().rect_stroke(
                            rect,
                            theme.radius(Radius::Xs),
                            theme.selected_stroke(),
                            egui::StrokeKind::Inside,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            theme.radius(Radius::Xs),
                            theme.fill_hover(),
                        );
                    }
                    ui.painter().text(
                        pos2(swatch.right() + theme.space(Space::P8), rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &gradient.name,
                        theme.text_font(TextRole::Body),
                        theme.text,
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, &gradient.name)
                    });
                    ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
                    if response.clicked() {
                        picked = Some((index, shown));
                    }
                    ui::tooltip(response, &Tip::new(&gradient.name), theme);
                }
            }
        });
    if let Some((index, shown)) = picked {
        library.picked = Some(index);
        library.stop = 0;
        *map = shown;
    }
    ui.horizontal(|ui| {
        let own = library.current().is_some_and(|(file, _)| file.is_some());
        let add = tr!("gradient-add");
        if ui::icon_button("sue-paint-gradient-add", Icon::Plus, &add)
            .show(ui, theme)
            .clicked()
        {
            library.add(tr!("gradient-new-name"), *map);
        }
        let duplicate = tr!("gradient-duplicate");
        let can_copy = library.picked.is_some();
        if ui::icon_button("sue-paint-gradient-duplicate", Icon::Duplicate, &duplicate)
            .enabled(can_copy)
            .show(ui, theme)
            .clicked()
            && let Some((_, current)) = library.current()
            && let Some(gradient) = library.picked.and_then(|at| current.gradients.get(at))
        {
            let name = tr!("gradient-copy-name", name = gradient.name.clone());
            let copy = gradient.map;
            library.add(name, copy);
        }
        let delete = tr!("gradient-delete");
        if ui::icon_button("sue-paint-gradient-delete", Icon::Delete, &delete)
            .enabled(own && library.picked.is_some())
            .show(ui, theme)
            .clicked()
        {
            library.delete();
        }
    });
    if let Some(text) = &library.note {
        note(ui, text, theme);
    }
}

// ----- The dialogs ------------------------------------------------------------------

/// A filter dialog's body: its settings, the preview switch, OK and Cancel.
fn filter_ui(
    ui: &mut Ui,
    dialog: &mut FilterDialog,
    library: &mut GradientLibrary,
    theme: &Theme,
) -> Outcome {
    let mut outcome = Outcome::Open;
    if let Filter::Quick { .. } = dialog.filter {
        quick_gallery(ui, dialog, theme);
    }
    let mut filter = dialog.filter;
    filter_params(
        ui,
        &mut filter,
        &mut Params {
            colors: dialog.colors,
            library: Some(library),
            layer: Some((dialog.held.bytes().unwrap_or_default(), dialog.size)),
            pad: &mut dialog.pad,
        },
        theme,
    );
    if let (Filter::Reduce(reduce), Some(state)) = (&mut filter, dialog.reducing.as_mut()) {
        reduce::rows(ui, state, reduce, dialog.selection.as_ref(), theme);
    }
    dialog.filter = filter;
    check(ui, "preview", &tr!("preview"), &mut dialog.preview, theme);
    note(
        ui,
        &if dialog.selection.is_some() {
            tr!("changes-selected-area-layer")
        } else {
            tr!("changes-the-whole-layer")
        },
        theme,
    );
    ok_cancel(ui, &mut outcome, theme);
    outcome
}

/// The Quick Filters' or Quick Effects' gallery: every look as a small
/// picture of this layer with its name; a click picks it.
fn quick_gallery(ui: &mut Ui, dialog: &mut FilterDialog, theme: &Theme) {
    let Filter::Quick {
        effect,
        look,
        strength,
    } = dialog.filter
    else {
        return;
    };
    let count = usize::from(crate::quick::LOOKS);
    let picture = Density::of(ui).control_height() * 2.4;
    if dialog.thumbs.0.len() != count {
        // The layer, small, once; each look on it.
        let [width, height] = dialog.size;
        let scale = (picture / width.max(height).max(1) as f32).min(1.0);
        let (tw, th) = (
            ((width as f32 * scale) as u32).max(1),
            ((height as f32 * scale) as u32).max(1),
        );
        let mut small = vec![0_u8; (tw * th * 4) as usize];
        let before = dialog.held.bytes().unwrap_or_default();
        for y in 0..th {
            for x in 0..tw {
                let (sx, sy) = (
                    ((x as f32 + 0.5) / scale) as u32,
                    ((y as f32 + 0.5) / scale) as u32,
                );
                let (sx, sy) = (sx.min(width - 1) as usize, sy.min(height - 1) as usize);
                let from = (sy * width as usize + sx) * 4;
                let to = ((y * tw + x) * 4) as usize;
                if let Some(pixel) = before.get(from..from + 4) {
                    small[to..to + 4].copy_from_slice(pixel);
                }
            }
        }
        dialog.thumbs.0 = (0..count)
            .map(|index| {
                let mut pixels = small.clone();
                crate::quick::apply(&mut pixels, tw, th, effect, index as u8, 1.0);
                // Over white, as the layer shows on paper.
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    let a = f32::from(pixel[3]) / 255.0;
                    for value in &mut pixel[..3] {
                        *value = (f32::from(*value) * a + 255.0 * (1.0 - a)).round() as u8;
                    }
                    pixel[3] = 255;
                }
                ui.ctx().load_texture(
                    format!("sue-paint-quick-{effect}-{index}"),
                    egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &pixels),
                    egui::TextureOptions::LINEAR,
                )
            })
            .collect();
    }
    let gap = theme.space(Space::P8);
    let caption = theme.text_size(TextRole::Caption);
    let room = theme.space(Space::P12);
    let tile = vec2(picture + room, picture + caption + caption + gap);
    let columns = ((ui.available_width() / (tile.x + gap)) as usize).max(1);
    egui::Grid::new(("sue-paint-quick", effect))
        .spacing(egui::Vec2::splat(gap))
        .show(ui, |ui| {
            for (index, texture) in dialog.thumbs.0.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(tile, Sense::click());
                let chosen = usize::from(look) == index;
                let corner = theme.radius(Radius::Sm);
                if chosen {
                    ui.painter()
                        .rect_filled(rect, corner, theme.fill_selected());
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, corner, theme.fill_hover());
                }
                let shown = Rect::from_center_size(
                    pos2(rect.center().x, rect.top() + gap + picture / 2.0),
                    texture.size_vec2(),
                );
                pad_picture(ui.painter(), texture, shown);
                let name = crate::quick::name(effect, index as u8);
                ui.painter().text(
                    pos2(rect.center().x, rect.bottom() - caption),
                    egui::Align2::CENTER_CENTER,
                    &name,
                    theme.text_font(TextRole::Caption),
                    theme.text,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &name)
                });
                ui::focus_ring(ui, &response, corner, theme);
                if response.clicked() {
                    dialog.filter = Filter::Quick {
                        effect,
                        look: index as u8,
                        strength,
                    };
                }
                ui::tooltip(response, &Tip::new(&name), theme);
                if (index + 1) % columns == 0 {
                    ui.end_row();
                }
            }
        });
}

impl SuePaint {
    /// Shows `dialog`'s preview drawn on the GPU, in place of the layer's
    /// pixels (which are left as they were), when the GPU shows the
    /// picture and draws the filter (with the selection, if any); `false`
    /// when the CPU makes the preview instead. Until the GPU says it is
    /// ready (its filter program is made beside the interface) the CPU's
    /// preview shows and the GPU only gets ready.
    pub(super) fn filter_on_gpu(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        dialog: &mut FilterDialog,
    ) -> bool {
        use crate::composite::gpu::{GpuCompositor, LayerFilter};
        let key = self.doc().map(|doc| doc.gpu_key);
        let shown = key.is_some_and(|key| self.gpu.shows_key(key));
        if !shown {
            // A GPU shown again (perhaps a new one) gets ready again.
            dialog.gpu_ready = false;
        }
        let usable = dialog.preview
            && shown
            && GpuCompositor::previews_filter_on(
                &dialog.filter,
                dialog.size,
                dialog.selection.is_some(),
            );
        let Some(key) = key.filter(|_| usable) else {
            if dialog.on_gpu.take().is_some() {
                self.gpu.end_filter_previews();
                ctx.request_repaint();
            }
            return false;
        };
        let wanted = LayerFilter {
            layer: dialog.layer,
            filter: dialog.filter,
            mask: dialog.gpu_mask(),
            warm: !dialog.gpu_ready,
            view: self.visible_in_layer(&cx.world.arena, dialog.offset),
        };
        dialog.on_gpu = Some(dialog.filter);
        if wanted.warm {
            if !self.gpu.filter_preview(key, wanted) {
                ctx.request_repaint_after(std::time::Duration::from_millis(15));
                return false;
            }
            dialog.gpu_ready = true;
        }
        // The layer's own pixels under the GPU's preview, never one made
        // on the CPU.
        dialog.take_back(cx);
        let shown = self.gpu.filter_preview(
            key,
            LayerFilter {
                warm: false,
                ..wanted
            },
        );
        if shown {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(15));
        }
        true
    }

    /// The part of the picture the canvas shows, in the pixels of a layer
    /// whose top left sits at `offset` (a pixel to spare each way).
    pub(super) fn visible_in_layer(
        &self,
        arena: &sue_core::Arena,
        offset: [i64; 2],
    ) -> Option<[u32; 4]> {
        let doc = self.doc()?;
        let size = sue_model::picture::size(arena.get_by_id(doc.picture).ok()?)?;
        let viewport = self.viewport;
        if viewport.width() < 1.0 || viewport.height() < 1.0 {
            return None;
        }
        let corners = [
            viewport.left_top(),
            viewport.right_top(),
            viewport.right_bottom(),
            viewport.left_bottom(),
        ]
        .map(|corner| doc.view.to_picture(viewport, size, corner));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for corner in corners {
            x0 = x0.min(corner.x);
            y0 = y0.min(corner.y);
            x1 = x1.max(corner.x);
            y1 = y1.max(corner.y);
        }
        let place = |value: f32, offset: i64| (value as i64 - offset).max(0) as u32;
        Some([
            place(x0 - 1.0, offset[0]),
            place(y0 - 1.0, offset[1]),
            place(x1 + 2.0, offset[0]),
            place(y1 + 2.0, offset[1]),
        ])
    }

    /// Cancel on a filter: the layer as it was, and a layer merged for it
    /// taken away.
    pub(super) fn filter_cancel(&mut self, cx: &mut AppletContext<'_>, filter: &FilterDialog) {
        self.gpu.end_filter_previews();
        if filter.dirty {
            filter.show(cx, &filter.held);
        }
        if filter.merged {
            // Take back the merged layer made for it.
            self.run("edit.undo", cx);
        }
    }

    /// Shows a correction layer's setting live while its dialog is open.
    pub(super) fn show_correction(cx: &mut AppletContext<'_>, layer: EntityId, filter: &Filter) {
        if let Some(text) = filter.to_text()
            && let Ok(entity) = cx.world.arena.get_by_id(layer)
            && entity
                .property(doc::CORRECTION_FILTER)
                .and_then(sue_core::Value::as_str)
                != Some(text.as_str())
            && let Ok(entity) = cx.world.arena.get_by_id_mut(layer)
        {
            // The setting shows live while the dialog is open.
            entity.properties_mut().set(doc::CORRECTION_FILTER, text);
        }
    }

    /// OK on a correction layer's settings. When the dialog made the
    /// layer (`made`), its setting joins that step: one undo takes the
    /// new layer away, as Cancel would have.
    pub(super) fn correction_ok(
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        filter: &Filter,
        before: &str,
        made: bool,
    ) {
        let text = filter.to_text().unwrap_or_default();
        // Back as it was, then the change as one undo step.
        Self::set_correction(cx, layer, before);
        if text == before {
            return;
        }
        cx.typing.flush(cx.history);
        let making = cx.history.cursor();
        let mark = cx.history.parent(making).filter(|_| made);
        let label = cx.history.label(making).map(str::to_owned);
        if !Self::apply(cx, doc::set(layer, doc::CORRECTION_FILTER, text)) {
            return;
        }
        if let (Some(mark), Some(label)) = (mark, label) {
            let steps = cx.history.take_since(mark);
            if !steps.is_empty() {
                let mut batch = sue_core::txn::Batch::new(label);
                for step in steps {
                    batch.push(step);
                }
                cx.history.record(batch);
            }
        }
    }

    /// Cancel on a correction layer's settings: the setting as it was,
    /// and the layer taken away again when the dialog made it.
    pub(super) fn correction_cancel(
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        before: &str,
        made: bool,
    ) {
        Self::set_correction(cx, layer, before);
        if made {
            let _ = cx.undo(false);
        }
    }

    /// The setting shows live while the dialog is open: writes `text`
    /// on the layer in place (a preview, not history).
    fn set_correction(cx: &mut AppletContext<'_>, layer: EntityId, text: &str) {
        if let Ok(entity) = cx.world.arena.get_by_id_mut(layer) {
            entity
                .properties_mut()
                .set(doc::CORRECTION_FILTER, text.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filter_dialog_is_tall_enough_for_its_settings() {
        // The gradient map needs its two columns; the rest one.
        let gradient = Filter::GradientMap {
            from: [0; 3],
            to: [255; 3],
        };
        assert!(dialog_size(&gradient).x > dialog_size(&Filter::Invert).x);
        assert!(dialog_size(&gradient).y > dialog_size(&Filter::Invert).y);
        assert!(correction_size(&gradient).y < dialog_size(&gradient).y);
    }
}
