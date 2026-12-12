//! The Navigator palette: the whole picture small, the part the canvas
//! shows framed on it (drag or click to move the view), and under it two
//! rows, zoom and rotation, each a number, a wedge to drag and the View
//! commands' buttons.

use egui::{Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Space, Tip};
use sue_wm::{AppletContext, Theme};

use crate::dock::Palette;
use crate::panels::child;
use crate::studio::{SuePaint, texture_key};

/// The label column of the zoom and rotation rows.
const LABEL_WIDTH: f32 = 64.0;

/// The zoom row's buttons: View commands, as the View menu has them.
pub(crate) const ZOOM_COMMANDS: [(&str, Icon); 4] = [
    ("view.zoom_out", Icon::ZoomOut),
    ("view.zoom_in", Icon::ZoomIn),
    ("view.actual", Icon::ZoomActual),
    ("view.fit", Icon::ZoomFit),
];

/// The rotation row's buttons.
pub(crate) const TURN_COMMANDS: [(&str, Icon); 5] = [
    ("view.rotate_left", Icon::RotateLeft),
    ("view.rotate_right", Icon::RotateRight),
    ("view.rotate_reset", Icon::Reset),
    ("view.flip_h", Icon::FlipHorizontal),
    ("view.flip_v", Icon::FlipVertical),
];

/// The commands of the Navigator's palette menu.
pub(crate) const MENU_COMMANDS: [&str; 4] = [
    "view.fit_navigator",
    "view.reset_display",
    "view.actual",
    "view.reset_turn",
];

