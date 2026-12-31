//! The status strip below the canvas: the zoom and the turn of the view,
//! each a field, a dial as small as the strip (dragged as the Navigator's
//! are) and its buttons, then the horizontal scroll bar,
//! and at the end the button that moves the canvas into a window of its
//! own (or, in that window, back into the tabs).

use egui::{Rect, Ui, Vec2, pos2};
use sue_wm::ui::{Space, Tip, angle_dial, knob, number_field, tooltip};
use sue_wm::{AppletContext, Theme};

use super::tabs::keyed_icon_button;
use super::view::{SCROLLBAR, scrollbar};
use super::{Column, density};
use crate::commands::registry;
use crate::studio::SuePaint;

/// The buttons after the zoom: their command and icon.
const ZOOM_BUTTONS: [(&str, sue_wm::icons::Icon); 3] = [
    ("view.zoom_out", sue_wm::icons::Icon::ZoomOut),
    ("view.zoom_in", sue_wm::icons::Icon::ZoomIn),
    ("view.fit", sue_wm::icons::Icon::ZoomFit),
];

/// The one after those on an endless canvas.
const PLACES_BUTTON: (&str, sue_wm::icons::Icon) = ("view.places", sue_wm::icons::Icon::Pin);

/// The buttons after the turn: their command and icon.
const TURN_BUTTONS: [(&str, sue_wm::icons::Icon); 4] = [
    ("view.rotate_left", sue_wm::icons::Icon::RotateLeft),
    ("view.rotate_right", sue_wm::icons::Icon::RotateRight),
    ("view.rotate_reset", sue_wm::icons::Icon::Reset),
    ("view.flip_h", sue_wm::icons::Icon::FlipHorizontal),
];

/// What a wheel notch or an arrow key adds to the zoom dial of an endless
/// canvas, in degrees: about 8 % closer.
pub(crate) const ENDLESS_STEP: f64 = 10.0;

