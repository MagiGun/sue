//! The Navigator palette: the whole picture small, the part the canvas
//! shows framed on it (drag or click to move the view), and under it two
//! dials: a knob for the zoom (Fit or 100% in its middle) and an angle
//! dial for the rotation (Reset Rotation in its middle), each with its
//! number under it and the View commands that belong to it at its
//! corners.

use egui::{Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Space, Tip};
use sue_wm::{AppletContext, Theme};

use crate::canvas::endless::place::{dial_degrees, zoom_text};
use crate::dock::Palette;
use crate::panels::child;
use crate::studio::{SuePaint, texture_key};

/// The zoom knob's corner buttons: upper left, upper right, lower left,
/// lower right. Less and more stand at the ends of its arc.
const ZOOM_BUTTONS: [Option<(&str, Icon)>; 4] = [
    None,
    None,
    Some(("view.zoom_out", Icon::ZoomOut)),
    Some(("view.zoom_in", Icon::ZoomIn)),
];

/// The angle dial's corner buttons: the flips above, the turns below.
const TURN_BUTTONS: [Option<(&str, Icon)>; 4] = [
    Some(("view.flip_h", Icon::FlipHorizontal)),
    Some(("view.flip_v", Icon::FlipVertical)),
    Some(("view.rotate_left", Icon::RotateLeft)),
    Some(("view.rotate_right", Icon::RotateRight)),
];

/// The zooms Ctrl snaps the knob to, in percent.
pub(crate) const ZOOM_STOPS: [f64; 9] =
    [12.5, 25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0];

/// The most a Navigator dial grows to across, in points, when the
/// palette is wide.
const MOST_SIDE: f32 = 72.0;

/// Where one dial's parts lie.
#[derive(Clone, Copy, Debug)]
struct DialGroup {
    /// The dial.
    dial: Rect,
    /// Its number, under it.
    field: Rect,
    /// Its buttons: upper left, upper right, lower left, lower right.
    corners: [Rect; 4],
}

/// How the two dials share the width under the picture.
#[derive(Clone, Copy, Debug)]
struct DialLayout {
    body: Rect,
    side: f32,
    button: f32,
    gap: f32,
    field: Vec2,
    stacked: bool,
}

impl DialLayout {
    fn new(density: Density, body: Rect, theme: &Theme) -> Self {
        let button = density.icon_button();
        let gap = density.gap();
        let full = sue_wm::ui::dial_side(density);
        let between = theme.space(Space::P12);
        let width = |side: f32| 2.0 * (button + gap) + side;
        // A short, narrow dock fits the dials side by side at a
        // smaller diameter. Leave their buttons full sized.
        let compact = if density == Density::Compact && body.height() < 264. {
            (full * 0.70).ceil()
        } else {
            full
        };
        let stacked = 2.0 * width(compact) + between > body.width();
        let field = |side: f32| vec2(density.number_box().min(width(side)), density.row());
        let side = if stacked {
            // Too narrow even for one: the dial shrinks, the buttons do not.
            full.min(body.width() - 2.0 * (button + gap))
                .max(density.row())
        } else {
            // Side by side, each dial grows with its half of the width up
            // to MOST_SIDE, while the picture keeps at least half the
            // available height after the gap above the controls.
            let room = (body.width() - between) / 2.0 - 2.0 * (button + gap);
            let tall = (body.height() - theme.space(Space::P8)) / 2.0 - gap - density.row();
            room.min(tall).min(MOST_SIDE).max(full.min(room)).floor()
        };
        Self {
            body,
            side,
            button,
            gap,
            field: field(side),
            stacked,
        }
    }

    /// The width of one dial with its buttons.
    fn width(&self) -> f32 {
        2.0 * (self.button + self.gap) + self.side
    }

    /// The height of one dial with its number.
    fn group_height(&self) -> f32 {
        self.side.max(2.0 * self.button + self.gap) + self.gap + self.field.y
    }

    /// The height both take.
    fn height(&self) -> f32 {
        if self.stacked {
            2.0 * self.group_height() + self.gap * 2.0
        } else {
            self.group_height()
        }
    }

