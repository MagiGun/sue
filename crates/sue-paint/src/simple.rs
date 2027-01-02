//! Sue Paint's Simple Mode. The drawing tools share a single row with
//! brush controls on wide displays. On a phone held upright the sliders
//! have a second row above the tools, outside the drawing area.

mod strip;

pub(crate) fn shows_bottom_more(width: f32) -> bool {
    strip::shows_more(width)
}
#[cfg(test)]
mod tests;

use egui::{Rect, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui;
use sue_wm::{AppletContext, Facts, Theme};

use crate::mobile::bars::{self, EDIT};
use crate::phone::Sheet;
use crate::studio::SuePaint;
use crate::tools::Tool;

/// The rice key of the touch layout: `simple` or `studio`.
pub const MODE_KEY: &str = "sue_paint.touch_mode";

/// The tools Simple Mode's pen button offers.
pub(crate) const PENS: [Tool; 9] = [
    Tool::Pen,
    Tool::Pencil,
    Tool::Brush,
    Tool::Airbrush,
    Tool::Decoration,
    Tool::Eraser,
    Tool::Blend,
    Tool::Fill,
    Tool::Gradient,
];

/// `true` when the touch layout is Studio Mode.
pub(crate) fn studio_mode(cx: &AppletContext<'_>) -> bool {
    cx.rice().get_str(MODE_KEY) == Some("studio")
}

/// Switches the touch layout (`studio` or `simple`), through the rice so
/// Settings shows it too.
pub(crate) fn set_mode(cx: &mut AppletContext<'_>, studio: bool) {
    let value = if studio { "studio" } else { "simple" };
    if let Err(error) = cx.edit_rice(sue_rice::SetRiceValue::new(
        MODE_KEY,
        sue_rice::RiceValue::Text(value.to_owned()),
    )) {
        cx.fail(error.to_string());
    }
}

/// A row of Simple Mode's "..." menu: its icon, its name, and what it
/// does (a command, or one of the rows' own words below).
type MoreRow = (Icon, String, &'static str);

impl SuePaint {
    pub(crate) fn simple_bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Option<String> {
        self.touch_header(ui, bar, cx, theme, false)
    }

    pub(crate) fn simple_frame(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.new_canvas.category.is_some() {
            return;
        }
        let mut run = None;
        let mut controls = strip::Layout::new(full, self.has_brush_size());
        ui.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("simple-sliders-fit"),
                controls.sliders.is_some(),
            )
        });
        if self.touch.hide_sliders && controls.sliders.is_some() {
            controls = strip::Layout::new(full, false);
        }
        let alongside = self.side_palette_open(ui);
        let page_room = self.beside_palette(ui, if alongside { full } else { controls.canvas });
        self.canvas_area(ui, page_room, cx, theme);
        if !alongside {
            bars::band(ui, controls.band, theme);
            if let Some(sliders) = controls.sliders {
                self.simple_sliders(ui, sliders, theme);
            }
            self.paint_strip(ui, &controls, theme);
        }
        if let Some(sheet) = self.sheet {
            self.phone_sheet(ui, controls.canvas, sheet, cx, theme, &mut run);
        }
        if let Some(command) = run {
            self.run(&command, cx);
        }
    }

    fn simple_sliders(&mut self, ui: &mut Ui, row: Rect, theme: &Theme) {
        let locked = self.toolbox.current().locked;
        let tip = &mut self.toolbox.current_mut().tip;
        let mut size = f64::from(tip.size);
        let mut opacity = f64::from(tip.opacity) * 100.0;
        let (size_name, opacity_name) = (tr!("size-2"), tr!("opacity"));
        let px = tr!("px");
        let sliders = [
            ui::slider("sue-paint-simple-size", &mut size, 0.5..=1000.0)
                .logarithmic()
                .decimals(1)
                .name(&size_name)
                .suffix(&px),
            ui::slider("sue-paint-simple-opacity", &mut opacity, 0.0..=100.0)
                .name(&opacity_name)
                .suffix("%"),
        ];
        let width = row.width() / 2.0 - 14.0;
        for (i, slider) in sliders.into_iter().enumerate() {
            let x = row.left() + (i as f32 + 0.5) * row.width() / 2.0;
            let height =
                ui::Density::Touch.row() + theme.space(ui::Space::P4) + theme.space(ui::Space::P2);
            let slot = Rect::from_center_size(pos2(x, row.center().y), vec2(width, height));
            slider.enabled(!locked).show_touch_at(ui, slot, theme);
        }
        if !locked {
            tip.size = size as f32;
            tip.opacity = (opacity / 100.0) as f32;
        }
    }

    /// The "..." menu of Simple Mode, as rows. Returns the command a row
    /// runs.
    pub(crate) fn simple_more(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Option<String> {
        let facts = Facts::of(cx);
        let recording = self
            .state("file.timelapse.record", &facts)
            .checked
            .unwrap_or(false);
        let mut rows: Vec<MoreRow> = vec![
            (Icon::LayoutStyle, tr!("simple-to-studio"), "mode.studio"),
            (Icon::Finger, tr!("draw-with-fingers"), "touch.finger_draws"),
            (
                Icon::PaletteToolProperty,
                if self.touch.hide_sliders {
                    tr!("simple-show-sliders")
                } else {
                    tr!("simple-hide-sliders")
                },
                "sliders",
            ),
            (Icon::Plus, tr!("start-new-canvas"), "new-canvas"),
            (Icon::Export, tr!("simple-export-image"), "file.export.png"),
            (Icon::ZoomFit, tr!("fit-to-screen"), "view.fit"),
            (
                Icon::Film,
                tr!("export-timelapse-ellipsis"),
                "file.timelapse.export",
            ),
            (
                Icon::History,
                crate::commands::registry()
                    .label("file.timelapse.record")
                    .unwrap_or_default(),
                "file.timelapse.record",
            ),
            (Icon::FlipHorizontal, tr!("simple-flip-view"), "view.flip_h"),
            (
                Icon::PaletteSubView,
                tr!("simple-see-references"),
                "sheet.reference",
            ),
            (
                Icon::TimelineNew,
                tr!("simple-create-animation"),
                "anim.timeline.new",
            ),
            (Icon::KeyframeAdd, tr!("avatar-rig"), "anim.avatar"),
            (Icon::FileNew, tr!("avatar-new"), "file.new_avatar"),
            (
                Icon::Info,
                tr!("simple-canvas-setting"),
                "edit.canvas_properties",
            ),
            (
                Icon::Settings,
                tr!("preferences-ellipsis"),
                "file.preferences",
            ),
            (Icon::Help, tr!("start-help"), "help.guide"),
        ];
        let registry = crate::commands::registry();
        let command = |cmd: &'static str| {
            let icon = registry
                .find(cmd)
                .and_then(|(found, _)| Icon::from_name(found.icon))
                .unwrap_or(Icon::More);
            (icon, registry.label(cmd).unwrap_or_default(), cmd)
        };
        let edits = EDIT.map(command);
        rows.splice(
            4..4,
            [
                (Icon::ToolPen, tr!("simple-all-tools"), "sheet.tools"),
                (
                    Icon::PaletteSubTools,
                    tr!("simple-presets"),
                    "sheet.presets",
                ),
            ]
            .into_iter()
            .chain(edits),
        );
        if self
            .picture()
            .and_then(|pic| crate::anim::timeline(&cx.world.arena, pic))
            .is_some()
        {
            rows.insert(
                1,
                (Icon::PaletteTimeline, tr!("timeline"), "sheet.timeline"),
            );
        }
        if self.docs.len() > 1 {
            rows.insert(
                1,
                (Icon::ChevronRight, tr!("next-canvas"), "window.next_tab"),
            );
        }
        let extra = bars::extra_commands(ui, false);
        rows.splice(1..1, extra.iter().copied().map(command));
        // Simple Mode has no Window menu to choose the device's own layout.
        if self.interface != "auto" {
            let leave = tr!("simple-leave-layout");
            rows.insert(1, (Icon::LayoutStyle, leave, "window.interface.auto"));
        }
        if !ui
            .data(|d| d.get_temp::<bool>(egui::Id::unique("simple-sliders-fit")))
            .unwrap_or(false)
        {
            rows.retain(|(_, _, what)| *what != "sliders");
        }
        let mut chosen = None;
        for (icon, title, what) in &rows {
            let checked = match *what {
                "file.timelapse.record" => Some(recording),
                "touch.finger_draws" => self.state(what, &facts).checked,
                _ => None,
            };
            // A switch says whether it is on; a command, its keys.
            let note = match checked {
                Some(true) => tr!("on"),
                Some(false) => tr!("off"),
                None => self.keys_of(what),
            };
            let row = ui::list_row(("sue-paint-simple-more", *what), title)
                .icon(*icon)
                .enabled(
                    !(EDIT.contains(what) || extra.contains(what))
                        || self.state(what, &facts).enabled,
                )
                .note(&note);
            if row.show(ui, theme).response.clicked() {
                chosen = Some(*what);
            }
        }
        match chosen? {
            "sheet.tools" => {
                self.sheet = Some(Sheet::Tools);
                None
            }
            "sheet.presets" => {
                self.tool_tab = 0;
                self.sheet = Some(Sheet::ToolSettings);
                None
            }
            "sliders" => {
                self.touch.hide_sliders = !self.touch.hide_sliders;
                self.sheet = None;
                None
            }
            "new-canvas" => {
                self.new_canvas.category = Some(0);
                self.sheet = None;
                None
            }
            "sheet.timeline" => {
                self.timeline_on = true;
                self.sheet = Some(Sheet::Timeline);
                None
            }
            "sheet.reference" => {
                self.sheet = Some(Sheet::Reference);
                None
            }
            "mode.studio" => {
                set_mode(cx, true);
                self.sheet = None;
                None
            }
            command => {
                self.sheet = None;
                Some(command.to_owned())
            }
        }
    }
}
