//! Sue Paint's Simple Mode. The drawing tools share a single row with
//! brush controls on wide displays. On a phone held upright the sliders
//! have a second row above the tools, outside the drawing area.

use egui::{Rect, Ui, pos2, vec2};
use sue_wm::icons::{self, Icon};
use sue_wm::ui;
use sue_wm::{AppletContext, Facts, Theme};

use crate::mobile::bars::{self, EDIT, GLYPH, ROW, TARGET};
use crate::phone::Sheet;
use crate::studio::SuePaint;
use crate::studio_mode::tool_glyph;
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

struct SimpleBar {
    canvas: Rect,
    band: Rect,
    slots: [Rect; 7],
    sliders: Option<Rect>,
}

impl SimpleBar {
    fn new(full: Rect, sliders: bool) -> Self {
        let inline = sliders && full.width() >= TARGET * 7.0 + 244.0;
        let two_rows = sliders && !inline && full.height() >= ROW * 5.0;
        let mut band = full;
        band.min.y = (full.bottom() - if two_rows { 2.0 * ROW } else { ROW }).max(full.top());
        let mut canvas = full;
        canvas.max.y = band.top();
        let mut buttons = band;
        buttons.min.y = (full.bottom() - ROW).max(band.top());
        let mut controls = buttons;
        let slots = if inline {
            let button = ((band.width() - 244.0) / 7.0).clamp(TARGET, 64.0);
            let slider_width = (band.width() - 7.0 * button).min(560.0);
            let x = buttons.center().x - (slider_width + 7.0 * button) / 2.0;
            controls.min.x = x + 3.0 * button;
            controls.max.x = controls.left() + slider_width;
            std::array::from_fn(|i| {
                let start = x + i as f32 * button + if i >= 3 { slider_width } else { 0.0 };
                Rect::from_center_size(
                    pos2(start + button / 2.0, buttons.center().y),
                    vec2(button, TARGET),
                )
            })
        } else {
            controls.min.y = band.top();
            controls.max.y = buttons.top();
            std::array::from_fn(|i| bars::slot(buttons, 7, i))
        };
        Self {
            canvas,
            band,
            slots,
            sliders: (inline || two_rows).then_some(controls),
        }
    }
}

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
        let controls = SimpleBar::new(full, !self.touch.hide_sliders);
        let page_room = self.beside_palette(ui, controls.canvas);
        self.canvas_area(ui, page_room, cx, theme);
        bars::band(ui, controls.band, theme);
        if let Some(sliders) = controls.sliders {
            self.simple_sliders(ui, sliders, theme);
        }
        let at = |index| controls.slots[index];
        let tool = self.toolbox.tool();
        if ui::icon_button("sue-paint-simple-swap", Icon::Swap, &tr!("simple-swap"))
            .min_icon_size(GLYPH)
            .selected(tool == Tool::Eraser)
            .show_at(ui, at(0), theme)
            .clicked()
        {
            self.swap_eraser();
        }
        for (index, sheet, icon, label) in [
            (1, Sheet::Pens, tool_glyph(tool), tr!("simple-pens")),
            (
                2,
                Sheet::ToolSettings,
                Icon::PaletteSubTools,
                tr!("simple-brushes"),
            ),
            (6, Sheet::Layers, Icon::Layers, tr!("layers-3")),
        ] {
            if ui::icon_button(("sue-paint-simple", sheet), icon, &label)
                .min_icon_size(GLYPH)
                .selected(self.sheet == Some(sheet))
                .show_at(ui, at(index), theme)
                .clicked()
            {
                self.toggle_sheet(sheet);
            }
        }
        self.color_swatch(ui, at(3), theme);
        bars::divider(ui, at(4), theme);
        let facts = Facts::of(cx);
        for (i, cmd) in EDIT.into_iter().enumerate() {
            if self.touch_command_button(ui, at(i + 4), cmd, &facts, theme) {
                run = Some(cmd.to_owned());
            }
        }
        if let Some(sheet) = self.sheet {
            self.phone_sheet(ui, controls.canvas, sheet, cx, theme, &mut run);
        }
        if let Some(command) = run {
            self.run(&command, cx);
        }
    }

    fn simple_sliders(&mut self, ui: &mut Ui, row: Rect, theme: &Theme) {
        let tip = &mut self.toolbox.current_mut().tip;
        let mut size = f64::from(tip.size);
        let mut opacity = f64::from(tip.opacity) * 100.0;
        let (size_name, opacity_name) = (tr!("size-2"), tr!("opacity"));
        let px = tr!("px");
        let sliders = [
            (
                ui::slider("sue-paint-simple-size", &mut size, 0.5..=1000.0)
                    .logarithmic()
                    .decimals(1)
                    .suffix(&px),
                &size_name,
                Icon::PaletteBrushSize,
            ),
            (
                ui::slider("sue-paint-simple-opacity", &mut opacity, 0.0..=100.0).suffix("%"),
                &opacity_name,
                Icon::LayerOpacityTarget,
            ),
        ];
        let width = (row.width() / 2.0 - 8.0).max(0.0);
        for (i, (slider, label, icon)) in sliders.into_iter().enumerate() {
            let x = row.left() + i as f32 * row.width() / 2.0 + 4.0;
            let mut slot =
                Rect::from_min_size(pos2(x, row.center().y - TARGET / 2.0), vec2(width, TARGET));
            let slider = if width >= 165.0 {
                slider
                    .label(label)
                    .label_width(if i == 0 { 30.0 } else { 50.0 })
            } else {
                let side = theme.space(ui::Space::P16) + theme.space(ui::Space::P4);
                let glyph = Rect::from_center_size(
                    slot.left_center() + egui::Vec2::X * (side / 2.0 + theme.border_width),
                    egui::Vec2::splat(side),
                );
                icons::paint(ui.painter(), glyph, icon, theme.text_muted());
                slot.min.x += side + theme.space(ui::Space::P4) + theme.space(ui::Space::P2);
                slider.name(label)
            };
            slider.field(true).show_at(ui, slot, theme);
        }
        tip.size = size as f32;
        tip.opacity = (opacity / 100.0) as f32;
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
                .note(&note);
            if row.show(ui, theme).response.clicked() {
                chosen = Some(*what);
            }
        }
        match chosen? {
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
