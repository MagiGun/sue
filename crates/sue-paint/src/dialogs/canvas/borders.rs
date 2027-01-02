//! The same guide fields appear in Show all comic settings, Canvas
//! Properties, and View > Crop Marks/Inner Border Settings.

use sue_wm::Theme;
use sue_wm::ui::FormGrid;

use super::super::new::Unit;
use super::{CanvasProperties, Reads, bare, number};
use crate::story::{BorderSettings, Borders};

impl CanvasProperties {
    pub(in crate::dialogs) fn title(&self) -> String {
        if self.crop_only {
            tr!("crop-frame-settings")
        } else {
            tr!("canvas-properties")
        }
    }

    pub(super) fn border_rows(&mut self, form: &mut FormGrid<'_, '_>, theme: &Theme) {
        if let Some((settings, canvas)) = &mut self.borders {
            border_rows(form, settings, *canvas, self.dpi, Some(Unit::Px), theme);
        }
    }

    /// Preview uses the same calculation as the committed page.
    pub(crate) fn preview_borders(&self) -> Option<Borders> {
        let (settings, size) = self.borders?;
        Some(settings.borders(size, self.dpi))
    }
}

/// The short comic form uses a uniform millimeter inset. The full
/// form edits both dimensions and the signed offsets in the chosen unit.
pub(in crate::dialogs) fn border_rows(
    form: &mut FormGrid<'_, '_>,
    settings: &mut BorderSettings,
    canvas: [u32; 2],
    dpi: f64,
    unit: Option<Unit>,
    theme: &Theme,
) {
    let dpi = dpi.max(1.0);
    let shown = unit.unwrap_or(Unit::Mm);
    let suffix = format!(" {}", shown.label());
    let scale = shown.per_inch(dpi) / dpi;
    let mut field = |key: &str, label: String, value: &mut f64, range| {
        let reads = Reads {
            range,
            decimals: if shown == Unit::Px { 0 } else { 2 },
            suffix: &suffix,
        };
        let mut changed = false;
        form.row(&label, |ui| {
            changed = number(ui, key, value, &reads, &label, theme);
        });
        changed
    };
    let mut bleed = settings.bleed_mm * shown.per_inch(dpi) / 25.4;
    let max_bleed = f64::from(canvas[0].min(canvas[1])) * scale / 4.0;
    if field(
        "sue-paint-new-bleed",
        tr!("bleed-width"),
        &mut bleed,
        0.0..=max_bleed,
    ) {
        settings.bleed_mm = bleed * 25.4 / shown.per_inch(dpi);
    }
    if unit.is_none() {
        field(
            "sue-paint-new-inner",
            bare(tr!("inner-border")),
            &mut settings.inset_mm,
            0.0..=50.0,
        );
        return;
    }
    let trim = settings.trim_size(canvas, dpi);
    let mut inner = settings.dimensions(canvas, dpi);
    let mut custom = settings.inner.is_some();
    for (axis, (key, label)) in [
        ("sue-paint-inner-width", tr!("inner-border-width")),
        ("sue-paint-inner-height", tr!("inner-border-height")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut side = inner.size[axis] * scale;
        if field(key, label, &mut side, 0.0..=trim[axis] * scale) {
            inner.size[axis] = (side / scale).max(1.0).min(trim[axis]);
            custom = true;
        }
    }
    inner = inner.fitted(trim);
    for (axis, (key, label)) in [
        ("sue-paint-inner-offset-x", tr!("offset-x")),
        ("sue-paint-inner-offset-y", tr!("offset-y")),
    ]
    .into_iter()
    .enumerate()
    {
        let room = (trim[axis] - inner.size[axis]) * scale / 2.0;
        let mut offset = inner.offset[axis] * scale;
        if field(key, label, &mut offset, -room..=room) {
            inner.offset[axis] = offset / scale;
            custom = true;
        }
    }
    if custom {
        settings.inner = Some(inner.fitted(trim));
    }
}

#[cfg(test)]
mod tests;
