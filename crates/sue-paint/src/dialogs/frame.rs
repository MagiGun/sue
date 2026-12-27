//! New Frame Border Folder.

use egui::Ui;
use sue_wm::Theme;
use sue_wm::ui::{dropdown, form_grid, number_field, slider, text_field};

use super::{Outcome, bare, note, tip};
use crate::brush::AntiAlias;

/// New Frame Border Folder: a layout, the border and the gaps.
pub(super) fn frame_ui(ui: &mut Ui, frame: &mut crate::comic::FrameSpec, theme: &Theme) -> Outcome {
    let layouts: Vec<String> = std::iter::once(tr!("frame-single"))
        .chain(
            crate::manga::LAYOUTS
                .iter()
                .map(|(name, _)| crate::localize(name)),
        )
        .collect();
    let px = tr!("px");
    form_grid(ui, "sue-paint-frame", theme, |form| {
        let name = bare(tr!("layout"));
        form.row(&name, |ui| {
            let mut selected = frame.layout.map_or(0, |index| index + 1);
            let response = dropdown("sue-paint-frame-layout", &mut selected, &layouts)
                .label(&name)
                .show(ui, theme);
            frame.layout = selected.checked_sub(1);
            tip(response, &name, "", theme);
        });
        if frame.layout.is_none() {
            let label = bare(tr!("name"));
            form.row(&label, |ui| {
                text_field("sue-paint-frame-name", &mut frame.name)
                    .label(&label)
                    .show(ui, theme);
            });
            form.row("", |ui| {
                super::fill::check(
                    ui,
                    "sue-paint-frame-ink",
                    &mut frame.draw,
                    &tr!("draw-border"),
                    &tr!("draw-border-hint"),
                    theme,
                );
            });
            let label = tr!("line-width-2");
            form.row(&label, |ui| {
                ui.add_enabled_ui(frame.draw, |ui| {
                    let mut width = f64::from(frame.border);
                    let field = number_field("sue-paint-frame-width", &mut width)
                        .label(&label)
                        .range(0.5..=40.0)
                        .decimals(1)
                        .suffix(&px)
                        .show(ui, theme);
                    if field.changed() {
                        frame.border = width as f32;
                    }
                });
            });
            let label = tr!("anti-aliasing");
            form.row(&label, |ui| {
                let names = AntiAlias::ALL.map(AntiAlias::label);
                let mut selected = frame.aa as usize;
                dropdown("sue-paint-frame-aa", &mut selected, &names)
                    .label(&label)
                    .show(ui, theme);
                frame.aa = AntiAlias::ALL[selected];
            });
            return;
        }
        for (salt, name, value, most) in [
            (
                "sue-paint-frame-border",
                bare(tr!("border-width")),
                &mut frame.border,
                40.0,
            ),
            (
                "sue-paint-frame-margin",
                bare(tr!("margin")),
                &mut frame.margin,
                400.0,
            ),
            (
                "sue-paint-frame-gap",
                bare(tr!("gap-across")),
                &mut frame.gap,
                200.0,
            ),
            (
                "sue-paint-frame-gap-down",
                bare(tr!("gap-down")),
                &mut frame.gap_y,
                200.0,
            ),
        ] {
            form.row(&name, |ui| {
                let mut points = f64::from(*value);
                let response = slider(salt, &mut points, 0.0..=most)
                    .name(&name)
                    .suffix(&px)
                    .show(ui, theme);
                if response.changed() {
                    *value = points as f32;
                }
                tip(response, &name, "", theme);
            });
        }
    });
    let help = if frame.layout.is_none() {
        tr!("frame-single-hint")
    } else {
        tr!("layers-under-frame-show-only-inside")
    };
    note(ui, &help, theme);
    Outcome::Open
}