impl SuePaint {
    pub(crate) fn navigator(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let (body, tab) = self.torn_header(
            ui,
            rect,
            &[
                (tr!("navigator"), Palette::Navigator.symbol(), true, None),
                (
                    tr!("sub-view"),
                    Palette::SubView.symbol(),
                    true,
                    Some(Palette::SubView),
                ),
            ],
            self.nav_tab.min(1),
            theme,
        );
        self.nav_tab = tab;
        let body = body.shrink(theme.space(Space::P8));
        if self.nav_tab == 1 {
            self.sub_view(ui, body, cx, theme);
            return;
        }
        let density = Density::of(ui);
        let row = density.row();
        let side = density.icon_button();
        let gap = density.gap();
        // Under the picture: the zoom and rotation rows on the property
        // grid, then the View commands' buttons, left aligned, on as many
        // lines as the width takes.
        let buttons: Vec<(&str, Icon)> = ZOOM_COMMANDS
            .iter()
            .chain(TURN_COMMANDS.iter())
            .copied()
            .collect();
        let per_line = ((body.width() + gap) / (side + gap)).floor().max(1.0) as usize;
        let lines = buttons.len().div_ceil(per_line) as f32;
        let controls = theme.space(Space::P8) + 2.0 * (row + gap) + lines * (side + gap) - gap;
        let thumb_area = sue_wm::ui::snap_rect(Rect::from_min_max(
            body.min,
            pos2(body.right(), body.bottom() - controls),
        ));
        ui.painter()
            .rect_filled(thumb_area, egui::CornerRadius::ZERO, theme.void);
        let viewport = self.viewport;
        let mut zoomed = None;
        let mut turned = None;
        let on_gpu = self
            .docs
            .get(self.active)
            .is_some_and(|doc| self.gpu.shows(doc));
        let gpu_texture = if on_gpu {
            self.gpu_texture(self.active, false, cx)
        } else {
            None
        };
        if let Some(doc) = self.docs.get_mut(self.active) {
            let (pixels, size, version) = doc.compositor.display();
            if size[0] > 0 && thumb_area.width() > 0.0 && thumb_area.height() > 0.0 {
                let scale =
                    (thumb_area.width() / size[0] as f32).min(thumb_area.height() / size[1] as f32);
                let thumb = Rect::from_center_size(
                    thumb_area.center(),
                    vec2(size[0] as f32, size[1] as f32) * scale,
                );
                // The canvas's own texture: only what changed goes up.
                let compositor = &doc.compositor;
                if let Some(texture) = gpu_texture.or_else(|| {
                    cx.textures.texture_changed(
                        texture_key(doc.picture, 0),
                        version,
                        size,
                        4,
                        pixels,
                        doc.view.zoom >= 2.0,
                        &|since| compositor.changed_since(since),
                    )
                }) {
                    ui.painter().image(
                        texture,
                        thumb,
                        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                        crate::panels::run_button::UNTINTED,
                    );
                }
                // The part the canvas shows: the theme's own frame, a
                // line in the focus color over a wider one in the shadow
                // color, so it reads on light and dark pictures alike.
                let corners: Vec<Pos2> = [
                    viewport.left_top(),
                    viewport.right_top(),
                    viewport.right_bottom(),
                    viewport.left_bottom(),
                ]
                .map(|corner| {
                    let p = doc.view.to_picture(viewport, size, corner);
                    thumb.min + p.to_vec2() * scale
                })
                .to_vec();
                let line = theme.selected_stroke();
                let clipped = ui.painter().with_clip_rect(thumb_area);
                clipped.add(Shape::closed_line(
                    corners.clone(),
                    Stroke::new(line.width + theme.space(Space::P2), theme.shadow),
                ));
                clipped.add(Shape::closed_line(
                    corners,
                    Stroke::new(line.width, theme.focus()),
                ));
                let response = ui.interact(
                    thumb_area,
                    Id::unique("sue-paint-navigator"),
                    Sense::click_and_drag(),
                );
                let name = tr!("navigator-picture");
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
                let response = sue_wm::ui::tooltip(
                    response,
                    &Tip::new(&name).help(&tr!("navigator-picture-help")),
                    theme,
                );
                if let Some(pointer) = response.interact_pointer_pos()
                    && (response.dragged() || response.clicked())
                {
                    let p = ((pointer - thumb.min) / scale).to_pos2();
                    doc.view.center_on(viewport, size, p);
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
        }
        // Zoom and rotation: each a value and a wedge on a row of its own;
        // the View commands' buttons under them.
        let zoom = self.doc().map_or(1.0, |doc| doc.view.zoom);
        let rotation = self.doc().map_or(0.0, |doc| doc.view.rotation);
        let has_doc = self.doc().is_some();
        let top = thumb_area.bottom() + theme.space(Space::P8);
        let grid = sue_wm::ui::property_grid().label_width(LABEL_WIDTH);
        let mut inner = child(
            ui,
            Rect::from_min_max(pos2(body.left(), top), body.max),
            "nav-rows",
        );
        inner.spacing_mut().item_spacing.y = gap;
        let name = tr!("zoom");
        let line = grid.row(&mut inner, theme, &name);
        let mut percent = f64::from(zoom * 100.0);
        let a = sue_wm::ui::number_field("sue-paint-nav-zoom", &mut percent)
            .range(1.0..=6400.0)
            .decimals(1)
            .suffix("%")
            .label(&name)
            .enabled(has_doc)
            .show_at(&mut inner, line.value, theme);
        let a = sue_wm::ui::tooltip(a, &Tip::new(&name), theme);
        let mut wedged = percent;
        let b = sue_wm::ui::wedge("sue-paint-nav-zoom-wedge", &mut wedged, 1.0..=6400.0)
            .logarithmic()
            .decimals(1)
            .label(&name)
            .enabled(has_doc)
            .show_at(&mut inner, line.control, theme);
        let b = sue_wm::ui::tooltip(b, &Tip::new(&name), theme).changed();
        if a.changed() {
            zoomed = Some(percent as f32 / 100.0);
        } else if b {
            zoomed = Some(wedged as f32 / 100.0);
        }
        let name = tr!("rotation");
        let line = grid.row(&mut inner, theme, &name);
        let mut degrees = f64::from(rotation);
        let a = sue_wm::ui::number_field("sue-paint-nav-turn", &mut degrees)
            .range(-180.0..=180.0)
            .decimals(1)
            .suffix("\u{b0}")
            .label(&name)
            .enabled(has_doc)
            .show_at(&mut inner, line.value, theme);
        let a = sue_wm::ui::tooltip(a, &Tip::new(&name), theme);
        let mut wedged = degrees;
        let b = sue_wm::ui::wedge("sue-paint-nav-turn-wedge", &mut wedged, -180.0..=180.0)
            .decimals(1)
            .label(&name)
            .enabled(has_doc)
            .show_at(&mut inner, line.control, theme);
        let b = sue_wm::ui::tooltip(b, &Tip::new(&name), theme).changed();
        if a.changed() {
            turned = Some(degrees as f32);
        } else if b {
            turned = Some(wedged as f32);
        }
        let area = Rect::from_min_max(pos2(body.left(), top + 2.0 * (row + gap)), body.max);
        let holder = child(ui, area, "nav-buttons");
        for (index, (command, icon)) in buttons.iter().enumerate() {
            let at = pos2(
                area.left() + (index % per_line) as f32 * (side + gap),
                area.top() + (index / per_line) as f32 * (side + gap),
            );
            let rect = Rect::from_min_size(at, vec2(side, side));
            self.command_button(&holder, rect, command, *icon, cx, theme);
        }
        if let Some(doc) = self.docs.get_mut(self.active) {
            let size = doc.compositor.display().1;
            let center = viewport.center();
            if let Some(zoom) = zoomed {
                doc.view.set_zoom_at(viewport, size, center, zoom);
            }
            if let Some(degrees) = turned {
                doc.view.set_rotation(viewport, size, degrees);
            }
        }
    }
}
