//! Fit the New form to the actual space inside its scroll area. The
//! host still owns scrolling, keyboard focus and the confirmation row.

use super::{
    Density, FormGrid, NewDialog, Space, Theme, Ui, bare, delete_preset, dropdown, label,
    preset_list, tip,
};
use sue_wm::ui::{TextRole, segmented};

/// A regular wide New dialog has two columns of just over five number
/// fields each. Slimmer columns need separate lines for compound rows.
pub(super) fn compact(ui: &Ui) -> bool {
    ui.available_width() <= 5. * Density::Regular.number_box()
}

fn text_width(ui: &Ui, theme: &Theme, role: TextRole, name: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(name.to_owned(), theme.text_font(role), theme.text_muted())
        .size()
        .x
        .ceil()
}

/// Measure the chosen weight and padding used by the native tab strip.
/// Prefer balanced rows over a final strip with a single tab.
pub(super) fn tabs_per_row(ui: &Ui, names: &[String], theme: &Theme) -> usize {
    let padding = theme.space(match Density::of(ui) {
        Density::Compact => Space::P8,
        _ => Space::P12,
    });
    let widths: Vec<_> = names
        .iter()
        .map(|name| text_width(ui, theme, TextRole::BodyStrong, name) + 2. * padding)
        .collect();
    (1..names.len())
        .map(|rows| names.len().div_ceil(rows))
        .find(|&count| {
            widths
                .chunks(count)
                .all(|row| row.iter().sum::<f32>() <= ui.available_width())
        })
        .unwrap_or(1)
}

/// Group the preset name and action immediately above its full-width
/// menu. The following Unit row aligns with Width and Height.
pub(super) fn compact_preset(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    ui.horizontal(|ui| {
        label(ui, &bare(tr!("preset")), theme);
        delete_preset(ui, new, theme);
    });
    let width = ui.available_width();
    ui.horizontal(|ui| preset_list(ui, new, width, true, theme));
}

/// Only omit the long margin description when the full-width field
/// would clip it. The Blank space section still shows all four margins.
/// Use the localized dimensions and resolution from the same preset.
pub(super) fn fit_animation_names(
    ui: &Ui,
    theme: &Theme,
    width: f32,
    presets: &[super::AnimationPreset],
    names: &mut [String],
) {
    let room = width - Density::of(ui).control_height() - theme.space(Space::P12);
    for (preset, name) in presets.iter().zip(names) {
        if preset.blank && text_width(ui, theme, TextRole::Body, name) > room {
            *name = super::AnimationPreset {
                blank: false,
                ..*preset
            }
            .name();
        }
    }
}

/// A full-width choice or two numeric inputs sometimes need more space
/// than the control column. Keep the other form labels aligned.
pub(super) fn row<R>(
    form: &mut FormGrid<'_, '_>,
    name: &str,
    above: bool,
    theme: &Theme,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    if !above {
        return form.row(name, add).inner;
    }
    form.ui()
        .vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
            label(ui, name, theme);
            ui.horizontal(add).inner
        })
        .inner
}

/// Keep every choice in view when possible. Long localized options
/// can use the native list instead of truncating the last segment.
pub(super) fn selection(
    form: &mut FormGrid<'_, '_>,
    name: &str,
    id: &str,
    options: &[String],
    current: usize,
    theme: &Theme,
) -> Option<usize> {
    let narrow = compact(form.ui());
    row(form, name, narrow, theme, |ui| {
        let strip = segmented(id, options, Some(current));
        let size = strip.size(ui.painter(), theme, Density::of(ui));
        if size.x <= ui.available_width() {
            let result = if narrow {
                let rect = ui
                    .allocate_space(egui::vec2(ui.available_width(), size.y))
                    .1;
                strip.show_at(ui, rect, theme)
            } else {
                strip.show(ui, theme)
            };
            tip(result.response, name, "", theme);
            result.picked
        } else {
            let mut selected = current;
            let response = dropdown(id, &mut selected, options)
                .label(name)
                .width(ui.available_width())
                .show(ui, theme);
            tip(response, name, "", theme).changed().then_some(selected)
        }
    })
}