impl SuePaint {
    #[allow(clippy::too_many_arguments, reason = "a strip of the column")]
    pub(super) fn status_strip(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        size: Option<[u32; 2]>,
        column: Column,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter()
            .rect_filled(strip, egui::CornerRadius::ZERO, theme.pill);
        ui.painter()
            .hline(strip.x_range(), strip.top(), theme.hairline());
        let Some(size) = size else {
            return;
        };
        if self.checking_cels() {
            ui.painter().with_clip_rect(strip).text(
                strip.center(),
                egui::Align2::CENTER_CENTER,
                tr!("cel-flip-cue"),
                theme.text_font(sue_wm::ui::TextRole::Caption),
                theme.text,
            );
            return;
        }
        let viewport = self.viewport;
        let center = viewport.center();
        let density = density(ui);
        let gap = theme.space(Space::P4);
        let side = density.icon_button().min(strip.height());
        let height = density.control_height().min(strip.height());
        let field = density.number_box();
        // The dials: as tall as the strip leaves room for.
        let touch = density == sue_wm::ui::Density::Touch;
        let dial = if touch {
            height
        } else {
            (height - theme.space(Space::P4)).max(12.0)
        };
        // Float stays fixed. A narrow split view can pan the controls, while
        // their paint and hit targets stay entirely inside the free interval.
        let pad = theme.space(Space::P8);
        let review = !self.bare
            && strip.width() >= pad + 3. * (side + gap)
            && self
                .picture()
                .is_some_and(|id| self.files.import_attention(&cx.world.arena, id));
        let reserved = if review { side + gap } else { 0. };
        let right = strip.right()
            - if self.bare {
                gap
            } else {
                side + gap * 2.0 + reserved
            };
        let left = (strip.left() + pad).min(right);
        let available = Rect::from_min_max(pos2(left, strip.top()), pos2(right, strip.bottom()));
        let mut inner = crate::panels::child(ui, available, "status-strip");
        // On touch displays keep complete tap targets for the buttons
        // before adding a second way to adjust zoom and rotation.
        let basic = side * 7. + pad + gap * 10.;
        let dials = !touch || available.width() >= basic + 2. * (field + dial + gap);
        let (field, total) = if dials {
            (field, basic + field * 2. + (dial + gap) * 2.)
        } else {
            let narrow = ((available.width() - basic) * 0.5).clamp(64., field);
            (narrow, basic + narrow * 2.)
        };
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let (mut percent, mut rotation, flipped) = (
            f64::from(doc.view.zoom * 100.0),
            f64::from(doc.view.rotation),
            doc.view.flip_h,
        );
        let (zoom_name, turn_name) = (tr!("zoom"), tr!("rotation"));
        // An endless canvas has no last zoom: words for how close it is,
        // and a dial that goes round and round.
        let depth = self.endless_place().map(|place| place.depth());
        let words = depth.map(super::endless::place::zoom_text);
        let wide = if words.is_some() {
            // As wide as any of them, so that nothing moves while zooming.
            let longest = tr!("endless-thousand", value = sue_lang::number(888.8, 1));
            let longest = tr!("endless-closer", size = longest);
            let font = theme.text_font(sue_wm::ui::TextRole::Body);
            let line = ui.painter().layout_no_wrap(longest, font, theme.text);
            line.size().x + pad
        } else {
            field
        };
        // And the views of it that were kept.
        let places = depth.map(|_| PLACES_BUTTON);
        let total = total + wide - field + places.map_or(0.0, |_| side + gap);
        let mut degrees = depth.map(super::endless::place::dial_degrees);
        let before = degrees;
        // The canvas's own window has a strip of its own.
        let window = matches!(column, Column::Window);
        let mut run = None;
        let mut widgets = |ui: &mut Ui| {
            let mut x = ui.max_rect().left();
            let mut next = |width: f32, tall: f32| {
                let rect = Rect::from_min_size(
                    pos2(x, strip.center().y - tall / 2.0),
                    Vec2::new(width, tall),
                );
                x = rect.right() + gap;
                rect
            };
            let mut zoomed = false;
            if let Some(words) = &words {
                let rect = next(wide, height);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    words,
                    theme.text_font(sue_wm::ui::TextRole::Body),
                    theme.text,
                );
                let id = ui.scope_id().with("sue-paint-status-depth");
                let response = ui.interact(rect, id, egui::Sense::hover());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Label,
                        true,
                        format!("{zoom_name} {words}"),
                    )
                });
                tooltip(response, &Tip::new(&zoom_name), theme);
            } else {
                zoomed = number_field("sue-paint-status-zoom", &mut percent)
                    .range(1.0..=6400.0)
                    .decimals(1)
                    .suffix("%")
                    .label(&zoom_name)
                    .show_at(ui, next(field, height), theme)
                    .changed();
            }
            if dials && let Some(degrees) = &mut degrees {
                angle_dial("sue-paint-status-zoom-dial", degrees)
                    .id(egui::Id::unique(("sue-paint-status-zoom-dial", window)))
                    .snap(0.0)
                    .step(ENDLESS_STEP)
                    .label(&zoom_name)
                    .show_at(ui, next(dial, dial), theme);
            } else if dials {
                zoomed |= knob("sue-paint-status-zoom-dial", &mut percent, 1.0..=6400.0)
                    .id(egui::Id::unique(("sue-paint-status-zoom-dial", window)))
                    .logarithmic()
                    .stops(&crate::panels::ZOOM_STOPS)
                    .decimals(1)
                    .default_value(100.0)
                    .label(&zoom_name)
                    .show_at(ui, next(dial, dial), theme)
                    .response
                    .changed();
            }
            for (command, icon) in ZOOM_BUTTONS.into_iter().chain(places) {
                if self.status_button(ui, next(side, side), command, icon, None, theme) {
                    run = Some(command);
                }
            }
            let _ = next(theme.space(Space::P8), height);
            let mut turned = number_field("sue-paint-status-turn", &mut rotation)
                .range(-180.0..=180.0)
                .decimals(1)
                .suffix("\u{b0}")
                .label(&turn_name)
                .show_at(ui, next(field, height), theme)
                .changed();
            if dials {
                turned |= angle_dial("sue-paint-status-turn-dial", &mut rotation)
                    .id(egui::Id::unique(("sue-paint-status-turn-dial", window)))
                    .default_value(0.0)
                    .label(&turn_name)
                    .show_at(ui, next(dial, dial), theme)
                    .response
                    .changed();
            }
            for (command, icon) in TURN_BUTTONS {
                let on = (command == "view.flip_h").then_some(flipped);
                if self.status_button(ui, next(side, side), command, icon, on, theme) {
                    run = Some(command);
                }
            }
            (zoomed, turned)
        };
        let (zoomed, turned) = density.scope(&mut inner, |ui| {
            if available.width() >= total {
                widgets(ui)
            } else if available.width() >= side {
                egui::ScrollArea::horizontal()
                    .id_salt(("view-controls", window))
                    .min_scrolled_width(0.0)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.set_min_size(Vec2::new(total, strip.height()));
                        widgets(ui)
                    })
                    .inner
            } else {
                (false, false)
            }
        });
        let controls = left + total;
        if let Some((before, degrees)) = before.zip(degrees) {
            self.endless_dial(before, degrees);
        }
        if let Some(doc) = self.docs.get_mut(self.active) {
            if zoomed {
                doc.view
                    .set_zoom_at(viewport, size, center, percent as f32 / 100.0);
            }
            if turned {
                doc.view.set_rotation(viewport, size, rotation as f32);
            }
        }
        if let Some(command) = run {
            self.run(command, cx);
        }
        // At the end: the canvas into a window of its own, or back.
        let float = Rect::from_center_size(
            pos2(
                strip.right() - theme.space(Space::P4) - side / 2.0,
                strip.center().y,
            ),
            Vec2::splat(side),
        );
        let (name, icon) = match column {
            Column::Main => (
                registry().label("window.float").unwrap_or_default(),
                sue_wm::icons::Icon::External,
            ),
            Column::Window => (tr!("back-to-tabs"), sue_wm::icons::Icon::WindowRestore),
        };
        let keys = self.shortcut_of("window.float");
        if !self.bare
            && keyed_icon_button(
                ui,
                float,
                "sue-paint-status-float",
                icon,
                (&name, &keys),
                theme,
            )
            .clicked()
        {
            self.toggle_canvas_window(cx);
        }
        // Import details stay available from File after the first read.
        // Neither a successful import nor a narrow strip needs more chrome.
        if review
            && keyed_icon_button(
                ui,
                float.translate(Vec2::new(-reserved, 0.)),
                "sue-paint-import-report",
                sue_wm::icons::Icon::Info,
                (
                    &tr!("import-review-ready"),
                    &self.shortcut_of("file.import_report"),
                ),
                theme,
            )
            .clicked()
        {
            self.run("file.import_report", cx);
        }
        let bar = Rect::from_min_max(
            pos2(controls + gap, strip.center().y - SCROLLBAR / 2.0),
            pos2(
                float.left() - gap - reserved,
                strip.center().y + SCROLLBAR / 2.0,
            ),
        );
        let salt = match column {
            Column::Main => "sue-paint-scroll-h",
            Column::Window => "sue-paint-scroll-h-window",
        };
        if bar.width() > side * 2.0
            && self.scroll_bars
            && depth.is_none()
            && let Some(doc) = self.docs.get_mut(self.active)
        {
            let extent = size[0] as f32 * doc.view.zoom;
            if let Some(pan) = scrollbar(
                ui,
                bar,
                true,
                doc.view.pan.x,
                extent,
                viewport.width(),
                salt,
                theme,
            ) {
                doc.view.pan.x = pan;
            }
        }
    }

    /// A button of the status strip that runs `command`, named and keyed
    /// as the menus name it; lit while `on` says so. `true` when clicked.
    fn status_button(
        &self,
        ui: &Ui,
        rect: Rect,
        command: &str,
        icon: sue_wm::icons::Icon,
        on: Option<bool>,
        theme: &Theme,
    ) -> bool {
        let name = registry().label(command).unwrap_or_default();
        let keys = self.shortcut_of(command);
        let salt = format!("sue-paint-status-{command}");
        match on {
            Some(on) => {
                let response = sue_wm::ui::icon_button(salt.as_str(), icon, "")
                    .selected(on)
                    .show_at(ui, rect, theme);
                let label = name.clone();
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, &label)
                });
                tooltip(response, &Tip::new(&name).shortcut(&keys), theme).clicked()
            }
            None => keyed_icon_button(ui, rect, &salt, icon, (&name, &keys), theme).clicked(),
        }
    }
}