    /// Where the zoom's and the rotation's parts lie, from `top` down:
    /// each in the middle of its half, or of the width when stacked.
    fn groups(&self, top: f32) -> [DialGroup; 2] {
        let half = self.body.width() / 2.0;
        let place = |index: usize| {
            let (center, top) = if self.stacked {
                (
                    self.body.center().x,
                    top + index as f32 * (self.group_height() + self.gap * 2.0),
                )
            } else {
                (self.body.left() + half * (index as f32 + 0.5), top)
            };
            let left = (center - self.width() / 2.0).round();
            let tall = self.side.max(2.0 * self.button + self.gap);
            let dial = Rect::from_min_size(
                pos2(
                    left + self.button + self.gap,
                    top + (tall - self.side) / 2.0,
                ),
                Vec2::splat(self.side),
            );
            let square = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), Vec2::splat(self.button));
            let right = left + self.width() - self.button;
            let low = top + tall - self.button;
            DialGroup {
                dial,
                field: Rect::from_center_size(
                    pos2(dial.center().x, top + tall + self.gap + self.field.y / 2.0),
                    self.field,
                ),
                corners: [
                    square(left, top),
                    square(right, top),
                    square(left, low),
                    square(right, low),
                ],
            }
        };
        [place(0), place(1)]
    }
}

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
        // Under the picture: the zoom and rotation dials with their
        // numbers and buttons, side by side or one above the other.
        if !body.is_positive() {
            return;
        }
        let density = Density::of(ui);
        let layout = DialLayout::new(density, body, theme);
        let minimum = layout.height() + theme.space(Space::P8) + density.row() * 1.5;
        if body.height() < minimum {
            let mut page = child(ui, body, "nav-compact-scroll");
            sue_wm::ui::ScrollView::vertical("navigator-controls")
                .min_scrolled_height(0.)
                .on(theme.panel)
                .show(&mut page, theme, |ui| {
                    let width = ui.available_width();
                    let picture = (width * 0.56).clamp(72., 168.);
                    let first = Rect::from_min_size(ui.cursor().min, vec2(width, body.height()));
                    let needed = DialLayout::new(density, first, theme).height()
                        + theme.space(Space::P8)
                        + picture;
                    let (_, area) = ui.allocate_space(vec2(width, needed));
                    let mut layout = DialLayout::new(density, first, theme);
                    layout.body = area;
                    self.navigator_contents(ui, layout, cx, theme);
                });
        } else {
            self.navigator_contents(ui, layout, cx, theme);
        }
    }

    fn navigator_contents(
        &mut self,
        ui: &mut Ui,
        layout: DialLayout,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let body = layout.body;
        let controls = theme.space(Space::P8) + layout.height();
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
        if self.endless_place().is_some() {
            self.endless_overview(ui, thumb_area, cx, theme);
        } else if let Some(doc) = self.docs.get_mut(self.active) {
            let (pixels, size, version) = doc.compositor.display();
            if size[0] > 0 && thumb_area.width() > 0.0 && thumb_area.height() > 0.0 {
                let scale =
                    (thumb_area.width() / size[0] as f32).min(thumb_area.height() / size[1] as f32);
                // A small picture at a whole multiple, every pixel alike.
                let dense = ui.ctx().pixels_per_point();
                let scale = if scale * dense >= 2.0 {
                    (scale * dense).floor() / dense
                } else {
                    scale
                };
                let thumb = Rect::from_center_size(
                    thumb_area.center(),
                    vec2(size[0] as f32, size[1] as f32) * scale,
                );
                let thumb = sue_wm::ui::snap_rect(thumb);
                // The canvas's own texture: only what changed goes up.
                let compositor = &doc.compositor;
                if let Some(image) = compositor.overview() {
                    // Of a large picture, the small image of all of it.
                    if let Some(texture) = doc.window_texture(&image, false, cx) {
                        ui.painter().image(
                            texture,
                            thumb,
                            crate::canvas::large::window_uv(&image, size),
                            crate::panels::run_button::UNTINTED,
                        );
                    }
                } else if !compositor.keeps_window()
                    && let Some(texture) = gpu_texture.or_else(|| {
                        cx.textures.texture_changed(
                            texture_key(doc.picture, 0),
                            version,
                            size,
                            4,
                            pixels,
                            doc.view.zoom >= 2.0,
                            &|since| compositor.changed_since(since),
                        )
                    })
                {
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
        // Zoom and rotation: a dial each, its number under it and its
        // buttons at its sides.
        let zoom = self.doc().map_or(1.0, |doc| doc.view.zoom);
        let rotation = self.doc().map_or(0.0, |doc| doc.view.rotation);
        let has_doc = self.doc().is_some();
        let fitted = self.docs.get(self.active).is_some_and(|doc| {
            let size = doc.compositor.display().1;
            (doc.view.zoom - crate::view::View::fit_zoom(viewport, size)).abs() < 1e-3
        });
        let top = thumb_area.bottom() + theme.space(Space::P8);
        let holder = child(
            ui,
            Rect::from_min_max(pos2(body.left(), top), body.max),
            "nav-dials",
        );
        let mut inner = child(
            ui,
            Rect::from_min_max(pos2(body.left(), top), body.max),
            "nav-rows",
        );
        let [zoom_group, turn_group] = layout.groups(top);
        // Zoom: the knob, Fit or 100% in its middle (whichever the view
        // is not at, as clicking a photo in a viewer does).
        let name = tr!("zoom");
        let (middle, middle_icon) = if fitted {
            ("view.actual", Icon::ZoomActual)
        } else {
            ("view.fit", Icon::ZoomFit)
        };
        let middle_look = self.command_look(middle, middle_icon, cx);
        let mut percent = f64::from(zoom * 100.0);
        // An endless canvas has no last zoom: its dial goes round.
        let depth = self.endless_place().map(|place| place.depth());
        let mut degrees = depth.map(dial_degrees);
        let before = degrees;
        let dial = match &mut degrees {
            Some(degrees) => sue_wm::ui::angle_dial("sue-paint-nav-zoom-dial", degrees)
                .snap(0.0)
                .step(crate::canvas::ENDLESS_STEP),
            None => sue_wm::ui::knob("sue-paint-nav-zoom-dial", &mut percent, 1.0..=6400.0)
                .logarithmic()
                .stops(&ZOOM_STOPS)
                .decimals(1)
                .default_value(100.0),
        };
        let dial = dial
            .id(Id::unique("sue-paint-nav-zoom-dial"))
            .label(&name)
            .middle(&middle_look.name, &middle_look.keys, middle_look.icon)
            .enabled(has_doc)
            .show_at(&mut inner, zoom_group.dial, theme);
        if dial.response.changed() && depth.is_none() {
            zoomed = Some(percent as f32 / 100.0);
        }
        if let Some((before, degrees)) = before.zip(degrees) {
            self.endless_dial(before, degrees);
        }
        let mut run = dial.middle.then_some(middle);
        if let Some(depth) = depth {
            let words = zoom_text(depth);
            // As wide as the words are, which may be more than a number.
            inner.painter().text(
                zoom_group.field.center(),
                egui::Align2::CENTER_CENTER,
                &words,
                theme.text_font(sue_wm::ui::TextRole::Body),
                theme.text,
            );
        } else {
            let mut typed = f64::from(zoom * 100.0);
            let field = sue_wm::ui::number_field("sue-paint-nav-zoom", &mut typed)
                .range(1.0..=6400.0)
                .decimals(1)
                .suffix("%")
                .label(&name)
                .enabled(has_doc)
                .show_at(&mut inner, zoom_group.field, theme);
            if sue_wm::ui::tooltip(field, &Tip::new(&name), theme).changed() {
                zoomed = Some(typed as f32 / 100.0);
            }
        }
        // Rotation: the angle dial, Reset Rotation in its middle.
        let name = tr!("rotation");
        let reset = self.command_look("view.rotate_reset", Icon::Reset, cx);
        let mut degrees = f64::from(rotation);
        let dial = sue_wm::ui::angle_dial("sue-paint-nav-turn-dial", &mut degrees)
            .id(Id::unique("sue-paint-nav-turn-dial"))
            .default_value(0.0)
            .label(&name)
            .middle(&reset.name, &reset.keys, reset.icon)
            .enabled(has_doc)
            .show_at(&mut inner, turn_group.dial, theme);
        if dial.response.changed() {
            turned = Some(degrees as f32);
        }
        if dial.middle {
            run = Some("view.rotate_reset");
        }
        let mut typed = f64::from(rotation);
        let field = sue_wm::ui::number_field("sue-paint-nav-turn", &mut typed)
            .range(-180.0..=180.0)
            .decimals(1)
            .suffix("\u{b0}")
            .label(&name)
            .enabled(has_doc)
            .show_at(&mut inner, turn_group.field, theme);
        if sue_wm::ui::tooltip(field, &Tip::new(&name), theme).changed() {
            turned = Some(typed as f32);
        }
        // Each dial's buttons at its four corners: less and more below,
        // as the knob's arc ends there; the flips above the angle dial.
        for (group, buttons) in [(zoom_group, ZOOM_BUTTONS), (turn_group, TURN_BUTTONS)] {
            for (corner, slot) in group.corners.iter().zip(buttons) {
                if let Some((command, icon)) = slot {
                    self.command_button(&holder, *corner, command, icon, cx, theme);
                }
            }
        }
        if let Some(command) = run {
            self.run(command, cx);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(width: f32, height: f32) -> DialLayout {
        let theme = Theme::from_rice(&sue_rice::RiceSchema::new());
        let body = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
        DialLayout::new(Density::Compact, body, &theme)
    }

    #[test]
    fn the_dials_grow_with_the_palette_and_stack_when_narrow() {
        let full = sue_wm::ui::dial_side(Density::Compact);
        // A wide, tall palette: both side by side at the most.
        let wide = layout(290.0, 400.0);
        assert!(!wide.stacked);
        assert_eq!(wide.side, MOST_SIDE);
        // Their numbers line up, and nothing spills out of the palette.
        let [zoom, turn] = wide.groups(200.0);
        assert_eq!(zoom.field.center().y, turn.field.center().y);
        assert!(zoom.corners[0].left() >= 0.0 && turn.corners[1].right() <= 290.0);
        // In between, they grow only as far as the width allows.
        let middle = layout(240.0, 400.0);
        assert!(!middle.stacked);
        assert!(
            middle.side > full && middle.side < MOST_SIDE,
            "{}",
            middle.side
        );
        // A short palette keeps the picture: the dials stay small.
        assert_eq!(layout(290.0, 160.0).side, full);
        let tablet = layout(206., 164.);
        assert!(!tablet.stacked);
        let [first, second] = tablet.groups(0.);
        assert!(first.corners[0].left() >= 0. && second.corners[1].right() <= 206.);
        assert!(first.field.bottom() < 164.);
        // Narrow: one above the other, as small as before, then smaller.
        let narrow = layout(150.0, 400.0);
        assert!(narrow.stacked);
        assert_eq!(narrow.side, full);
        assert!(layout(100.0, 400.0).side < full);
    }
}
