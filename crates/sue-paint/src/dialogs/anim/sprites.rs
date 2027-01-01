//! File, Export Animation, Sprite Sheet: how the drawings lie, how large
//! they are and what is written beside them.

use sue_io::sheet::{Layout, MOST_SCALE};

use super::*;
use crate::anim::tags::Tag;
use crate::panels::timeline::{Data, SheetForm};

/// The widest gap.
const MOST_GAP: u32 = 256;

pub(super) fn ui(
    ui: &mut Ui,
    form: &mut SheetForm,
    range: &mut Range,
    tags: &[Tag],
    theme: &Theme,
) -> Outcome {
    let mut outcome = Outcome::Open;
    let settings = &mut form.settings;
    wm_ui::form_grid(ui, "anim-sprites-form", theme, |grid| {
        grid.row(&tr!("sprites-layout"), |ui| {
            let layouts = [
                tr!("sprites-row"),
                tr!("sprites-column"),
                tr!("sprites-grid"),
                tr!("sprites-packed"),
            ];
            let mut now = match settings.layout {
                Layout::Row => 0,
                Layout::Column => 1,
                Layout::Grid(_) => 2,
                Layout::Packed => 3,
            };
            if wm_ui::dropdown("anim-sprites-layout", &mut now, &layouts)
                .show(ui, theme)
                .changed()
            {
                settings.layout = match now {
                    0 => Layout::Row,
                    1 => Layout::Column,
                    2 => Layout::Grid(8),
                    _ => Layout::Packed,
                };
            }
        });
        if let Layout::Grid(across) = &mut settings.layout {
            grid.row(&tr!("sprites-columns"), |ui| {
                whole(ui, "anim-sprites-columns", across, 1..=1000, "", theme);
            });
        }
        grid.row(&tr!("pixel-scale"), |ui| {
            whole(
                ui,
                "anim-sprites-scale",
                &mut settings.scale,
                1..=MOST_SCALE,
                " x",
                theme,
            );
        });
        for (salt, name, gap) in [
            (
                "anim-sprites-outside",
                tr!("sprites-outside"),
                &mut settings.outside,
            ),
            (
                "anim-sprites-between",
                tr!("sprites-between"),
                &mut settings.between,
            ),
        ] {
            grid.row(&name, |ui| {
                whole(ui, salt, gap, 0..=MOST_GAP, " px", theme);
            });
        }
        for (salt, name, on) in [
            ("anim-sprites-trim", tr!("sprites-trim"), &mut settings.trim),
            (
                "anim-sprites-merge",
                tr!("sprites-merge"),
                &mut settings.merge,
            ),
            (
                "anim-sprites-layers",
                tr!("sprites-layers"),
                &mut form.layers,
            ),
        ] {
            grid.row("", |ui| tick(ui, salt, &name, on, theme));
        }
        grid.row(&tr!("sprites-data"), |ui| {
            let kinds = [
                tr!("sprites-data-list"),
                tr!("sprites-data-names"),
                tr!("sprites-data-none"),
            ];
            let mut now = Data::ALL.iter().position(|data| *data == form.data);
            let now = now.get_or_insert(0);
            wm_ui::dropdown("anim-sprites-data", now, &kinds).show(ui, theme);
            form.data = Data::ALL.get(*now).copied().unwrap_or_default();
        });
        range_rows(grid, range, tags, theme);
    });
    ok_cancel(ui, &mut outcome);
    outcome
}
